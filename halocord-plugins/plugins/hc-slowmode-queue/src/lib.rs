mod logic;

use std::{
   cell::RefCell,
   collections::HashMap,
};

use exports::sunbird::plugin::{
   messages_handler::Verdict,
   ui_handler::Event,
};
use logic::{
   Overwrite,
   Queue,
};
use sunbird::plugin::{
   discord::get,
   discord_write::{
      Write,
      WriteMethod,
      send as write,
   },
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::{
      current_user,
      defer,
      now,
      sleep,
   },
   json::Value as Json,
   messages::{
      SendHook,
      hook_send,
   },
   types::{
      Icon,
      Place,
   },
   ui::{
      Align,
      Button,
      ButtonStyle,
      Component,
      Input,
      InputStyle,
      Mounted,
      Node,
      Space,
      Stack,
      Text,
      TextStyle,
      UiError,
      mount,
      open_page,
      toast,
   },
};
use sunbird_sdk::Slot;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "marginMs",
      title = "Extra wait",
      description = "Milliseconds to wait after slowmode ends, for lag and clock drift",
      default = 120.0
   )]
   margin:   f64,
   #[setting(
      key = "maxQueue",
      title = "Most held per channel",
      description = "How many messages one channel can hold at once",
      default = 5.0
   )]
   max:      f64,
   #[setting(
      key = "toastOnQueue",
      title = "Toast when held",
      description = "Say so when a message is held for later",
      default = true
   )]
   on_queue: bool,
   #[setting(
      key = "toastOnSent",
      title = "Toast when sent",
      description = "Say so when a held message goes out",
      default = false
   )]
   on_sent:  bool,
   #[setting(
      key = "showButton",
      title = "Button in the header",
      description = "Show a button at the top right that lists and edits the held messages",
      default = true
   )]
   button:   bool,
}

#[derive(Clone, Copy)]
struct Info {
   limit_ms: u64,
   bypass:   bool,
}

struct Page {
   _mounted: Mounted,
   channel:  u64,
   status:   Node,
   list:     Node,
   shown:    Vec<Node>,
}

