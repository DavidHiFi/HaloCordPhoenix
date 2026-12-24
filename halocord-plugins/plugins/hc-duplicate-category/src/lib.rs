mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler::Event as UiEvent;
use logic::{
   Categories,
   Overwrite,
};
use sunbird::plugin::{
   discord::get,
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   gateway::{
      Filter,
      GatewayError,
      Payload,
      Subscription,
      subscribe,
   },
   json::{
      Kind,
      Value,
   },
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
      MenuAction,
      MenuTarget,
      Mounted,
      Node,
      Space,
      Stack,
      Text,
      TextStyle,
      Toggle,
      UiError,
      add_menu_action,
      open_dialog,
      toast,
   },
};
use sunbird_sdk::Event;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "label",
      title = "Row label",
      description = "The row on a category's right-click menu",
      default = "Duplicate Category"
   )]
   label:     String,
   #[setting(
      key = "copyPermissions",
      title = "Copy permissions at first",
      description = "Where the Copy Permissions switch starts when the box opens",
      default = true
   )]
   copy:      bool,
   #[setting(key = "toastDone", title = "Say when done", description = "Show \"Category created.\" once it is made", default = true)]
   done:      bool,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Ready,
   Guild,
   Channel,
   ChannelGone,
   Row,
   Dialog,
   Name,
   Copy,
   Cancel,
   Create,
}

/// The category being copied, as Discord describes it.
struct Source {
   guild:      u64,
   name:       String,
   overwrites: Vec<Overwrite>,
}

/// The open box and what the user has typed and switched so far.
struct Open {
   _dialog: Mounted,
   category: u64,
   name:     String,
   copy:     bool,
   saving:   bool,
   note:     Node,
   create:   Node,
   cancel:   Node,
}

