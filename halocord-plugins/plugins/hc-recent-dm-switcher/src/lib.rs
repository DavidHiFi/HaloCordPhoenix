mod logic;

use std::{
   cell::RefCell,
   collections::HashMap,
};

use exports::sunbird::plugin::{
   commands_handler::Outcome,
   ui_handler::Event as UiEvent,
};
use sunbird::plugin::{
   commands::{
      Command,
      register,
   },
   discord::get,
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::{
      defer,
      now,
      sleep,
   },
   json::Value,
   log::{
      Level,
      write,
   },
   storage,
   types::Place,
   ui::{
      Align,
      Component,
      Dialog,
      DialogSize,
      Image,
      Mounted,
      Node,
      Shortcut,
      Space,
      Stack,
      Text,
      TextStyle,
      add_shortcut,
      current_place,
      navigate,
      notify,
      open_dialog,
      toast,
   },
};
use sunbird_sdk::Event;

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Visual {
   #[choice(value = "overlay", label = "Overlay (picker box)")]
   Overlay,
   #[choice(value = "toast", label = "Toast (status message)")]
   Toast,
   #[choice(value = "off", label = "Off")]
   Off,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum OverlayMode {
   #[choice(value = "row", label = "Row of recent DMs")]
   Row,
   #[choice(value = "current", label = "Current DM only")]
   Current,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(key = "visualStyle", title = "While stepping, show", description = "What appears while you step through recent DMs", default = Visual::Overlay)]
   visual:        Visual,
   #[setting(key = "overlayMode", title = "Overlay shows", description = "A row of recent DMs, or only the one being landed on", default = OverlayMode::Row)]
   overlay_mode:  OverlayMode,
   #[setting(key = "amountOfUsers", title = "Recent DMs kept", description = "How many recent DMs to remember and step through, 1 to 100", default = 20.0)]
   amount:        f64,
   #[setting(key = "overlayRowLength", title = "DMs per picker row", description = "How many recent DMs fit on one picker row, 3 to 7", default = 5.0)]
   row_length:    f64,
   #[setting(key = "overlayShowAvatars", title = "Show avatars in the picker", description = "Show each person's picture in the picker", default = true)]
   avatars:       bool,
   #[setting(
      key = "overlayHoldMs",
      title = "Picker stays for",
      description = "Milliseconds the picker stays after the last press. A pause of 1500 ms ends a run of presses",
      default = 1500.0
   )]
   hold_ms:       f64,
   #[setting(key = "nextKeys", title = "Next DM keys", description = "Step to the next older recent DM. Needs Ctrl or Alt", default = "ctrl+tab")]
   next_keys:     String,
   #[setting(key = "previousKeys", title = "Previous DM keys", description = "Step back to the newest recent DM. Needs Ctrl or Alt", default = "ctrl+shift+tab")]
   previous_keys: String,
   #[setting(key = "clearCommand", title = "Add /recentdmclear", description = "Add a command that forgets your recent DM history", default = true)]
   clear_command: bool,
}

const NEXT: u32 = 1;
const PREVIOUS: u32 = 2;
const CLOSE: u32 = 3;
const CLEAR: u32 = 4;
const READ: u32 = 100;
const ROOT: u32 = 500;
const CARD: u32 = 501;
/// Direct message and group DM channel types.
const DM_TYPES: [u64; 2] = [1, 3];

struct State {
   hooks:     Vec<Subscription>,
   next:      Option<Mounted>,
   previous:  Option<Mounted>,
   command:   Option<Command>,
   history:   Vec<u64>,
   snapshot:  Vec<u64>,
   index:     Option<usize>,
   last_at:   u64,
   generation: u64,
   types:     HashMap<u64, u64>,
   dms:       Vec<u64>,
   names:     HashMap<u64, (String, String)>,
   dialog:    Option<Mounted>,
   root:      Option<Node>,
   cards:     Vec<Node>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State {
      hooks: Vec::new(),
      next: None,
      previous: None,
      command: None,
      history: Vec::new(),
      snapshot: Vec::new(),
      index: None,
      last_at: 0,
      generation: 0,
      types: HashMap::new(),
      dms: Vec::new(),
      names: HashMap::new(),
      dialog: None,
      root: None,
      cards: Vec::new(),
   });
}

