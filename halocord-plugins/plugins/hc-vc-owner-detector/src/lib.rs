//! VC Owner Detector, from TestCord: voice bots that hand out temporary channels give the owner a
//! permission overwrite with a set of allow bits. Save a server and those bits, then right-click a
//! voice channel and pick Check VC Owner, or join one, to see who owns it. Alt+V opens the same
//! server list editor the original had.

mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler::Event as UiEvent;
use logic::Guild;
use sunbird::plugin::{
   discord::get,
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::{
      current_user,
      defer,
      sleep,
   },
   json::Value,
   log::{
      Level,
      write,
   },
   settings::{
      self,
      Value as SettingValue,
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
      Shortcut,
      Space,
      Stack,
      Text,
      TextStyle,
      UiError,
      add_menu_action,
      add_shortcut,
      open_dialog,
      toast,
   },
};
use sunbird_sdk::Event;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "guildidetectionslol",
      title = "Guild detection data",
      description = "Guild detection data",
      default = ""
   )]
   guilds: String,
   #[setting(
      key = "amivcowner",
      title = "Am I the VC owner",
      description = "Am I the VC owner",
      default = false
   )]
   owner:  bool,
}

const MENU: u32 = 1;
const VOICE: u32 = 2;
const CHANNELS: u32 = 3;
const KEYS: u32 = 4;
const JOINED: u32 = 5;
const ROOT: u32 = 10;
const NEW_NAME: u32 = 11;
const NEW_PERMS: u32 = 12;
const ADD: u32 = 13;
const CLOSE: u32 = 14;
/// Saved rows use `ROWS + row * 4 + field`: 0 the server id, 1 the permissions, 2 Remove.
const ROWS: u32 = 100;