#[derive(Default)]
struct State {
   queue:    Queue,
   info:     HashMap<u64, Info>,
   last:     HashMap<u64, u64>,
   looking:  Vec<u64>,
   flushing: Vec<u64>,
   hook:     Option<SendHook>,
   watch:    Vec<Subscription>,
   button:   Option<Mounted>,
   page:     Option<Page>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

const LOOKUP: u32 = 0;
const FLUSH: u32 = 1;
const BUTTON: u32 = 0;
const ROOT: u32 = 1;
const INPUT: u32 = 2;
const CLEAR: u32 = 3;
const QUIET: u32 = 4;
const REMOVE: u32 = 1000;
const OWN_MESSAGE: u32 = 0;
const CHANGED: u32 = 1;

fn options_max(options: &Options) -> usize {
   options.max.clamp(1.0, 50.0) as usize
}

fn margin() -> u64 {
   Options::load().margin.clamp(0.0, 10_000.0) as u64
}

fn id(json: &Json, key: &str) -> Option<u64> {
   let value = json.get(key)?;
   value.unsigned().or_else(|| value.text()?.parse().ok())
}

async fn read(path: String) -> Option<Json> {
   let response = get(path).await.ok()?;
   if !(200..300).contains(&response.status) {
      return None;
   }
   Json::parse(&response.body)
}

/// Reads a channel's slowmode and whether your roles let you skip it.
async fn look_up(channel: u64) -> Option<Info> {
   let me = current_user()?;
   let data = read(format!("/channels/{channel}")).await?;
   let limit_ms = id(&data, "rate_limit_per_user").unwrap_or(0) * 1000;
   let Some(guild) = id(&data, "guild_id").filter(|_| limit_ms > 0) else {
      return Some(Info { limit_ms, bypass: false });
   };
   let over: Vec<Overwrite> = data
      .get("permission_overwrites")
      .map(|list| list.items())
      .unwrap_or_default()
      .iter()
      .filter_map(|entry| {
         Some(Overwrite {
            id:     id(entry, "id")?,
            member: id(entry, "type") == Some(1),
            allow:  id(entry, "allow").unwrap_or(0),
            deny:   id(entry, "deny").unwrap_or(0),
         })
      })
      .collect();
   let server = read(format!("/guilds/{guild}")).await;
   let member = read(format!("/guilds/{guild}/members/{me}")).await;
   let (Some(server), Some(member)) = (server, member) else {
      return Some(Info { limit_ms, bypass: false });
   };
   let roles: Vec<u64> = member
      .get("roles")
      .map(|list| list.items())
      .unwrap_or_default()
      .iter()
      .filter_map(|role| role.text()?.parse().ok())
      .collect();
   let base = server
      .get("roles")
      .map(|list| list.items())
      .unwrap_or_default()
      .iter()
      .filter(|role| id(role, "id").is_some_and(|role| role == guild || roles.contains(&role)))
      .fold(0, |bits, role| bits | id(role, "permissions").unwrap_or(0));
   let owner = id(&server, "owner_id") == Some(me);
   Some(Info { limit_ms, bypass: logic::bypasses(owner, base, guild, me, &roles, &over) })
}

fn text(value: String, style: TextStyle) -> Component {
   Component::Text(Text { value, style, color: None })
}

fn button(label: String, style: ButtonStyle) -> Component {
   Component::Button(Button { label, icon: None, style, active: false, disabled: false })
}

fn column(gap: Space) -> Component {
   Component::Column(Stack { gap, align: Align::Stretch, wrap: false })
}

fn status(state: &State, channel: u64) -> String {
   let held = state.queue.count(channel);
   match state.info.get(&channel) {
      None => format!("{held} held. Slowmode here is not known until you send once."),
      Some(info) if info.limit_ms == 0 => format!("{held} held. This channel has no slowmode."),
      Some(info) if info.bypass => format!("{held} held. Your roles skip slowmode here."),
      Some(info) => {
         let left = logic::remaining(state.last.get(&channel).copied(), info.limit_ms, 0, now());
         let next = if left == 0 { "now".to_owned() } else { format!("in {}", logic::short(left)) };
         format!("{held} held. Slowmode {}s, next send {next}.", info.limit_ms / 1000)
      },
   }
}

fn refresh() {
   let result = STATE.with_borrow_mut(|state| -> Result<(), UiError> {
      let line = state.page.as_ref().map(|page| status(state, page.channel));
      let held: Vec<_> = state
         .page
         .as_ref()
         .map(|page| state.queue.held.iter().filter(|held| held.channel == page.channel).cloned())
         .into_iter()
         .flatten()
         .collect();
      let Some(page) = &mut state.page else {
         return Ok(());
      };
      page.status.update(&text(line.unwrap_or_default(), TextStyle::Muted))?;
      for old in page.shown.drain(..) {
         page.list.remove(&old);
      }
      for held in held {
         let label = format!("Remove: {}", held.text.chars().take(80).collect::<String>());
         let row = Node::create(REMOVE + held.id, &button(label, ButtonStyle::Secondary))?;
         page.list.insert(&row, None);
         page.shown.push(row);
      }
      Ok(())
   });
   if let Err(err) = result {
      toast(&format!("Slowmode Queue could not redraw: {}", err.name()));
   }
}

fn open(channel: u64) -> Result<(), UiError> {
   let root = Node::create(ROOT, &column(Space::Md))?;
   let hint = "Held messages go out on their own once slowmode allows. Discord can lock the \
               message box during slowmode, so you can also type one here to hold it.";
   root.insert(&Node::create(QUIET, &text(hint.to_owned(), TextStyle::Muted))?, None);
   let status = Node::create(QUIET, &text(String::new(), TextStyle::Body))?;
   root.insert(&status, None);
   let input = Input {
      initial:     String::new(),
      placeholder: "Message to send when slowmode ends".to_owned(),
      style:       InputStyle::Plain,
      multiline:   false,
   };
   root.insert(&Node::create(INPUT, &Component::Input(input))?, None);
   let list = Node::create(QUIET, &column(Space::Sm))?;
   root.insert(&list, None);
   let clear = button("Clear this channel".into(), ButtonStyle::Ghost);
   root.insert(&Node::create(CLEAR, &clear)?, None);
   let mounted = open_page("Slowmode Queue", &root)?;
   STATE.with_borrow_mut(|state| {
      state.page = Some(Page { _mounted: mounted, channel, status, list, shown: Vec::new() });
   });
   refresh();
   Ok(())
}

fn sync_button(options: &Options) {
   STATE.with_borrow_mut(|state| state.button = None);
   if !options.button {
      return;
   }
   let look = Component::Button(Button {
      label:    "Slowmode Queue".to_owned(),
      icon:     Some(Icon::Mana("Timer".to_owned())),
      style:    ButtonStyle::Icon,
      active:   false,
      disabled: false,
   });
   match Node::create(BUTTON, &look).and_then(|node| mount(Slot::HeaderActions.name(), &node)) {
      Ok(mounted) => STATE.with_borrow_mut(|state| state.button = Some(mounted)),
      Err(err) => toast(&format!("Slowmode Queue has no button: {}", err.name())),
   }
}

/// Holds `text` for `channel` and starts sending when it can.
fn hold(channel: u64, text: String) -> bool {
   let options = Options::load();
   let held = STATE.with_borrow_mut(|state| state.queue.push(channel, text, options_max(&options)));
   if held.is_none() {
      toast("Slowmode Queue is already holding as many as it may for this channel");
      return false;
   }
   if options.on_queue {
      let wait = STATE.with_borrow(|state| {
         let info = state.info.get(&channel).copied();
         let last = state.last.get(&channel).copied();
         info.map_or(0, |info| logic::remaining(last, info.limit_ms, 0, now()))
      });
      toast(&format!("Held for slowmode, sending in {}", logic::short(wait)));
   }
   defer(FLUSH, channel);
   refresh();
   true
}

async fn post(channel: u64, text: &str) -> Result<(), Option<u64>> {
   let body = Json::parse("{}").expect("an empty object parses");
   body.set("content", &json_string(text));
   let request = Write {
      method: WriteMethod::Post,
      path:   format!("/channels/{channel}/messages"),
      body:   Some(body.to_text()),
   };
   let response = write(request).await.map_err(|_| None)?;
   match response.status {
      200..300 => Ok(()),
      429 => {
         let after = Json::parse(&response.body)
            .and_then(|json| json.get("retry_after")?.number())
            .unwrap_or(1.0);
         Err(Some((after.clamp(0.1, 3600.0) * 1000.0) as u64))
      },
      _ => Err(None),
   }
}

fn json_string(text: &str) -> String {
   let mut out = String::from("\"");
   for c in text.chars() {
      match c {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         c if u32::from(c) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(c))),
         c => out.push(c),
      }
   }
   out.push('"');
   out
}