fn cap(options: &Options) -> usize {
   options.amount.clamp(1.0, 100.0) as usize
}

fn snowflake(value: &Value) -> Option<u64> {
   value.text().and_then(|text| text.parse().ok()).or_else(|| value.unsigned())
}

fn save_history() {
   let text = STATE.with_borrow(|state| logic::id_text(&state.history));
   if storage::set("history", &text).is_err() {
      write(Level::Info, "hc-recent-dm-switcher: could not save the DM history");
   }
}

/// Marks a channel learned as a DM or group DM.
fn learn_dm(channel: u64) {
   STATE.with_borrow_mut(|state| {
      if !state.dms.contains(&channel) {
         state.dms.push(channel);
      }
   });
}

fn is_dm(channel: u64) -> bool {
   STATE.with_borrow(|state| {
      state.dms.contains(&channel) || state.types.get(&channel).is_some_and(|kind| DM_TYPES.contains(kind))
   })
}

/// Puts the open DM at the front of the remembered list.
fn record(channel: Option<u64>, options: &Options) {
   let Some(channel) = channel.filter(|channel| is_dm(*channel)) else {
      return;
   };
   STATE.with_borrow_mut(|state| {
      state.history = logic::front(&state.history, channel, cap(options));
   });
   save_history();
}

fn bind(tag: u32, text: &str, held: &mut Option<Mounted>) {
   *held = None;
   let Some(keys) = logic::shortcut(text) else {
      if !text.trim().is_empty() {
         toast(&format!("Recent DM Switcher: \"{text}\" is not a key combination. Use one like ctrl+tab"));
      }
      return;
   };
   match add_shortcut(tag, &Shortcut { key: keys.key, ctrl: keys.ctrl, shift: keys.shift, alt: keys.alt }) {
      Ok(mounted) => *held = Some(mounted),
      Err(err) => write(Level::Info, &format!("hc-recent-dm-switcher: no keys for {text}: {}", err.name())),
   }
}

fn sync(options: &Options) {
   STATE.with_borrow_mut(|state| {
      let (next, previous) = (options.next_keys.clone(), options.previous_keys.clone());
      bind(NEXT, &next, &mut state.next);
      bind(PREVIOUS, &previous, &mut state.previous);
      state.command = None;
      if options.clear_command {
         match register(CLEAR, "recentdmclear", "Forget your recent DM history", None) {
            Ok(command) => state.command = Some(command),
            Err(err) => write(Level::Info, &format!("hc-recent-dm-switcher: no command: {err:?}")),
         }
      }
   });
}

/// A channel's (name, avatar link) for the picker, read from Discord and kept.
async fn display(channel: u64) -> (String, String) {
   if let Some(found) = STATE.with_borrow(|state| state.names.get(&channel).cloned()) {
      return found;
   }
   let mut shown = ("DM".to_owned(), String::new());
   if let Ok(reply) = get(format!("/channels/{channel}")).await
      && reply.status == 200
      && let Some(json) = Value::parse(&reply.body)
   {
      let kind = json.get("type").and_then(|value| value.unsigned()).unwrap_or(1);
      if kind == 3 {
         let name = json.get("name").and_then(|value| value.text()).unwrap_or_default();
         shown.0 = if name.is_empty() { "Group DM".to_owned() } else { name };
         if let Some(icon) = json.get("icon").and_then(|value| value.text()) {
            shown.1 = format!("https://cdn.discordapp.com/icons/{channel}/{icon}.png?size=64");
         }
      } else if let Some(recipients) = json.get("recipients")
         && let Some(user) = recipients.items().first()
         && let Some(id) = user.get("id").as_ref().and_then(snowflake)
      {
         let name = user
            .get("global_name")
            .and_then(|value| value.text())
            .or_else(|| user.get("username").and_then(|value| value.text()))
            .unwrap_or_default();
         shown.0 = if name.is_empty() { "DM".to_owned() } else { name };
         if let Some(avatar) = user.get("avatar").and_then(|value| value.text()) {
            shown.1 = format!("https://cdn.discordapp.com/avatars/{id}/{avatar}.png?size=64");
         }
      }
   }
   STATE.with_borrow_mut(|state| {
      state.names.insert(channel, shown.clone());
   });
   shown
}