#[derive(Default)]
struct State {
   handles:  Vec<Subscription>,
   row:      Option<Action>,
   keys:     Option<Mounted>,
   /// The voice channel you are in, as the original's `clientOldChannelId`.
   voice:    Option<u64>,
   /// Bumped on each join so only the newest one-second check runs.
   joins:    u64,
   dialog:   Option<Mounted>,
   new_name: String,
   new_perm: String,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn saved() -> Vec<Guild> {
   let text = Options::load().guilds;
   let Some(list) = Value::parse(&text) else {
      return Vec::new();
   };
   list
      .items()
      .into_iter()
      .map(|item| Guild {
         name:  item.get("name").and_then(|value| value.text()).unwrap_or_default(),
         perms: item.get("permrequirements").and_then(|value| value.text()).unwrap_or_default(),
      })
      .collect()
}

fn save(guilds: &[Guild]) {
   let _ = settings::set("guildidetectionslol", &SettingValue::Text(logic::render(guilds)));
}

fn set_owner(on: bool) {
   let _ = settings::set("amivcowner", &SettingValue::Switch(on));
}

fn text(value: Option<Value>) -> Option<String> {
   value.and_then(|value| value.text())
}

async fn fetch(path: String) -> Option<Value> {
   let reply = get(path).await.ok()?;
   if reply.status != 200 {
      return None;
   }
   Value::parse(&reply.body)
}

/// Nickname in the server, then display name, then username.
async fn owner_name(guild: u64, user: u64) -> String {
   if let Some(member) = fetch(format!("/guilds/{guild}/members/{user}")).await {
      let account = member.get("user");
      return logic::shown_name(
         text(member.get("nick")).as_deref(),
         text(account.as_ref().and_then(|user| user.get("global_name"))).as_deref(),
         text(account.as_ref().and_then(|user| user.get("username"))).as_deref(),
      );
   }
   let account = fetch(format!("/users/{user}")).await;
   logic::shown_name(
      None,
      text(account.as_ref().and_then(|user| user.get("global_name"))).as_deref(),
      text(account.as_ref().and_then(|user| user.get("username"))).as_deref(),
   )
}

/// The original's check. `loud` shows its notices; the quiet one only marks you as the owner.
async fn check(channel: u64, loud: bool) {
   let say = |words: &str| {
      if loud {
         toast(words);
      }
   };
   let Some(data) = fetch(format!("/channels/{channel}")).await else {
      say("No guild or channel found!");
      return;
   };
   let Some(guild) = text(data.get("guild_id")).and_then(|id| id.parse::<u64>().ok()) else {
      say("No guild or channel found!");
      return;
   };
   let Some(setting) = saved().into_iter().find(|saved| saved.name.trim() == guild.to_string())
   else {
      say("This guild is not configured for VC owner detection!");
      return;
   };
   let Some(overwrites) = data.get("permission_overwrites") else {
      say("No permission overwrites found in this channel!");
      return;
   };
   let me = current_user();
   let mut found = false;
   for overwrite in overwrites.items() {
      // The original only counted overwrites for a person, never a role.
      if overwrite.get("type").and_then(|kind| kind.unsigned()) != Some(1) {
         continue;
      }
      let allow = text(overwrite.get("allow")).unwrap_or_default();
      let Some(user) = text(overwrite.get("id")).and_then(|id| id.parse::<u64>().ok()) else {
         continue;
      };
      if !logic::owns(&allow, &setting.perms) {
         continue;
      }
      found = true;
      if me == Some(user) {
         set_owner(true);
      }
      if loud {
         toast(&format!("Current VC Owner: {}", owner_name(guild, user).await));
      }
   }
   if !found {
      say("No VC owner found with the configured permissions!");
   }
}

/// Your own voice moves: a join or switch checks the new channel after a second, and leaving
/// clears "Am I the VC owner".
fn voice_moved(seat: &Value) {
   let me = current_user();
   let user = seat.get("user_id").and_then(|id| id.text()).and_then(|id| id.parse::<u64>().ok());
   if me.is_none() || user != me {
      return;
   }
   let channel =
      seat.get("channel_id").and_then(|id| id.text()).and_then(|id| id.parse::<u64>().ok());
   let joined = STATE.with_borrow_mut(|state| {
      let old = std::mem::replace(&mut state.voice, channel);
      if old == channel {
         return None;
      }
      if old.is_some() && channel.is_none() {
         return Some(None);
      }
      state.joins += 1;
      Some(Some(state.joins))
   });
   match joined {
      Some(Some(join)) => defer(JOINED, join),
      Some(None) if Options::load().owner => {
         write(Level::Info, "vc-owner-detector: You (owner) left VC");
         set_owner(false);
      },
      _ => {},
   }
}

fn stack(gap: Space, align: Align, row: bool) -> Component {
   let stack = Stack { gap, align, wrap: false };
   if row { Component::Row(stack) } else { Component::Column(stack) }
}

fn label(words: &str, style: TextStyle) -> Result<Node, UiError> {
   Node::create(ROOT, &Component::Text(Text { value: words.to_owned(), style, color: None }))
}

fn field(tag: u32, value: &str, hint: &str) -> Result<Node, UiError> {
   Node::create(tag, &Component::Input(Input {
      initial:     value.to_owned(),
      placeholder: hint.to_owned(),
      style:       InputStyle::Plain,
      multiline:   false,
   }))
}

fn button(tag: u32, words: &str, style: ButtonStyle) -> Result<Node, UiError> {
   Node::create(tag, &Component::Button(Button {
      label: words.to_owned(),
      icon: None,
      style,
      active: false,
      disabled: false,
   }))
}

/// The original's Alt+V box: add a server, then edit or remove the saved ones.
fn open_editor() {
   let (name, perm) = STATE.with_borrow(|state| (state.new_name.clone(), state.new_perm.clone()));
   let guilds = saved();
   let built = (|| {
      let root = Node::create(ROOT, &stack(Space::Md, Align::Stretch, false))?;
      root.insert(&label("Add New Guild", TextStyle::Heading)?, None);
      let add = Node::create(ROOT, &stack(Space::Sm, Align::Center, true))?;
      add.insert(&field(NEW_NAME, &name, "Guild ID")?, None);
      add.insert(&field(NEW_PERMS, &perm, "Permission Requirements")?, None);
      add.insert(&button(ADD, "Add Guild", ButtonStyle::Primary)?, None);
      root.insert(&add, None);
      if !guilds.is_empty() {
         root.insert(&label("Current Guilds", TextStyle::Heading)?, None);
         for (index, guild) in (0u32..).zip(&guilds) {
            let base = ROWS + index * 4;
            let row = Node::create(ROOT, &stack(Space::Sm, Align::Center, true))?;
            row.insert(&field(base, &guild.name, "Guild ID")?, None);
            row.insert(&field(base + 1, &guild.perms, "Permission Requirements")?, None);
            row.insert(&button(base + 2, "Remove", ButtonStyle::Danger)?, None);
            root.insert(&row, None);
         }
      }
      let footer = Node::create(ROOT, &stack(Space::Sm, Align::End, true))?;
      // Not the primary style: Enter presses the footer's primary button, and the original's
      // Enter in a field never closed the box.
      footer.insert(&button(CLOSE, "Close", ButtonStyle::Secondary)?, None);
      let look = Dialog {
         title:    "VC Owner Detection Settings".to_owned(),
         subtitle: None,
         size:     DialogSize::Large,
      };
      open_dialog(&look, &root, Some(&footer))
   })();
   match built {
      Ok(dialog) => STATE.with_borrow_mut(|state| {
         // The old box closes as its handle drops, after the new one is open.
         state.dialog = Some(dialog);
      }),
      Err(err) => write(Level::Info, &format!("vc-owner-detector: no editor ({})", err.name())),
   }
}

fn add_guild() {
   let (name, perm) = STATE.with_borrow(|state| (state.new_name.clone(), state.new_perm.clone()));
   if name.trim().is_empty() {
      return;
   }
   let mut guilds = saved();
   guilds.push(Guild { name: name.trim().to_owned(), perms: perm.trim().to_owned() });
   save(&guilds);
   STATE.with_borrow_mut(|state| {
      state.new_name.clear();
      state.new_perm.clear();
   });
   open_editor();
}

/// A saved row's edit or Remove press.
fn row_event(tag: u32, event: UiEvent) {
   let (index, part) = (((tag - ROWS) / 4) as usize, (tag - ROWS) % 4);
   let mut guilds = saved();
   if index >= guilds.len() {
      return;
   }
   match (part, event) {
      (0, UiEvent::Input(value) | UiEvent::Submit(value)) => guilds[index].name = value,
      (1, UiEvent::Input(value) | UiEvent::Submit(value)) => guilds[index].perms = value,
      (2, UiEvent::Press) => {
         guilds.remove(index);
         save(&guilds);
         open_editor();
         return;
      },
      _ => return,
   }
   save(&guilds);
}

struct VcOwnerDetector;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway, discord_read],
   enabled: false,
   description: "Tools to detect the owner of VC",
   version: "0.1.0",
   author: "HaloCord (from TestCord's VCOwnerDetector by dot)",
)]
impl Plugin for VcOwnerDetector {
   async fn init() -> Result<(), String> {
      set_owner(false);
      let all = || Filter { channel: None, guild: None, author: None };
      let mut handles = Vec::new();
      for (tag, event) in [(VOICE, Event::VoiceStateUpdate), (CHANNELS, Event::ChannelUpdate)] {
         match subscribe(tag, event.name(), all()) {
            Ok(handle) => handles.push(handle),
            Err(err) => write(Level::Info, &format!("vc-owner-detector: {}", err.name())),
         }
      }
      let row = MenuAction {
         row:         Choice { label: "Check VC Owner".to_owned(), icon: None, danger: false },
         priority:    0,
         conditional: false,
         children:    Vec::new(),
      };
      let row = match add_menu_action(MENU, MenuTarget::Channel, &row) {
         Ok(placed) => Some(placed),
         Err(err) => {
            write(Level::Info, &format!("vc-owner-detector: no channel row ({})", err.name()));
            None
         },
      };
      let alt_v = Shortcut { key: "v".to_owned(), ctrl: false, shift: false, alt: true };
      let keys = match add_shortcut(KEYS, &alt_v) {
         Ok(keys) => Some(keys),
         Err(err) => {
            write(Level::Info, &format!("vc-owner-detector: no Alt+V ({})", err.name()));
            None
         },
      };
      STATE.with_borrow_mut(|state| {
         state.handles = handles;
         state.row = row;
         state.keys = keys;
      });
      Ok(())
   }

