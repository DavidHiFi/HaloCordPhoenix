//! Edit Channels (TestCord's EditChannels): your own name, picture and colour for a channel, thread
//! or group, seen only by you. Desktop can't colour the name itself, so the colour is a dot beside it.

#[path = "../../shared/cache.rs"]
mod cache;
mod logic;
#[path = "../../shared/window.rs"]
mod window;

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
   settings::{
      self,
      Kind,
      Spec,
      SwitchSpec,
      define,
   },
   types::Place,
   ui::{
      Action,
      ButtonStyle,
      Choice,
      Decorator,
      DialogSize,
      Glyph,
      GlyphArt,
      MenuTarget,
      MessageAction,
      Mounted,
      Piece,
      Rendered,
      Space,
      add_menu_action,
      decorate,
      toast,
   },
};
use logic::Look;
use sunbird_sdk::Decoration;

/// The saved settings. `define_page` words them.
#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "names",
      title = "",
      description = "",
      default = "",
      multiline
   )]
   names:   String,
   #[setting(key = "menu", title = "", description = "", default = true)]
   menu:    bool,
   #[setting(key = "command", title = "", description = "", default = true)]
   command: bool,
   #[setting(key = "looks", title = "", description = "", default = "", multiline)]
   looks:   String,
}

const RESET_ALL: &str = "resetAll";
const DOT: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><circle cx="12" cy="12" r="6" fill="currentColor"/></svg>"#;

const RENAME: u32 = 1;
const RESET: u32 = 2;
const DIALOG: u32 = 3;
const NAME: u32 = 4;
const SAVE: u32 = 5;
const CLEAR: u32 = 6;
const CANCEL: u32 = 7;
const COMMAND: u32 = 8;
const APPLY: u32 = 9;
const ICON: u32 = 10;
const COLOR: u32 = 11;
const INHERIT: u32 = 12;
const DRAW: u32 = 13;

/// The open window, with what is typed in it.
struct Editing {
   channel: u64,
   name:    String,
   icon:    String,
   color:   String,
   inherit: bool,
   _dialog: Mounted,
}