fn card(tag: u32, component: &Component) -> Option<Node> {
   Node::create(tag, component)
      .inspect_err(|err| write(Level::Info, &format!("hc-recent-dm-switcher: no picker piece: {}", err.name())))
      .ok()
}

/// Draws or refreshes the picker box on the stepped-to DM.
async fn show_overlay(options: &Options, snapshot: &[u64], index: usize) {
   let row = options.row_length.clamp(3.0, 7.0) as usize;
   let (visible, at) = if options.overlay_mode == OverlayMode::Current {
      (vec![snapshot[index]], 0usize)
   } else {
      let (start, end, _, _) = logic::page(index, snapshot.len(), row);
      (snapshot[start..end].to_vec(), index - start)
   };
   let mut cards = Vec::new();
   for (slot, &channel) in visible.iter().enumerate() {
      let (name, avatar) = display(channel).await;
      let marker = if slot == at { "● " } else { "" };
      let line = Component::Text(Text {
         value: format!("{marker}{name}"),
         style: if slot == at { TextStyle::Heading } else { TextStyle::Body },
         color: None,
      });
      let Some(text_node) = card(CARD, &line) else {
         continue;
      };
      if options.avatars && !avatar.is_empty() {
         let picture = Component::Image(Image { url: avatar, width: 32, height: 32 });
         if let Some(image_node) = card(CARD, &picture) {
            image_node.insert(&text_node, None);
            cards.push(image_node);
            continue;
         }
      }
      cards.push(text_node);
   }
   STATE.with_borrow_mut(|state| {
      if state.root.is_none() {
         let root = card(ROOT, &Component::Column(Stack { gap: Space::Sm, align: Align::Start, wrap: false }));
         state.root = root;
      }
      let Some(root) = &state.root else {
         return;
      };
      for old in state.cards.drain(..) {
         root.remove(&old);
      }
      for node in &cards {
         root.insert(node, None);
      }
      state.cards = cards;
      if state.dialog.is_none()
         && let Some(root) = &state.root
      {
         match open_dialog(
            &Dialog { title: "Recent DMs".to_owned(), subtitle: None, size: DialogSize::Medium },
            root,
            None,
         ) {
            Ok(dialog) => state.dialog = Some(dialog),
            Err(err) => write(Level::Info, &format!("hc-recent-dm-switcher: no picker: {}", err.name())),
         }
      }
   });
}

fn close_overlay() {
   STATE.with_borrow_mut(|state| {
      state.dialog = None;
      state.root = None;
      state.cards.clear();
   });
}

/// One press: steps the run, lands on a DM, and shows the picker or toast.
async fn step(forward: bool, place: Place) {
   let options = Options::load();
   record(place.channel, &options);
   let at = now();
   let fresh = STATE.with_borrow(|state| state.snapshot.is_empty() || at.saturating_sub(state.last_at) > logic::IDLE_MS);
   if fresh {
      let mut ids = Vec::new();
      if let Some(channel) = place.channel.filter(|channel| is_dm(*channel)) {
         ids.push(channel);
      }
      let history: Vec<u64> = STATE.with_borrow(|state| state.history.clone());
      ids.extend(history);
      let snapshot = logic::cleaned(&ids, cap(&options));
      STATE.with_borrow_mut(|state| {
         state.snapshot = snapshot;
         state.index = None;
      });
   }
   let (snapshot, current) = STATE.with_borrow(|state| (state.snapshot.clone(), state.index));
   let Some(index) = logic::stepped(current, snapshot.len(), forward) else {
      let placed = !snapshot.is_empty();
      toast(if placed {
         "Recent DM Switcher: only one recent DM so far"
      } else {
         "Recent DM Switcher: open a DM first, then Ctrl+Tab steps through your recent ones"
      });
      return;
   };
   let target = snapshot[index];
   STATE.with_borrow_mut(|state| {
      state.index = Some(index);
      state.last_at = at;
      state.generation = state.generation.wrapping_add(1);
   });
   let generation = STATE.with_borrow(|state| state.generation);
   if let Err(err) = navigate(None, target, None) {
      toast(&format!("Recent DM Switcher: could not open that DM ({})", err.name()));
      return;
   }
   record(Some(target), &options);
   match options.visual {
      Visual::Overlay => {
         show_overlay(&options, &snapshot, index).await;
         defer(CLOSE, generation);
      },
      Visual::Toast => {
         let (name, _) = display(target).await;
         notify("Recent DM Switcher", Some(&format!("Switching to: {name}")), false);
      },
      Visual::Off => {},
   }
}

