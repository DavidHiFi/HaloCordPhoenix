mod logic;

use std::{
   cell::RefCell,
   collections::BTreeMap,
};

use exports::sunbird::plugin::ui_handler;
use sunbird::plugin::{
   commands::{
      Argument,
      Command,
      Outcome,
      Parameter,
      ParameterKind,
      Value as CommandValue,
      declare,
   },
   rewrite::{
      LocalOverride,
      rename_channel,
   },
   host::defer,
   log::{
      Level,
      write,
   },
   settings,
   types::Place,
   ui::{
      Action,
      Align,
      Button,
      ButtonStyle,
      Choice,
      Component,
      Dialog,
      DialogSize,
      Input,
      InputStyle,
      MenuTarget,
      MessageAction,
      Mounted,
      Node,
      Space,
      Stack,
      UiError,
      add_menu_action,
      open_dialog,
      toast,
   },
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "names",
      title = "Channel names",
      description = "One per line, as channel id = name. Only you see them. The menu and command fill this in",
      default = "",
      multiline
   )]
   names:   String,
   #[setting(key = "menu", title = "Rename from the menu", description = "Add Rename for me and Reset my name to a channel's right-click menu", default = true)]
   menu:    bool,
   #[setting(key = "command", title = "Add /renamechannel", description = "Rename any channel or thread for you by command. Leave the name out to reset it", default = true)]
   command: bool,
}

const RENAME: u32 = 1;
const RESET: u32 = 2;
const DIALOG: u32 = 3;
const ENTRY: u32 = 4;
const SAVE: u32 = 5;
const CLEAR: u32 = 6;
const CANCEL: u32 = 7;
const COMMAND: u32 = 8;
const APPLY: u32 = 9;

#[derive(Default)]
struct Editing {
   channel: u64,
   typed:   String,
   _dialog: Option<Mounted>,
}