#[derive(Default)]
struct State {
   categories: Categories,
   hooks:      Vec<Subscription>,
   row:        Option<Action>,
   open:       Option<Open>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn id(json: &Value, key: &str) -> Option<u64> {
   let value = json.get(key)?;
   value.unsigned().or_else(|| value.text()?.parse().ok())
}

fn note_channels(state: &mut State, list: Option<Value>) {
   for channel in list.filter(|l| l.kind() == Kind::Array).map(|l| l.items()).unwrap_or_default() {
      if let (Some(channel_id), Some(kind)) = (id(&channel, "id"), channel.get("type").and_then(|t| t.integer())) {
         state.categories.note(channel_id, kind);
      }
   }
}

fn place_row(options: &Options) {
   let row = MenuAction {
      row:         Choice { label: options.label.clone(), icon: None, danger: false },
      priority:    0,
      conditional: true,
      children:    Vec::new(),
   };
   let placed = match add_menu_action(Hook::Row.into(), MenuTarget::Channel, &row) {
      Ok(placed) => Some(placed),
      Err(err) => {
         toast(&format!("Duplicate Category: no channel menu row here ({})", err.name()));
         None
      },
   };
   STATE.with_borrow_mut(|state| state.row = placed);
}

/// The category as it is now, or why it cannot be copied.
async fn source(category: u64) -> Result<Source, String> {
   let response = get(format!("/channels/{category}")).await.map_err(|err| err.name().to_owned())?;
   if response.status != 200 {
      return Err(logic::refusal(response.status));
   }
   let json = Value::parse(&response.body).ok_or("Discord's answer was not readable")?;
   if json.get("type").and_then(|t| t.integer()) != Some(logic::CATEGORY) {
      return Err("only a category can be duplicated".to_owned());
   }
   let guild = id(&json, "guild_id").ok_or("the category has no server")?;
   let overwrites = json
      .get("permission_overwrites")
      .filter(|l| l.kind() == Kind::Array)
      .map(|l| l.items())
      .unwrap_or_default()
      .iter()
      .filter_map(|o| {
         let text = |key: &str| o.get(key).map(|v| v.text().unwrap_or_else(|| v.to_text())).unwrap_or_default();
         Some(Overwrite {
            id:    id(o, "id")?,
            kind:  o.get("type").and_then(|t| t.integer().or_else(|| t.text()?.parse().ok()))?,
            allow: text("allow"),
            deny:  text("deny"),
         })
      })
      .collect();
   Ok(Source { guild, name: json.get("name").and_then(|n| n.text()).unwrap_or_default(), overwrites })
}

fn button(label: &str, style: ButtonStyle, disabled: bool) -> Component {
   Component::Button(Button { label: label.to_owned(), icon: None, style, active: false, disabled })
}

fn line(value: &str, style: TextStyle) -> Component {
   Component::Text(Text { value: value.to_owned(), style, color: None })
}

fn open_box(category: u64, name: &str, copy: bool) -> Result<Open, UiError> {
   let column = |gap| Component::Column(Stack { gap, align: Align::Stretch, wrap: false });
   let root = Node::create(Hook::Dialog.into(), &column(Space::Md))?;
   root.insert(&Node::create(Hook::Dialog.into(), &line("Category Name", TextStyle::Label))?, None);
   let input = Node::create(
      Hook::Name.into(),
      &Component::Input(Input {
         initial:     name.to_owned(),
         placeholder: "New Category".to_owned(),
         style:       InputStyle::Plain,
         multiline:   false,
      }),
   )?;
   root.insert(&input, None);
   root.insert(
      &Node::create(Hook::Copy.into(), &Component::Toggle(Toggle { label: "Copy Permissions".to_owned(), on: copy }))?,
      None,
   );
   root.insert(
      &Node::create(
         Hook::Dialog.into(),
         &line(
            "Copy the original category's permissions to the new category. Turn this off to use the server's default permissions.",
            TextStyle::Muted,
         ),
      )?,
      None,
   );
   let note = Node::create(Hook::Dialog.into(), &line("", TextStyle::Muted))?;
   root.insert(&note, None);
   let footer = Node::create(Hook::Dialog.into(), &Component::Row(Stack { gap: Space::Sm, align: Align::End, wrap: false }))?;
   let cancel = Node::create(Hook::Cancel.into(), &button("Cancel", ButtonStyle::Secondary, false))?;
   let create = Node::create(Hook::Create.into(), &button("Create Category", ButtonStyle::Primary, name.trim().is_empty()))?;
   footer.insert(&cancel, None);
   footer.insert(&create, None);
   let dialog = open_dialog(
      &Dialog { title: "Create Category".to_owned(), subtitle: None, size: DialogSize::Medium },
      &root,
      Some(&footer),
   )?;
   Ok(Open { _dialog: dialog, category, name: name.to_owned(), copy, saving: false, note, create, cancel })
}

/// Shows the state of the box: busy while saving, an error line when Discord said no.
fn show(open: &Open, error: Option<&str>) {
   let _ = open.note.update(&line(error.unwrap_or(""), TextStyle::Muted));
   let blank = logic::clean_name(&open.name).is_none();
   let label = if open.saving { "Creating" } else { "Create Category" };
   let _ = open.create.update(&button(label, ButtonStyle::Primary, open.saving || blank));
   let _ = open.cancel.update(&button("Cancel", ButtonStyle::Secondary, open.saving));
}

async fn create() {
   let picked = STATE.with_borrow_mut(|state| {
      let open = state.open.as_mut().filter(|open| !open.saving)?;
      let name = logic::clean_name(&open.name)?;
      open.saving = true;
      show(open, None);
      Some((open.category, name, open.copy))
   });
   let Some((category, name, copy)) = picked else { return };
   let made = match source(category).await {
      Ok(found) => {
         let body = logic::body(&name, &found.overwrites, copy);
         match send(Write { method: WriteMethod::Post, path: logic::route(found.guild), body: Some(body) }).await {
            Ok(response) if response.status < 300 => Ok(()),
            Ok(response) => Err(logic::refusal(response.status)),
            Err(err) => Err(err.name().to_owned()),
         }
      },
      Err(why) => Err(why),
   };
   match made {
      Ok(()) => {
         STATE.with_borrow_mut(|state| state.open = None);
         if Options::load().done {
            toast("Category created.");
         }
      },
      Err(why) => STATE.with_borrow_mut(|state| {
         if let Some(open) = state.open.as_mut() {
            open.saving = false;
            show(open, Some(&format!("Could not create the category: {why}")));
         }
      }),
   }
}

struct DuplicateCategory;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway, discord_read, discord_write],
   description: "Adds Duplicate Category to a category's right-click menu: a new category with the same name and permissions",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
   warning: "Creates a category on the server when you press Create Category",
   tags: Hook,
)]
impl Plugin for DuplicateCategory {
   async fn init() -> Result<(), String> {
      let all = || Filter { channel: None, guild: None, author: None };
      let gateway = |err: GatewayError| err.name().to_owned();
      let mut hooks = Vec::new();
      for (hook, event) in [
         (Hook::Ready, Event::Ready.name()),
         (Hook::Guild, Event::GuildCreate.name()),
         (Hook::Channel, "CHANNEL_CREATE"),
         (Hook::Channel, "CHANNEL_UPDATE"),
         (Hook::ChannelGone, "CHANNEL_DELETE"),
      ] {
         hooks.push(subscribe(hook.into(), event, all()).map_err(gateway)?);
      }
      STATE.with_borrow_mut(|state| state.hooks = hooks);
      place_row(&Options::load());
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      if key == OptionsKey::Label {
         STATE.with_borrow_mut(|state| state.row = None);
         place_row(&settings);
      }
   }