#[derive(Default)]
struct State {
   /// Names on screen now, with the handles that keep them there.
   shown:    BTreeMap<u64, (String, LocalOverride)>,
   /// What the rows draw beside the names.
   drawn:     BTreeMap<u64, logic::Drawn>,
   decorator: Option<Decorator>,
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
   [(RENAME, row("Edit Channel (local)", false, false)), (RESET, row("Reset Channel Override", true, true))]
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

/// Saves everything the window holds for `channel`, then shows the change.
fn save_all(channel: u64, name: &str, look: Look) {
   let options = Options::load();
   let mut looks = logic::parse_looks(&options.looks);
   if look == Look::default() {
      looks.remove(&channel);
   } else {
      looks.insert(channel, look);
   }
   settings::set("looks", &settings::Value::Text(logic::render_looks(&looks)));
   save(channel, name);
}

/// Whether anything of `channel` is changed.
fn changed(channel: u64) -> bool {
   let options = Options::load();
   logic::parse(&options.names).contains_key(&channel) || logic::parse_looks(&options.looks).contains_key(&channel)
}

/// One field of a channel, from what Discord keeps on this computer.
async fn channel_field(field: &str, channel: u64) -> Option<String> {
   let query = format!("SELECT CAST(json_extract(CAST(v AS TEXT), '$.{field}') AS TEXT) FROM channels WHERE k LIKE ? LIMIT 1");
   let row = cache::first_row(&query, format!("%:{channel:020}")).await?;
   cache::text(row.first())
}

/// Works out what each row draws and draws the rows again.
async fn apply_looks(run: u64) {
   let looks = logic::parse_looks(&Options::load().looks);
   let mut drawn = BTreeMap::new();
   for (channel, look) in &looks {
      let category = if look.inherit && look.color.is_none() {
         channel_field("parent_id", *channel).await.and_then(|id| id.parse::<u64>().ok())
      } else {
         None
      };
      drawn.insert(*channel, logic::drawn(look, category.and_then(|id| looks.get(&id))));
   }
   STATE.with_borrow_mut(|state| {
      if state.run == run {
         state.drawn = drawn;
         if let Some(decorator) = &state.decorator {
            decorator.invalidate(None);
         }
      }
   });
}

async fn open_editor(channel: u64) {
   let options = Options::load();
   let name = logic::parse(&options.names).remove(&channel).unwrap_or_default();
   let look = logic::parse_looks(&options.looks).remove(&channel).unwrap_or_default();
   let title = match channel_field("name", channel).await {
      Some(name) => format!("Edit \u{201c}{name}\u{201d} (local only)"),
      None => "Edit channel (local only)".to_owned(),
   };
   let color = look.color.map(logic::hex).unwrap_or_default();
   let icon = look.icon.unwrap_or_default();
   let built = (|| {
      let root = window::tagged_column(DIALOG, Space::Sm, vec![
         window::input(NAME, &name, "Custom name", false)?,
         window::input(ICON, &icon, "Picture link, starting with https://", false)?,
         window::input(COLOR, &color, "Colour #rrggbb", false)?,
         window::toggle(INHERIT, "Inherit category colour", look.inherit)?,
      ])?;
      let footer = window::row(Space::Sm, vec![
         window::button(CANCEL, "Cancel", ButtonStyle::Secondary)?,
         window::button(CLEAR, "Reset", ButtonStyle::Danger)?,
         window::button(SAVE, "Save", ButtonStyle::Primary)?,
      ])?;
      window::open(&title, DialogSize::Small, &root, Some(&footer))
   })();
   match built {
      Ok(dialog) => STATE.with_borrow_mut(|state| {
         state.editing = Some(Editing { channel, name, icon, color, inherit: look.inherit, _dialog: dialog });
      }),
      Err(err) => toast(&format!("Edit Channels: could not open ({})", err.name())),
   }
}

fn close() -> Option<Editing> {
   STATE.with_borrow_mut(|state| state.editing.take())
}

/// Saves the window. A colour or link that can't be used keeps it open and says so.
fn save_window() {
   let read = STATE.with_borrow(|state| {
      state.editing.as_ref().map(|editing| logic::look(&editing.color, &editing.icon, editing.inherit))
   });
   match read {
      Some(Ok(look)) => {
         if let Some(editing) = close() {
            save_all(editing.channel, &editing.name, look);
         }
      },
      Some(Err(problem)) => toast(problem),
      None => {},
   }
}

fn switch(key: &str, title: &str, description: &str) -> Spec {
   Spec {
      key:         key.to_owned(),
      title:       title.to_owned(),
      description: Some(description.to_owned()),
      kind:        Kind::Switch(SwitchSpec { default: true, holds: None }),
   }
}

fn lines(key: &str, title: &str, description: &str) -> Spec {
   Spec {
      key:         key.to_owned(),
      title:       title.to_owned(),
      description: Some(description.to_owned()),
      kind:        Kind::Multiline(String::new()),
   }
}

/// The settings page. The derived one has no buttons, so it is put up by hand.
fn define_page() {
   define(&[
      switch("menu", "Edit from the menu", "Add Edit Channel and Reset Channel Override to a channel's right-click menu"),
      switch("command", "Add /renamechannel", "Rename any channel or thread for you by command. Leave the name out to reset it"),
      lines("names", "Channel names", "One per line, as channel id = name. Only you see them. The menu and command fill this in"),
      lines(
         "looks",
         "Channel looks",
         "One per line, as channel id = #rrggbb, a picture link, inherit, or any of these with spaces between. The menu \
          fills this in",
      ),
      Spec {
         key:         RESET_ALL.to_owned(),
         title:       "Reset all channel overrides".to_owned(),
         description: Some("Put every channel's own name and look back".to_owned()),
         kind:        Kind::Button(None),
      },
   ]);
}

struct EditChannels;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [rewrite, gateway, http],
   description: "Your own name, picture and colour for a channel, thread or group, seen only by you",
   version: "0.2.0",
   author: "HaloCord (from TestCord's EditChannels)",
)]
impl Plugin for EditChannels {
   async fn init() -> Result<(), String> {
      define_page();
      let options = Options::load();
      let decorator = decorate(DRAW, Decoration::ChannelStart.name(), 0)
         .inspect_err(|err| write(Level::Info, &format!("hc-edit-channels: no looks: {}", err.name())))
         .ok();
      STATE.with_borrow_mut(|state| {
         state.decorator = decorator;
         state._rows = rows(options.menu);
         state._command = command(options.command);
      });
      start_apply();
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      match key {
         OptionsKey::Names | OptionsKey::Looks => start_apply(),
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
      apply_looks(run).await;
   }

   async fn setting_pressed(key: String) {
      if key == RESET_ALL {
         for key in ["names", "looks"] {
            settings::set(key, &settings::Value::Text(String::new()));
         }
         start_apply();
         toast("Every channel is back to its own name and look.");
      }
   }

   fn render(_tag: u32, channel: u64) -> Option<Rendered> {
      let look = STATE.with_borrow(|state| state.drawn.get(&channel).cloned())?;
      let glyph = |art: &str, color, uri| Glyph { art: GlyphArt::Svg(art.to_owned()), color, uri };
      let mut icons = Vec::new();
      if let Some(link) = look.icon {
         icons.push(glyph("", None, Some(link)));
      }
      if let Some(color) = look.color {
         icons.push(glyph(DOT, Some(0xFF00_0000 | color), None));
      }
      (!icons.is_empty()).then(|| Rendered {
         pieces: vec![Piece { text: String::new(), color: None, icons }],
         tint:   None,
      })
   }

   fn menu_action_visible(tag: u32, _target: MenuTarget, id: u64) -> bool {
      tag != RESET || changed(id)
   }

   async fn menu_action(tag: u32, _child: Option<u32>, _target: MenuTarget, id: u64) {
      match tag {
         RENAME => open_editor(id).await,
         RESET => save_all(id, "", Look::default()),
         _ => {},
      }
   }

   async fn ui_event(tag: u32, event: ui_handler::Event, _place: Place) {
      match (tag, event) {
         (_, ui_handler::Event::Input(text)) => STATE.with_borrow_mut(|state| {
            if let Some(editing) = &mut state.editing {
               match tag {
                  NAME => editing.name = text,
                  ICON => editing.icon = text,
                  COLOR => editing.color = text,
                  _ => {},
               }
            }
         }),
         (INHERIT, ui_handler::Event::Toggled(on)) => STATE.with_borrow_mut(|state| {
            if let Some(editing) = &mut state.editing {
               editing.inherit = on;
            }
         }),
         // Enter presses Save too, so the fields' own Submit is left alone.
         (SAVE, ui_handler::Event::Press) => save_window(),
         (CLEAR, ui_handler::Event::Press) => {
            if let Some(editing) = close() {
               save_all(editing.channel, "", Look::default());
            }
         },
         (CANCEL, ui_handler::Event::Press) | (DIALOG, ui_handler::Event::Dismissed) => drop(close()),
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