struct RecentDmSwitcher;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway, discord_read],
   description: "Steps through your most recent DMs with Ctrl+Tab and Ctrl+Shift+Tab",
   version: "0.1.0",
   author: "HaloCord (from Equicord's RecentDMSwitcher by mmeta)",
   enabled: false,
)]
impl Plugin for RecentDmSwitcher {
   async fn init() -> Result<(), String> {
      let cap_now = cap(&Options::load());
      if let Some(saved) = storage::get("history") {
         let ids = logic::cleaned(&logic::id_list(&saved), cap_now);
         STATE.with_borrow_mut(|state| state.history = ids);
      }
      sync(&Options::load());
      let mut hooks = Vec::new();
      for (index, event) in [
         Event::MessageCreate.name(),
         Event::ChannelCreate.name(),
         Event::ChannelUpdate.name(),
      ]
      .into_iter()
      .enumerate()
      {
         hooks.push(
            subscribe(
               READ + u32::try_from(index).unwrap_or(0),
               event,
               Filter { channel: None, guild: None, author: None },
            )
            .map_err(|err| err.name().to_owned())?,
         );
      }
      STATE.with_borrow_mut(|state| state.hooks = hooks);
      record(current_place().channel, &Options::load());
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      if matches!(key, OptionsKey::NextKeys | OptionsKey::PreviousKeys | OptionsKey::ClearCommand) {
         sync(&settings);
      }
   }

   async fn gateway_event(tag: u32, payload: &Payload) {
      let json = payload.json();
      match tag {
         READ => {
            if let Some(channel) = json.get("channel_id").as_ref().and_then(snowflake)
               && json.get("guild_id").is_none()
            {
               learn_dm(channel);
            }
            record(current_place().channel, &Options::load());
         },
         x if (READ + 1..=READ + 2).contains(&x) => {
            if let Some(channel) = json.get("id").as_ref().and_then(snowflake)
               && let Some(kind) = json.get("type").and_then(|value| value.unsigned())
            {
               STATE.with_borrow_mut(|state| {
                  state.types.insert(channel, kind);
               });
               if DM_TYPES.contains(&kind) {
                  learn_dm(channel);
               }
            }
         },
         _ => {},
      }
   }

   async fn ui_event(tag: u32, event: UiEvent, _place: Place) {
      if !matches!(event, UiEvent::Press) {
         return;
      }
      match tag {
         x if x == NEXT => step(true, current_place()).await,
         x if x == PREVIOUS => step(false, current_place()).await,
         _ => {},
      }
   }

   async fn command(tag: u32, _args: String, _place: Place) -> Outcome {
      if tag == CLEAR {
         STATE.with_borrow_mut(|state| {
            state.history.clear();
            state.snapshot.clear();
            state.index = None;
         });
         save_history();
         close_overlay();
         Outcome::Reply("Cleared your recent DM history".to_owned())
      } else {
         Outcome::None
      }
   }

   async fn deferred(tag: u32, generation: u64) {
      if tag != CLOSE {
         return;
      }
      let hold = Options::load().hold_ms.clamp(200.0, 30_000.0) as u32;
      sleep(hold).await;
      let current = STATE.with_borrow(|state| state.generation);
      if current == generation {
         close_overlay();
      }
   }
}