   async fn gateway_event(tag: Hook, payload: &Payload) {
      let json = payload.json();
      STATE.with_borrow_mut(|state| match tag {
         Hook::Ready => {
            state.categories.ready();
            let guilds = json.get("guilds").filter(|l| l.kind() == Kind::Array).map(|l| l.items()).unwrap_or_default();
            for guild in guilds {
               note_channels(state, guild.get("channels"));
            }
         },
         Hook::Guild => note_channels(state, json.get("channels")),
         Hook::Channel => {
            if let (Some(channel), Some(kind)) = (id(&json, "id"), json.get("type").and_then(|t| t.integer())) {
               state.categories.note(channel, kind);
            }
         },
         Hook::ChannelGone => {
            if let Some(channel) = id(&json, "id") {
               state.categories.forget(channel);
            }
         },
         _ => {},
      });
   }

   fn menu_action_visible(_tag: Hook, target: MenuTarget, channel: u64) -> bool {
      target == MenuTarget::Channel && STATE.with_borrow(|state| state.categories.shows_row(channel))
   }

   fn menu_children(_tag: Hook, _target: MenuTarget, _id: u64) -> Vec<Choice> {
      Vec::new()
   }

   async fn menu_action(_tag: Hook, _child: Option<u32>, target: MenuTarget, category: u64) {
      if target != MenuTarget::Channel {
         return;
      }
      let found = match source(category).await {
         Ok(found) => found,
         Err(why) => {
            toast(&format!("Duplicate Category: {why}"));
            return;
         },
      };
      match open_box(category, &found.name, Options::load().copy) {
         Ok(open) => STATE.with_borrow_mut(|state| state.open = Some(open)),
         Err(err) => toast(&format!("Duplicate Category: no box here ({})", err.name())),
      }
   }

   async fn ui_event(tag: Hook, event: UiEvent, _place: Place) {
      match (tag, event) {
         (Hook::Name, UiEvent::Input(text)) => STATE.with_borrow_mut(|state| {
            if let Some(open) = state.open.as_mut() {
               open.name = text;
               show(open, None);
            }
         }),
         (Hook::Name, UiEvent::Submit(text)) => {
            STATE.with_borrow_mut(|state| {
               if let Some(open) = state.open.as_mut() {
                  open.name = text;
               }
            });
            create().await;
         },
         (Hook::Copy, UiEvent::Toggled(on)) => STATE.with_borrow_mut(|state| {
            if let Some(open) = state.open.as_mut().filter(|open| !open.saving) {
               open.copy = on;
            }
         }),
         (Hook::Create, UiEvent::Press) => create().await,
         (Hook::Cancel, UiEvent::Press) | (Hook::Dialog, UiEvent::Dismissed) => STATE.with_borrow_mut(|state| {
            if state.open.as_ref().is_some_and(|open| !open.saving) || matches!(tag, Hook::Dialog) {
               state.open = None;
            }
         }),
         _ => {},
      }
   }
}