async fn flush(channel: u64) {
   if STATE.with_borrow(|state| state.flushing.contains(&channel)) {
      return;
   }
   STATE.with_borrow_mut(|state| state.flushing.push(channel));
   if STATE.with_borrow(|state| !state.info.contains_key(&channel))
      && let Some(info) = look_up(channel).await
   {
      STATE.with_borrow_mut(|state| state.info.insert(channel, info));
   }
   loop {
      let wait = STATE.with_borrow(|state| {
         let limit = state.info.get(&channel).map_or(0, |info| info.limit_ms);
         logic::remaining(state.last.get(&channel).copied(), limit, margin(), now())
      });
      if wait > 0 {
         sleep(wait.min(3_600_000) as u32).await;
         refresh();
      }
      let Some(held) = STATE.with_borrow(|state| state.queue.first(channel).cloned()) else {
         break;
      };
      match post(channel, &held.text).await {
         Ok(()) => {
            STATE.with_borrow_mut(|state| {
               state.queue.remove(held.id);
               state.last.insert(channel, now());
            });
            if Options::load().on_sent {
               toast("Slowmode Queue sent a held message");
            }
         },
         Err(Some(retry)) => sleep(retry.min(3_600_000) as u32).await,
         Err(None) => {
            STATE.with_borrow_mut(|state| state.queue.remove(held.id));
            toast("Slowmode Queue could not send a held message, so it was dropped");
         },
      }
      refresh();
   }
   STATE.with_borrow_mut(|state| state.flushing.retain(|other| *other != channel));
}