#[derive(Default)]
struct State {
   /// Names on screen now, with the handles that keep them there.
   shown:    BTreeMap<u64, (String, LocalOverride)>,
   editing:  Option<Editing>,
   _rows:    Vec<Action>,
   _command: Option<Command>,
   /// Bumped so only the newest apply run keeps going.
   run:      u64,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn row(label: &str, danger: bool, conditional: bool) -> MessageAction {
   MessageAction { row: Choice { label: label.to_owned(), icon: None, danger }, priority: 0, conditional, children: Vec::new() }
}

fn rows(wanted: bool) -> Vec<Action> {
   if !wanted {
      return Vec::new();
   }
   [(RENAME, row("Rename for me", false, false)), (RESET, row("Reset my name", true, true))]
      .iter()
      .filter_map(|(tag, action)| {
         add_menu_action(*tag, MenuTarget::Channel, action)
            .inspect_err(|err| write(Level::Info, &format!("hc-edit-channels: no menu row: {}", err.name())))
            .ok()
      })
      .collect()
}

fn command(wanted: bool) -> Option<Command> {
   if !wanted {
      return None;
   }
   let parameters = [
      Parameter { name: "channel".to_owned(), description: "The channel or thread".to_owned(), kind: ParameterKind::Channel, required: true },
      Parameter { name: "name".to_owned(), description: "The name only you see. Leave it out to reset".to_owned(), kind: ParameterKind::Text, required: false },
   ];
   declare(COMMAND, "renamechannel", "Rename a channel or thread so only you see the new name", None, &parameters)
      .inspect_err(|err| write(Level::Info, &format!("hc-edit-channels: no /renamechannel: {err:?}")))
      .ok()
}

/// Saves `name` for `channel`, or forgets it when empty, then shows the change.
fn save(channel: u64, name: &str) -> String {
   let mut names = logic::parse(&Options::load().names);
   let name = logic::clean(name);
   let note = if name.is_empty() {
      names.remove(&channel);
      "Channel name put back.".to_owned()
   } else {
      let note = format!("Renamed to {name} for you.");
      names.insert(channel, name);
      note
   };
   settings::set("names", &settings::Value::Text(logic::render(&names)));
   start_apply();
   note
}

fn start_apply() {
   let run = STATE.with_borrow_mut(|state| {
      state.run += 1;
      state.run
   });
   defer(APPLY, run);
}

/// Brings the names on screen in line with the saved list.
async fn apply(run: u64) {
   let wanted = logic::parse(&Options::load().names);
   let shown: BTreeMap<u64, String> = STATE.with_borrow(|state| state.shown.iter().map(|(id, (name, _))| (*id, name.clone())).collect());
   let (show, reset) = logic::diff(&shown, &wanted);
   STATE.with_borrow_mut(|state| {
      for id in reset {
         state.shown.remove(&id);
      }
   });
   for (channel, name) in show {
      if STATE.with_borrow(|state| state.run != run) {
         return;
      }
      match rename_channel(channel, name.clone()).await {
         Ok(handle) => STATE.with_borrow_mut(|state| {
            state.shown.insert(channel, (name, handle));
         }),
         Err(err) => write(Level::Info, &format!("hc-edit-channels: could not rename {channel}: {err}")),
      }
   }
}

fn button(tag: u32, label: &str, style: ButtonStyle) -> Result<Node, UiError> {
   Node::create(tag, &Component::Button(Button { label: label.to_owned(), icon: None, style, active: false, disabled: false }))
}

fn open_editor(channel: u64) {
   let current = logic::parse(&Options::load().names).remove(&channel).unwrap_or_default();
   let built = (|| -> Result<(Node, Node), UiError> {
      let root = Node::create(DIALOG, &Component::Column(Stack { gap: Space::Sm, align: Align::Start, wrap: false }))?;
      let entry = Node::create(ENTRY, &Component::Input(Input {
         initial:     current.clone(),
         placeholder: "A name only you see".to_owned(),
         style:       InputStyle::Plain,
         multiline:   false,
      }))?;
      root.insert(&entry, None);
      let footer = Node::create(DIALOG, &Component::Row(Stack { gap: Space::Sm, align: Align::End, wrap: false }))?;
      footer.insert(&button(CANCEL, "Cancel", ButtonStyle::Secondary)?, None);
      footer.insert(&button(CLEAR, "Reset", ButtonStyle::Danger)?, None);
      footer.insert(&button(SAVE, "Save", ButtonStyle::Primary)?, None);
      Ok((root, footer))
   })();
   let opened = built.and_then(|(root, footer)| {
      let dialog = Dialog { title: "Rename for me".to_owned(), subtitle: Some("Only you see this name".to_owned()), size: DialogSize::Small };
      open_dialog(&dialog, &root, Some(&footer))
   });
   match opened {
      Ok(mounted) => STATE.with_borrow_mut(|state| state.editing = Some(Editing { channel, typed: current, _dialog: Some(mounted) })),
      Err(err) => toast(&format!("Edit Channels: could not open ({})", err.name())),
   }
}

fn finish(name: Option<String>) {
   let Some(editing) = STATE.with_borrow_mut(|state| state.editing.take()) else {
      return;
   };
   if let Some(name) = name {
      toast(&save(editing.channel, &name));
   }
}

struct EditChannels;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [rewrite],
   description: "Rename channels and threads so only you see the new names",
   version: "0.1.0",
   author: "HaloCord (from TestCord's EditChannels)",
)]
impl Plugin for EditChannels {
   async fn init() -> Result<(), String> {
      let options = Options::load();
      STATE.with_borrow_mut(|state| {
         state._rows = rows(options.menu);
         state._command = command(options.command);
      });
      start_apply();
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      match key {
         OptionsKey::Names => start_apply(),
         OptionsKey::Menu => STATE.with_borrow_mut(|state| {
            state._rows = Vec::new();
            state._rows = rows(options.menu);
         }),
         OptionsKey::Command => STATE.with_borrow_mut(|state| {
            state._command = None;
            state._command = command(options.command);
         }),
      }
   }

   async fn deferred(_tag: u32, run: u64) {
      apply(run).await;
   }

   fn menu_action_visible(tag: u32, _target: MenuTarget, id: u64) -> bool {
      tag != RESET || logic::parse(&Options::load().names).contains_key(&id)
   }

   async fn menu_action(tag: u32, _child: Option<u32>, _target: MenuTarget, id: u64) {
      match tag {
         RENAME => open_editor(id),
         RESET => toast(&save(id, "")),
         _ => {},
      }
   }

   async fn ui_event(tag: u32, event: ui_handler::Event, _place: Place) {
      match (tag, event) {
         (ENTRY, ui_handler::Event::Input(text)) => STATE.with_borrow_mut(|state| {
            if let Some(editing) = &mut state.editing {
               editing.typed = text;
            }
         }),
         (ENTRY, ui_handler::Event::Submit(text)) => finish(Some(text)),
         (SAVE, ui_handler::Event::Press) => finish(STATE.with_borrow(|state| state.editing.as_ref().map(|editing| editing.typed.clone()))),
         (CLEAR, ui_handler::Event::Press) => finish(Some(String::new())),
         (CANCEL, ui_handler::Event::Press) | (DIALOG, ui_handler::Event::Dismissed) => finish(None),
         _ => {},
      }
   }

   async fn command_with(_tag: u32, arguments: Vec<Argument>, _place: Place) -> Outcome {
      let mut channel = None;
      let mut name = String::new();
      for argument in arguments {
         match argument.value {
            CommandValue::Channel(id) => channel = Some(id),
            CommandValue::Text(text) => name = text,
            _ => {},
         }
      }
      channel.map_or_else(|| Outcome::Reply("Pick a channel first.".to_owned()), |channel| Outcome::Reply(save(channel, &name)))
   }
}