   async fn menu_action(_tag: u32, _child: Option<u32>, _target: MenuTarget, id: u64) {
      check(id, true).await;
   }

   async fn gateway_event(tag: u32, payload: &Payload) {
      let json = payload.json();
      if tag == VOICE {
         voice_moved(&json);
         return;
      }
      // In place of the original's two-second timer: an edit to your voice channel's
      // permissions checks it again, quietly.
      let channel = json.get("id").and_then(|id| id.text()).and_then(|id| id.parse::<u64>().ok());
      let mine = STATE.with_borrow(|state| state.voice);
      if let Some(channel) = channel.filter(|channel| Some(*channel) == mine) {
         check(channel, false).await;
      }
   }

   async fn deferred(tag: u32, join: u64) {
      if tag != JOINED {
         return;
      }
      // Small delay to let the channel load, as in the original.
      sleep(1000).await;
      let (newest, channel) = STATE.with_borrow(|state| (state.joins, state.voice));
      if let (true, Some(channel)) = (newest == join, channel) {
         check(channel, true).await;
      }
   }

   async fn ui_event(tag: u32, event: UiEvent, _place: Place) {
      match (tag, event) {
         (KEYS, UiEvent::Press) => open_editor(),
         (NEW_NAME, UiEvent::Input(value) | UiEvent::Submit(value)) => {
            STATE.with_borrow_mut(|state| state.new_name = value);
         },
         (NEW_PERMS, UiEvent::Input(value) | UiEvent::Submit(value)) => {
            STATE.with_borrow_mut(|state| state.new_perm = value);
         },
         (ADD, UiEvent::Press) => add_guild(),
         (CLOSE, UiEvent::Press) | (_, UiEvent::Dismissed) => {
            STATE.with_borrow_mut(|state| state.dialog = None);
         },
         (tag, event) if tag >= ROWS => row_event(tag, event),
         _ => {},
      }
   }
}