struct SlowmodeQueue;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [messages, gateway, discord_read, discord_write],
   description: "Holds messages sent during slowmode and sends them as soon as the wait is over",
   version: "0.1.1",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for SlowmodeQueue {
   async fn init() -> Result<(), String> {
      let all = || Filter { channel: None, guild: None, author: None };
      let watch = [
         (OWN_MESSAGE, "MESSAGE_CREATE"),
         (CHANGED, "CHANNEL_UPDATE"),
         (CHANGED, "GUILD_ROLE_UPDATE"),
         (CHANGED, "GUILD_MEMBER_UPDATE"),
      ]
      .into_iter()
      .map(|(tag, event)| subscribe(tag, event, all()))
      .collect::<Result<Vec<_>, _>>()
      .map_err(|err| format!("{err:?}"))?;
      STATE.with_borrow_mut(|state| {
         state.watch = watch;
         state.hook = Some(hook_send(0));
      });
      sync_button(&Options::load());
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      if matches!(key, OptionsKey::Button) {
         sync_button(&options);
      }
   }

   fn send(_tag: u32, text: String, place: Place) -> Verdict {
      let (Some(channel), Some(_)) = (place.channel, place.guild) else {
         return Verdict::Keep;
      };
      let at = now();
      let info = STATE.with_borrow(|state| state.info.get(&channel).copied());
      let Some(info) = info else {
         let new = STATE.with_borrow_mut(|state| {
            state.last.insert(channel, at);
            let new = !state.looking.contains(&channel);
            if new {
               state.looking.push(channel);
            }
            new
         });
         if new {
            defer(LOOKUP, channel);
         }
         return Verdict::Keep;
      };
      if info.bypass || info.limit_ms == 0 {
         return Verdict::Keep;
      }
      let (wait, waiting) = STATE.with_borrow(|state| {
         let last = state.last.get(&channel).copied();
         (logic::remaining(last, info.limit_ms, margin(), at), state.queue.count(channel))
      });
      if wait == 0 && waiting == 0 {
         STATE.with_borrow_mut(|state| state.last.insert(channel, at));
         return Verdict::Keep;
      }
      if hold(channel, text) { Verdict::Drop } else { Verdict::Keep }
   }

   async fn deferred(tag: u32, channel: u64) {
      if tag == LOOKUP {
         let info = look_up(channel).await;
         STATE.with_borrow_mut(|state| {
            state.looking.retain(|other| *other != channel);
            if let Some(info) = info {
               state.info.insert(channel, info);
            }
         });
      } else if tag == FLUSH {
         flush(channel).await;
      }
   }

   async fn gateway_event(tag: u32, payload: &Payload) {
      let json = payload.json();
      if tag == CHANGED {
         STATE.with_borrow_mut(|state| state.info.clear());
         return;
      }
      let author = json.get("author").and_then(|author| id(&author, "id"));
      if let (Some(channel), Some(author)) = (id(&json, "channel_id"), author)
         && Some(author) == current_user()
      {
         STATE.with_borrow_mut(|state| {
            let at = now();
            let old = state.last.get(&channel).copied().unwrap_or(0);
            state.last.insert(channel, old.max(at.saturating_sub(1000)));
         });
      }
   }

   async fn ui_event(tag: u32, event: Event, place: Place) {
      let channel = STATE.with_borrow(|state| state.page.as_ref().map(|page| page.channel));
      match (tag, event) {
         (BUTTON, Event::Press) => {
            let Some(here) = place.channel else {
               toast("Open a channel first");
               return;
            };
            STATE.with_borrow_mut(|state| state.page = None);
            if let Err(err) = open(here) {
               toast(&format!("Slowmode Queue could not open: {}", err.name()));
            }
         },
         (ROOT, Event::Dismissed) => STATE.with_borrow_mut(|state| state.page = None),
         (INPUT, Event::Submit(text)) if !text.trim().is_empty() => {
            if let Some(channel) = channel
               && hold(channel, text)
            {
               toast("Held. It goes out when slowmode allows.");
            }
         },
         (CLEAR, Event::Press) => {
            STATE.with_borrow_mut(|state| state.queue.clear(channel));
            refresh();
         },
         (tag, Event::Press) if tag >= REMOVE => {
            STATE.with_borrow_mut(|state| state.queue.remove(tag - REMOVE));
            refresh();
         },
         _ => {},
      }
   }
}
