//! Ghost Typing: keeps your typing indicator on in the channels you pick.
//!
//! Ported from TestCord's GhostTyping. The timing, limits and wording live in
//! `logic`; this file talks to Discord. Phoenix has no right or middle click on
//! message box buttons and no hook as a plugin stops, so the button's menu is
//! on the channel, category, server and person menus instead, and the channel
//! list also survives switching the plugin off.

mod logic;

use std::{
   cell::RefCell,
   collections::{
      BTreeMap,
      HashMap,
      HashSet,
   },
};

use exports::sunbird::plugin::ui_handler;
use logic::{
   Access,
   Answer,
   Ghosts,
   Overwrite,
   Start,
   Step,
};
use sunbird::plugin::{
   commands::{
      Choice as CommandChoice,
      ChoiceValue,
      Command,
      CommandOption,
      CommandShape,
      Invocation,
      OptionKind,
      OptionValue,
      Outcome,
      declare_command,
   },
   discord_write::{
      Write,
      WriteMethod,
      send,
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
   json::{
      Kind,
      Value,
   },
   log::{
      Level,
      write,
   },
   settings::{
      Kind as SettingKind,
      Spec,
      SwitchSpec,
      define,
   },
   storage,
   stores::{
      Cell,
      sql,
   },
   types::{
      Icon,
      Place,
   },
   ui::{
      Action,
      Align,
      Button,
      ButtonStyle,
      Choice,
      Component,
      Dialog,
      DialogSize,
      MenuAction,
      MenuTarget,
      Mounted,
      Node,
      Scroll,
      Space,
      Stack,
      Text,
      TextStyle,
      add_menu_action,
      current_place,
      mount,
      navigate,
      open_dialog,
      toast,
   },
};
use sunbird_sdk::{
   Event,
   Slot,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(key = "gapSeconds", title = "Seconds between beats", default = 8.0)]
   gap:      f64,
   #[setting(key = "maxChannels", title = "Most channels at once", default = 30.0)]
   most:     f64,
   #[setting(key = "stopAfterMinutes", title = "Stop by itself after (minutes)", default = 0.0)]
   stop:     f64,
   #[setting(key = "rearmAfterSend", title = "Come back after you send", default = true)]
   rearm:    bool,
   #[setting(key = "rememberChannels", title = "Remember channels", default = true)]
   remember: bool,
   #[setting(key = "showButton", title = "Show the button", default = true)]
   button:   bool,
   #[setting(key = "showContextMenu", title = "Show the menus", default = true)]
   menus:    bool,
   #[setting(key = "command", title = "Add /ghosttyping", default = true)]
   command:  bool,
   #[setting(key = "announce", title = "Say when it switches", default = true)]
   announce: bool,
}

const BUTTON: u32 = 1;
const BEAT: u32 = 2;
const LOAD: u32 = 3;
const SAVE: u32 = 4;
const SCOPE: u32 = 5;
const COMMAND: u32 = 6;
const SENT: u32 = 7;
const GONE: u32 = 8;
const SESSION: u32 = 9;

/// The menus. Each has a short form, and a long one shown while anything is on.
const CHANNEL: u32 = 20;
const CATEGORY: u32 = 22;
const GUILD: u32 = 24;
const PERSON: u32 = 26;

const WINDOW: u32 = 40;
const WINDOW_PAUSE: u32 = 41;
const WINDOW_STOP: u32 = 42;
/// Rows of the window: a jump and a stop for each channel, then a stop for each
/// server.
const JUMPS: u32 = 1000;
const STOPS: u32 = 2000;
const GROUPS: u32 = 3000;

const CATEGORY_KIND: i64 = 4;
const SAVE_KEY: &str = "channels";
const ACTIVE_KEY: &str = "activeChannels";
const NOT_HERE: &str = "Ghost Typing isn't available in this kind of channel.";

const DOTS: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="none" stroke="#000" stroke-width="2" stroke-linejoin="round" d="M5 4h14a3 3 0 0 1 3 3v8a3 3 0 0 1-3 3h-7.5L7 21.5V18H5a3 3 0 0 1-3-3V7a3 3 0 0 1 3-3z"/><circle cx="8" cy="11" r="1.5"/><circle cx="12" cy="11" r="1.5"/><circle cx="16" cy="11" r="1.5"/></svg>"##;
const TICKED: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="none" stroke="#000" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round" d="m5 12.5 4.5 4.5L19 7.5"/></svg>"##;

#[derive(Clone, Copy)]
struct Channel {
   guild:  Option<u64>,
   kind:   Option<i64>,
   parent: Option<u64>,
}

/// A channel's words, looked up when they are shown.
struct Shown {
   channel: u64,
   guild:   Option<u64>,
   kind:    Option<i64>,
   label:   String,
   server:  Option<String>,
}

impl Shown {
   fn full(&self) -> String {
      logic::describe(&self.label, self.kind, self.server.as_deref())
   }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
   Guild(u64),
   Category(u64),
}

struct Window {
   _dialog: Mounted,
   summary: Node,
   pause:   Node,
   stop:    Node,
   list:    Node,
   drawn:   Vec<Node>,
   rows:    Vec<(u64, Option<u64>)>,
   groups:  Vec<Vec<u64>>,
}

#[derive(Default)]
struct State {
   ghosts:   Ghosts,
   index:    HashMap<u64, Channel>,
   people:   HashMap<u64, u64>,
   writable: HashMap<u64, Vec<u64>>,
   loading:  HashSet<u64>,
   me:       Option<u64>,
   /// The saved list was read, so it may be written.
   loaded:   bool,
   save:     u64,
   redraw:   u64,
   button:   Option<(Node, Mounted)>,
   commands: Vec<Command>,
   menus:    Vec<Action>,
   session:  Vec<Subscription>,
   sent:     Option<Subscription>,
   window:   Option<Window>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn kind_of(channel: u64) -> Option<i64> {
   STATE.with_borrow(|state| state.index.get(&channel)?.kind)
}

fn guild_of(channel: u64) -> Option<u64> {
   STATE.with_borrow(|state| state.index.get(&channel)?.guild)
}

fn button_look(state: &State, channel: Option<u64>) -> Component {
   let here = channel.is_some_and(|channel| state.ghosts.has(channel));
   Component::Button(Button {
      label:    logic::tooltip(here, state.ghosts.len(), state.ghosts.paused),
      icon:     Some(Icon::Svg(DOTS.to_owned())),
      style:    ButtonStyle::Icon,
      active:   here && !state.ghosts.paused,
      disabled: false,
   })
}

/// Puts the button up, takes it down or brings it up to date.
fn show_button(channel: Option<u64>) {
   let wanted = Options::load().button;
   STATE.with_borrow_mut(|state| {
      let kind = channel.and_then(|channel| state.index.get(&channel)?.kind);
      if !wanted || channel.is_none() || !logic::typable(kind) {
         state.button = None;
         return;
      }
      let look = button_look(state, channel);
      if let Some((node, _)) = &state.button {
         let _ = node.update(&look);
         return;
      }
      let placed = Node::create(BUTTON, &look)
         .and_then(|node| mount(Slot::ComposerActions.name(), &node).map(|held| (node, held)));
      match placed {
         Ok(held) => state.button = Some(held),
         Err(err) => write(Level::Info, &format!("no message box button: {}", err.name())),
      }
   });
}

/// Hands new timers to the host and brings the button, window and saved list up
/// to date. Every change to the list ends here.
fn changed(list: bool) {
   let (save, redraw) = STATE.with_borrow_mut(|state| {
      for timer in state.ghosts.waiting.drain(..) {
         defer(BEAT, timer);
      }
      state.save += u64::from(list && state.loaded);
      state.redraw += 1;
      (
         (list && state.loaded).then_some(state.save),
         state.window.is_some().then_some(state.redraw),
      )
   });
   if let Some(run) = save {
      defer(SAVE, run);
   }
   if let Some(run) = redraw {
      defer(WINDOW, run);
   }
   show_button(current_place().channel);
}

/// Hands over timers only: a beat changes nothing on screen.
fn timers() {
   STATE.with_borrow_mut(|state| {
      for timer in state.ghosts.waiting.drain(..) {
         defer(BEAT, timer);
      }
   });
}

fn note(text: &str) {
   if Options::load().announce {
      toast(text);
   }
}

async fn start(channel: u64) -> Start {
   let kind = match kind_of(channel) {
      Some(kind) => Some(kind),
      None => look_up(channel).await.kind,
   };
   let most = logic::most(Options::load().most);
   let started =
      STATE.with_borrow_mut(|state| state.ghosts.start(channel, kind, most, now(), 0));
   if started == Start::Added {
      changed(true);
   }
   started
}

fn stop(channels: &[u64]) -> usize {
   let stopped = STATE.with_borrow_mut(|state| state.ghosts.stop(channels));
   if stopped > 0 {
      changed(true);
   }
   stopped
}

fn stop_all() -> usize {
   let channels = STATE.with_borrow(|state| state.ghosts.channels());
   stop(&channels)
}

fn pause(paused: bool) {
   let gap = logic::interval(Options::load().gap);
   if STATE.with_borrow_mut(|state| state.ghosts.pause(paused, now(), gap)) {
      changed(false);
   }
}

fn is_paused() -> bool {
   STATE.with_borrow(|state| state.ghosts.paused)
}

fn refresh() {
   let gap = logic::interval(Options::load().gap);
   STATE.with_borrow_mut(|state| state.ghosts.refresh(now(), gap));
   timers();
}

async fn toggle(channel: u64) {
   if stop(&[channel]) > 0 {
      note(&format!("Ghost Typing off · {}", look_up(channel).await.full()));
      return;
   }
   match start(channel).await {
      Start::Added => note(&format!("Ghost Typing on · {}", look_up(channel).await.full())),
      Start::Limit => toast(&logic::limit_note(logic::most(Options::load().most))),
      Start::Invalid => toast(NOT_HERE),
      Start::Exists => {},
   }
}

fn flip_pause() {
   let paused = !is_paused();
   pause(paused);
   note(if paused {
      "Ghost Typing paused (your list is kept)"
   } else {
      "Ghost Typing resumed"
   });
}

/// Asks Discord to show you typing in `channel` once.
async fn request(channel: u64) -> Answer {
   let ask = Write {
      method: WriteMethod::Post,
      path:   format!("/channels/{channel}/typing"),
      body:   None,
   };
   match send(ask).await {
      Ok(response) => match response.status {
         200..=299 => Answer::Sent,
         403 | 404 => Answer::Refused,
         429 => {
            let body = Value::parse(&response.body);
            let field = |name: &str| body.as_ref().and_then(|body| body.get(name));
            Answer::Limited {
               seconds:    field("retry_after").and_then(|v| v.number()).unwrap_or(5.0),
               everywhere: field("global").and_then(|v| v.boolean()).unwrap_or(false),
            }
         },
         _ => Answer::Failed,
      },
      Err(_) => Answer::Failed,
   }
}

/// Waits for `timer` and then runs it.
async fn beat(timer: u64) {
   loop {
      let Some(due) = STATE.with_borrow(|state| state.ghosts.due(timer)) else {
         return;
      };
      let left = due.saturating_sub(now());
      if left == 0 {
         break;
      }
      sleep(u32::try_from(left.min(60_000)).unwrap_or(60_000)).await;
   }
   let options = Options::load();
   let gap = logic::interval(options.gap);
   let limit = logic::auto_stop(options.stop);
   let ready = current_user().is_some();
   let step = STATE.with_borrow_mut(|state| state.ghosts.tick(timer, now(), gap, limit, ready));
   timers();
   match step {
      Step::Rest => {},
      Step::Expired(channel) => {
         changed(true);
         let place = look_up(channel).await.full();
         toast(&format!("Ghost Typing auto-stopped · {place}"));
      },
      Step::Send {
         channel,
         ghost,
         wait,
      } => {
         if wait > 0 {
            sleep(u32::try_from(wait).unwrap_or(u32::MAX)).await;
         }
         if !STATE.with_borrow_mut(|state| state.ghosts.go(ghost, now(), gap)) {
            timers();
            return;
         }
         let began = now();
         let answer = request(channel).await;
         let ended = now();
         let jitter = (ended ^ channel >> 22) % 300;
         let given_up = STATE.with_borrow_mut(|state| {
            state.ghosts.answer(ghost, answer, began, ended, gap, jitter)
         });
         timers();
         if given_up {
            changed(true);
            let place = look_up(channel).await.full();
            toast(&format!("Ghost Typing stopped · {place} (no access or channel not found)"));
         }
      },
   }
}

/// Shows you typing once, or brings the next beat forward where it is on.
async fn send_now(channel: u64) {
   let at = now();
   let (on, held) =
      STATE.with_borrow_mut(|state| (state.ghosts.ping(channel, at), state.ghosts.held(at)));
   timers();
   if on {
      return;
   }
   if !logic::typable(kind_of(channel)) {
      toast(NOT_HERE);
      return;
   }
   let answer = if held { Answer::Failed } else { request(channel).await };
   match answer {
      Answer::Sent => note("Typing sent once (~10 s)"),
      Answer::Refused => toast("Couldn't send typing: you have no access to this channel"),
      Answer::Limited { .. } => toast("Couldn't send typing: Discord asked to slow down"),
      Answer::Failed => toast("Couldn't send typing, try again in a moment"),
   }
}

fn cell_text(cell: &Cell) -> Option<String> {
   match cell {
      Cell::Text(text) => Some(text.clone()),
      Cell::Blob(bytes) => String::from_utf8(bytes.clone()).ok(),
      Cell::Integer(number) => Some(number.to_string()),
      _ => None,
   }
}

fn cell_id(cell: &Cell) -> Option<u64> {
   cell_text(cell)?.trim().parse().ok()
}

fn cell_int(cell: &Cell) -> Option<i64> {
   cell_text(cell)?.trim().parse().ok()
}

/// Each row's cells, or none with a warning when the cache refused the query.
async fn query(text: String, args: Vec<String>) -> Vec<Vec<Cell>> {
   match sql(text, args).await {
      Ok(rows) => rows.rows,
      Err(err) => {
         write(Level::Warn, &format!("cache query failed: {err}"));
         Vec::new()
      },
   }
}

fn json_id(json: &Value, key: &str) -> Option<u64> {
   let value = json.get(key)?;
   value
      .text()
      .and_then(|text| text.parse().ok())
      .or_else(|| value.unsigned())
}

fn json_list(text: Option<String>) -> Vec<Value> {
   text
      .as_deref()
      .and_then(Value::parse)
      .filter(|list| list.kind() == Kind::Array)
      .map(|list| list.items())
      .unwrap_or_default()
}

fn overwrites(text: Option<String>) -> Vec<Overwrite> {
   json_list(text)
      .iter()
      .filter_map(|item| {
         let kind = item.get("type")?;
         Some(Overwrite {
            id:     json_id(item, "id")?,
            member: kind.integer() == Some(1) || kind.text().as_deref() == Some("member"),
            allow:  json_id(item, "allow").unwrap_or(0),
            deny:   json_id(item, "deny").unwrap_or(0),
         })
      })
      .collect()
}

/// `$.<name>` of the cached JSON.
fn field(name: &str) -> String {
   format!("json_extract(CAST(v AS TEXT), '$.{name}')")
}

/// A server's `name`, in both shapes the cache keeps servers in.
fn guild_field(name: &str) -> String {
   format!("COALESCE({}, {})", field(name), field(&format!("properties.{name}")))
}

/// The server and the channel in a channel's cache key. Direct messages have
/// server 0.
fn split_key(key: &str) -> Option<(Option<u64>, u64)> {
   let (guild, channel) = key.split_once(':')?;
   let guild: u64 = guild.parse().ok()?;
   Some(((guild != 0).then_some(guild), channel.parse().ok()?))
}

/// Learns where every channel is and what kind it is, a page at a time.
async fn load_index() {
   let page = format!(
      "SELECT k, {}, {}, {} FROM channels WHERE k > ? ORDER BY k LIMIT 10000",
      field("type"),
      field("parent_id"),
      field("recipient_ids[0]"),
   );
   let mut last = String::new();
   let mut index = HashMap::new();
   let mut people = HashMap::new();
   loop {
      let rows = query(page.clone(), vec![last.clone()]).await;
      for row in &rows {
         let Some(key) = row.first().and_then(cell_text) else {
            continue;
         };
         if let Some((guild, channel)) = split_key(&key) {
            let kind = row.get(1).and_then(cell_int);
            index.insert(channel, Channel {
               guild,
               kind,
               parent: row.get(2).and_then(cell_id),
            });
            if kind == Some(1)
               && let Some(person) = row.get(3).and_then(cell_id)
            {
               people.insert(person, channel);
            }
         }
         last = key;
      }
      if rows.len() < 10_000 {
         break;
      }
   }
   if !index.is_empty() {
      STATE.with_borrow_mut(|state| {
         state.index = index;
         state.people = people;
         state.writable.clear();
      });
   }
}

/// A channel's kind, name and server from the cache.
async fn look_up(channel: u64) -> Shown {
   let known = STATE.with_borrow(|state| state.index.get(&channel).copied());
   let columns = format!(
      "SELECT k, {}, {}, {}, {} FROM channels WHERE k",
      field("type"),
      field("name"),
      field("recipient_ids[0]"),
      field("parent_id"),
   );
   let rows = match known {
      Some(at) => {
         let key = format!("{:020}:{channel:020}", at.guild.unwrap_or(0));
         query(format!("{columns} = ? LIMIT 1"), vec![key]).await
      },
      None => query(format!("{columns} LIKE ? LIMIT 1"), vec![format!("%:{channel:020}")]).await,
   };
   let row = rows.first();
   let cell = |at: usize| row.and_then(|row| row.get(at));
   let guild = cell(0)
      .and_then(cell_text)
      .and_then(|key| split_key(&key))
      .map_or(known.and_then(|at| at.guild), |(guild, _)| guild);
   let kind = cell(1).and_then(cell_int).or(known.and_then(|at| at.kind));
   if known.is_none() && row.is_some() {
      let parent = cell(4).and_then(cell_id);
      STATE.with_borrow_mut(|state| {
         state.index.insert(channel, Channel {
            guild,
            kind,
            parent,
         })
      });
   }
   let mut name = cell(2).and_then(cell_text).filter(|name| !name.is_empty());
   if kind == Some(1)
      && let Some(person) = cell(3).and_then(cell_id)
   {
      let text = format!(
         "SELECT COALESCE({}, {}) FROM users WHERE k = ? LIMIT 1",
         field("global_name"),
         field("username"),
      );
      let rows = query(text, vec![format!("{person:020}")]).await;
      name = rows.first().and_then(|row| row.first()).and_then(cell_text);
   }
   let server = match guild {
      Some(guild) => server_name(guild).await,
      None => None,
   };
   Shown {
      channel,
      guild,
      kind,
      label: logic::label(channel, kind, name.as_deref()),
      server,
   }
}

async fn server_name(guild: u64) -> Option<String> {
   let text = format!("SELECT {} FROM guilds WHERE k = ? LIMIT 1", guild_field("name"));
   let rows = query(text, vec![format!("{guild:020}")]).await;
   rows.first()?.first().and_then(cell_text)
}

/// What you may do across `guild`.
async fn access(guild: u64, me: u64) -> Access {
   let server = format!(
      "SELECT {}, {} FROM guilds WHERE k = ? LIMIT 1",
      guild_field("owner_id"),
      field("roles"),
   );
   let member = format!("SELECT {} FROM members WHERE k = ? LIMIT 1", field("roles"));
   let servers = query(server, vec![format!("{guild:020}")]).await;
   let members = query(member, vec![format!("{guild:020}:{me:020}")]).await;
   let owner = servers.first().and_then(|row| row.first()).and_then(cell_id) == Some(me);
   let all: HashMap<u64, u64> =
      json_list(servers.first().and_then(|row| row.get(1)).and_then(cell_text))
         .iter()
         .filter_map(|role| Some((json_id(role, "id")?, json_id(role, "permissions")?)))
         .collect();
   let mine = members.first().and_then(|row| row.first()).and_then(cell_text);
   let known = mine.is_some() && all.contains_key(&guild);
   let roles: Vec<u64> = json_list(mine)
      .iter()
      .filter_map(|id| id.text().and_then(|t| t.parse().ok()).or_else(|| id.unsigned()))
      .collect();
   let base = roles
      .iter()
      .chain([&guild])
      .filter_map(|role| all.get(role))
      .fold(0, |bits, role| bits | role);
   Access {
      base,
      owner,
      roles,
      known,
   }
}

/// Works out which text and announcement channels of `guild` you can write in.
async fn load_writable(guild: u64) {
   let Some(me) = current_user() else {
      return;
   };
   let access = access(guild, me).await;
   let text = format!(
      "SELECT k, {kind}, {}, {} FROM channels WHERE k >= ? AND k < ? AND {kind} IN (0, 5) ORDER \
       BY k LIMIT 10000",
      field("parent_id"),
      field("permission_overwrites"),
      kind = field("type"),
   );
   let rows = query(text, vec![format!("{guild:020}:"), format!("{guild:020};")]).await;
   let mut writable = Vec::new();
   STATE.with_borrow_mut(|state| {
      for row in &rows {
         let key = row.first().and_then(cell_text);
         let Some((_, channel)) = key.as_deref().and_then(split_key) else {
            continue;
         };
         state.index.insert(channel, Channel {
            guild:  Some(guild),
            kind:   row.get(1).and_then(cell_int),
            parent: row.get(2).and_then(cell_id),
         });
         if logic::can_type(&access, guild, me, &overwrites(row.get(3).and_then(cell_text))) {
            writable.push(channel);
         }
      }
      state.writable.insert(guild, writable);
   });
}

fn scope_guild(state: &State, scope: Scope) -> Option<u64> {
   match scope {
      Scope::Guild(guild) => Some(guild),
      Scope::Category(id) => state.index.get(&id)?.guild,
   }
}

fn inside(state: &State, scope: Scope, channel: u64) -> bool {
   state.index.get(&channel).is_some_and(|at| match scope {
      Scope::Guild(guild) => at.guild == Some(guild),
      Scope::Category(category) => at.parent == Some(category),
   })
}

/// The scope's channels you can write in, or none until they are worked out.
fn scope_channels(state: &State, scope: Scope) -> Option<Vec<u64>> {
   let all = state.writable.get(&scope_guild(state, scope)?)?;
   Some(all.iter().copied().filter(|channel| inside(state, scope, *channel)).collect())
}

fn scope_active(state: &State, scope: Scope) -> Vec<u64> {
   let on = state.ghosts.channels();
   on.into_iter().filter(|channel| inside(state, scope, *channel)).collect()
}

struct Added {
   added:   usize,
   limited: bool,
   total:   usize,
}

/// Switches on every channel of `scope` that you can write in, up to the limit.
async fn start_scope(scope: Scope) -> Added {
   if let Some(guild) = STATE.with_borrow(|state| scope_guild(state, scope)) {
      load_writable(guild).await;
   }
   let options = Options::load();
   let most = logic::most(options.most);
   let done = STATE.with_borrow_mut(|state| {
      let channels = scope_channels(state, scope).unwrap_or_default();
      let gap = logic::spacing(250, logic::interval(options.gap), channels.len());
      let mut done = Added {
         added:   0,
         limited: false,
         total:   channels.len(),
      };
      for channel in channels {
         let kind = state.index.get(&channel).and_then(|at| at.kind);
         match state.ghosts.start(channel, kind, most, now(), done.added as u64 * gap) {
            Start::Added => done.added += 1,
            Start::Limit => {
               done.limited = true;
               break;
            },
            Start::Exists | Start::Invalid => {},
         }
      }
      done
   });
   if done.added > 0 {
      changed(true);
   }
   done
}

fn stop_scope(scope: Scope) -> usize {
   let channels = STATE.with_borrow(|state| scope_active(state, scope));
   stop(&channels)
}

async fn scope_name(scope: Scope) -> String {
   match scope {
      Scope::Guild(guild) => server_name(guild).await.unwrap_or_else(|| "this server".to_owned()),
      Scope::Category(id) => {
         let name = look_up(id).await.label;
         format!("category {}", name.trim_start_matches('#'))
      },
   }
}

/// Reads the saved list and beats its channels again, gently.
async fn load() {
   load_index().await;
   show_button(current_place().channel);
   let options = Options::load();
   let ids = if options.remember {
      storage::get(SAVE_KEY)
         .and_then(|json| Value::parse(&json))
         .and_then(|json| json.get("channels"))
         .filter(|list| list.kind() == Kind::Array)
         .map(|list| logic::clean(list.items().iter().filter_map(|id| id.text())))
         .unwrap_or_default()
   } else {
      Vec::new()
   };
   let most = logic::most(options.most);
   let gap = logic::spacing(300, logic::interval(options.gap), ids.len());
   STATE.with_borrow_mut(|state| {
      for (at, channel) in ids.iter().enumerate() {
         let kind = state.index.get(channel).and_then(|at| at.kind);
         state.ghosts.start(*channel, kind, most, now(), 1500 + at as u64 * gap);
      }
      state.loaded = true;
   });
   changed(!options.remember);
}

async fn save(run: u64) {
   sleep(400).await;
   let channels = STATE.with_borrow(|state| {
      (state.save == run && state.loaded).then(|| state.ghosts.channels())
   });
   let Some(mut channels) = channels else {
      return;
   };
   if !Options::load().remember {
      channels.clear();
   }
   channels.truncate(logic::MAX_SAVED);
   if storage::set(SAVE_KEY, &logic::saved(&channels, now())).is_err() {
      write(Level::Warn, "could not save the channel list");
   }
}

fn switch(key: &str, title: &str, description: &str) -> Spec {
   spec(key, title, description, SettingKind::Switch(SwitchSpec {
      default: true,
      holds:   None,
   }))
}

fn spec(key: &str, title: &str, description: &str, kind: SettingKind) -> Spec {
   Spec {
      key: key.to_owned(),
      title: title.to_owned(),
      description: Some(description.to_owned()),
      kind,
   }
}

/// The settings page. The derived one has no buttons, so it is put up by hand.
fn define_page() {
   define(&[
      spec(
         ACTIVE_KEY,
         "Active channels",
         "See every channel that is on, jump to it or stop it",
         SettingKind::Button(None),
      ),
      spec(
         "gapSeconds",
         "Seconds between beats",
         "How often typing is sent, from 3 to 9. Discord drops the indicator after about 10 \
          seconds, so 8 is steady without sending more than it needs",
         SettingKind::Number(8.0),
      ),
      spec(
         "maxChannels",
         "Most channels at once",
         "How many channels can be on together, from 1 to 100. More channels mean more requests",
         SettingKind::Number(30.0),
      ),
      spec(
         "stopAfterMinutes",
         "Stop by itself after (minutes)",
         "Switch a channel off after this long, up to 1440. 0 keeps it going until you stop it",
         SettingKind::Number(0.0),
      ),
      switch(
         "rearmAfterSend",
         "Come back after you send",
         "Sending a message clears your indicator. This brings it straight back",
      ),
      switch(
         "rememberChannels",
         "Remember channels",
         "Keep your list and carry on after Discord restarts",
      ),
      switch("showButton", "Show the button", "Put a Ghost Typing button next to the message box"),
      switch(
         "showContextMenu",
         "Show the menus",
         "Add Ghost Typing when you right-click a channel, category, server or person",
      ),
      switch("command", "Add /ghosttyping", "Control it by command. /ghosthuing does the same"),
      switch(
         "announce",
         "Say when it switches",
         "Show a short note when it turns on, off or pauses. Problems always show",
      ),
   ]);
}

fn place_commands(wanted: bool) {
   STATE.with_borrow_mut(|state| state.commands.clear());
   if !wanted {
      return;
   }
   let choices = [
      ("Toggle current channel", "toggle"),
      ("Enable current channel", "enable"),
      ("Disable current channel", "disable"),
      ("Enable whole server", "enable-guild"),
      ("Disable whole server", "disable-guild"),
      ("Disable everywhere", "disable-all"),
      ("Pause everything", "pause"),
      ("Resume everything", "resume"),
      ("List active channels", "list"),
      ("Status", "status"),
   ]
   .map(|(name, value)| CommandChoice {
      name:  name.to_owned(),
      value: ChoiceValue::Text(value.to_owned()),
   });
   let shape = CommandShape::Options(vec![CommandOption {
      name: "action".to_owned(),
      description: "What to do.".to_owned(),
      kind: OptionKind::Text,
      required: false,
      choices: choices.to_vec(),
      ..Default::default()
   }]);
   for (name, description) in [
      (
         "ghosttyping",
         "Keep your typing indicator on non-stop (toggles the current channel by default).",
      ),
      ("ghosthuing", "Alias for /ghosttyping."),
   ] {
      match declare_command(COMMAND, name, description, None, &shape) {
         Ok(command) => STATE.with_borrow_mut(|state| state.commands.push(command)),
         Err(err) => write(Level::Warn, &format!("could not add /{name} ({err:?})")),
      }
   }
}

fn row(label: impl Into<String>, danger: bool) -> Choice {
   Choice {
      label: label.into(),
      icon: None,
      danger,
   }
}

fn ticked(label: impl Into<String>, on: bool) -> Choice {
   Choice {
      icon: on.then(|| Icon::Svg(TICKED.to_owned())),
      ..row(label, false)
   }
}

/// The rows under a menu's Ghost Typing entry. Their number depends only on
/// `tag`, as Discord takes no other.
fn children(state: &State, tag: u32, id: u64) -> Vec<Choice> {
   let long = tag % 2 == 1;
   let total = state.ghosts.len();
   let scope = match tag & !1 {
      CATEGORY => Scope::Category(id),
      GUILD => Scope::Guild(id),
      menu => {
         let channel = if menu == PERSON { state.people.get(&id).copied() } else { Some(id) };
         let on = channel.is_some_and(|channel| state.ghosts.has(channel));
         let mut rows =
            vec![ticked("Ghost typing in this channel", on), row("Send typing now", false)];
         if long {
            rows.push(row(if state.ghosts.paused { "Resume all" } else { "Pause all" }, false));
            rows.push(row(format!("Stop all ({total})"), true));
         }
         return rows;
      },
   };
   let active = scope_active(state, scope).len();
   let channels = scope_channels(state, scope);
   let count = channels.as_ref().map_or(String::new(), |all| format!(" ({})", all.len()));
   let stopping = if active > 0 { format!(" ({active})") } else { String::new() };
   let mut rows = vec![
      ticked(
         format!("Enabled in all channels{count}"),
         channels.is_some_and(|all| all_on(state, &all)),
      ),
      row(format!("Disable in all channels{stopping}"), true),
   ];
   if long {
      rows.push(row(format!("Stop everywhere ({total})"), true));
   }
   rows
}

fn all_on(state: &State, channels: &[u64]) -> bool {
   !channels.is_empty() && channels.iter().all(|channel| state.ghosts.has(*channel))
}

fn place_menus(wanted: bool) {
   STATE.with_borrow_mut(|state| {
      state.menus.clear();
      if !wanted {
         return;
      }
      for (menu, target, label) in [
         (CHANNEL, MenuTarget::Channel, "Ghost Typing"),
         (CATEGORY, MenuTarget::Channel, "Ghost Typing (category)"),
         (GUILD, MenuTarget::Guild, "Ghost Typing (server)"),
         (PERSON, MenuTarget::User, "Ghost Typing"),
      ] {
         for tag in [menu, menu + 1] {
            let action = MenuAction {
               row:         row(label, false),
               priority:    0,
               conditional: true,
               children:    children(state, tag, 0),
            };
            match add_menu_action(tag, target, &action) {
               Ok(placed) => state.menus.push(placed),
               Err(err) => write(Level::Warn, &format!("no menu row: {}", err.name())),
            }
         }
      }
   });
}

fn any() -> Filter {
   Filter {
      channel: None,
      guild:   None,
      author:  None,
   }
}

fn listen(tag: u32, event: &str, filter: Filter) -> Option<Subscription> {
   subscribe(tag, event, filter)
      .map_err(|err| write(Level::Info, &format!("not following {event}: {err:?}")))
      .ok()
}

/// Follows your own messages, for whoever is signed in now.
fn listen_to_me() {
   let me = current_user();
   let sent = me.and_then(|me| {
      listen(SENT, Event::MessageCreate.name(), Filter {
         author: Some(me),
         ..any()
      })
   });
   STATE.with_borrow_mut(|state| {
      state.me = me;
      state.sent = sent;
   });
}

fn text(value: impl Into<String>, style: TextStyle) -> Component {
   Component::Text(Text {
      value: value.into(),
      style,
      color: None,
   })
}

fn press(label: impl Into<String>, style: ButtonStyle, disabled: bool) -> Component {
   Component::Button(Button {
      label: label.into(),
      icon: None,
      style,
      active: false,
      disabled,
   })
}

fn stack(gap: Space, align: Align) -> Stack {
   Stack {
      gap,
      align,
      wrap: false,
   }
}

/// The parts of the window's buttons and heading that change.
fn window_top(state: &State) -> [Component; 3] {
   let total = state.ghosts.len();
   let paused = state.ghosts.paused;
   [
      text(
         format!("{total} active{}", if paused { " · paused" } else { "" }),
         TextStyle::Muted,
      ),
      press(if paused { "Resume" } else { "Pause" }, ButtonStyle::Secondary, total == 0),
      press("Stop all", ButtonStyle::Danger, total == 0),
   ]
}

async fn open_window() {
   let top = STATE.with_borrow(window_top);
   let opened = (|| {
      let root = Node::create(WINDOW, &Component::Column(stack(Space::Md, Align::Stretch)))?;
      let footer = Node::create(WINDOW, &Component::Row(stack(Space::Sm, Align::Center)))?;
      let list = Node::create(WINDOW, &Component::Scroll(Scroll {
         max_height: Some(420),
         columns:    1,
      }))?;
      let summary = Node::create(WINDOW, &top[0])?;
      let pause = Node::create(WINDOW_PAUSE, &top[1])?;
      let stop = Node::create(WINDOW_STOP, &top[2])?;
      root.insert(&summary, None);
      root.insert(&list, None);
      footer.insert(&pause, None);
      footer.insert(&stop, None);
      let dialog = open_dialog(
         &Dialog {
            title:    "Ghost Typing".to_owned(),
            subtitle: None,
            size:     DialogSize::Medium,
         },
         &root,
         Some(&footer),
      )?;
      Ok::<_, sunbird::plugin::ui::UiError>(Window {
         _dialog: dialog,
         summary,
         pause,
         stop,
         list,
         drawn: Vec::new(),
         rows: Vec::new(),
         groups: Vec::new(),
      })
   })();
   match opened {
      Ok(window) => {
         let run = STATE.with_borrow_mut(|state| {
            state.window = Some(window);
            state.redraw += 1;
            state.redraw
         });
         draw_window(run).await;
      },
      Err(err) => toast(&format!("Ghost Typing couldn't open its window: {}", err.name())),
   }
}

/// Draws the window's list, unless a newer change came while names were read.
async fn draw_window(run: u64) {
   let channels = STATE.with_borrow(|state| state.ghosts.channels());
   let mut groups: BTreeMap<(String, u64), Vec<Shown>> = BTreeMap::new();
   for channel in channels {
      let shown = look_up(channel).await;
      let title = match (shown.kind, shown.guild) {
         (None, _) => "Unknown channels".to_owned(),
         (_, None) => "Direct Messages".to_owned(),
         _ => shown.server.clone().unwrap_or_else(|| "Unknown server".to_owned()),
      };
      let guild = shown.guild.filter(|_| shown.kind.is_some()).unwrap_or(0);
      groups.entry((title, guild)).or_default().push(shown);
   }
   STATE.with_borrow_mut(|state| {
      if state.redraw != run {
         return;
      }
      let top = window_top(state);
      let Some(window) = &mut state.window else {
         return;
      };
      for (node, look) in [&window.summary, &window.pause, &window.stop].into_iter().zip(&top) {
         let _ = node.update(look);
      }
      for node in window.drawn.drain(..) {
         window.list.remove(&node);
      }
      window.rows.clear();
      window.groups.clear();
      if groups.is_empty() {
         let empty = text("Ghost Typing is currently off everywhere.", TextStyle::Muted);
         if let Ok(node) = Node::create(WINDOW, &empty) {
            window.list.insert(&node, None);
            window.drawn.push(node);
         }
      }
      for ((title, _), rows) in &groups {
         if let Err(err) = draw_group(window, title, rows) {
            write(Level::Warn, &format!("window row: {}", err.name()));
         }
      }
   });
}

fn draw_group(
   window: &mut Window,
   title: &str,
   rows: &[Shown],
) -> Result<(), sunbird::plugin::ui::UiError> {
   let head = Node::create(WINDOW, &Component::Row(stack(Space::Sm, Align::Center)))?;
   let name = text(format!("{title} · {}", rows.len()), TextStyle::Label);
   head.insert(&Node::create(WINDOW, &name)?, None);
   if rows.len() > 1 {
      let tag = GROUPS + window.groups.len() as u32;
      let stop = press("Stop in all", ButtonStyle::Ghost, false);
      head.insert(&Node::create(tag, &stop)?, None);
   }
   window.list.insert(&head, None);
   window.drawn.push(head);
   window.groups.push(rows.iter().map(|shown| shown.channel).collect());
   for shown in rows {
      let at = window.rows.len() as u32;
      let line = Node::create(WINDOW, &Component::Row(stack(Space::Sm, Align::Center)))?;
      let jump = press("Jump", ButtonStyle::Secondary, shown.kind.is_none());
      let stop = press("Stop", ButtonStyle::Danger, false);
      line.insert(&Node::create(WINDOW, &text(&shown.label, TextStyle::Body))?, None);
      line.insert(&Node::create(JUMPS + at, &jump)?, None);
      line.insert(&Node::create(STOPS + at, &stop)?, None);
      window.list.insert(&line, None);
      window.drawn.push(line);
      window.rows.push((shown.channel, shown.guild));
   }
   Ok(())
}

fn window_press(tag: u32) {
   match tag {
      WINDOW_PAUSE => flip_pause(),
      WINDOW_STOP => note(&logic::all_off(stop_all())),
      _ => {
         let row = |base: u32| {
            let at = (tag - base) as usize;
            STATE.with_borrow(|state| state.window.as_ref()?.rows.get(at).copied())
         };
         if tag >= GROUPS {
            let at = (tag - GROUPS) as usize;
            let group = STATE.with_borrow(|state| state.window.as_ref()?.groups.get(at).cloned());
            stop(&group.unwrap_or_default());
         } else if tag >= STOPS {
            if let Some((channel, _)) = row(STOPS) {
               stop(&[channel]);
            }
         } else if tag >= JUMPS
            && let Some((channel, guild)) = row(JUMPS)
         {
            STATE.with_borrow_mut(|state| state.window = None);
            if let Err(err) = navigate(guild, channel, None) {
               toast(&format!("Couldn't open that channel: {}", err.name()));
            }
         }
      },
   }
}

/// Runs `/ghosttyping` and returns its reply.
async fn run_command(action: &str, place: Place) -> String {
   let most = logic::most(Options::load().most);
   let channel = place.channel.or(current_place().channel);
   let guild = place.guild.or(channel.and_then(guild_of));
   match action {
      "enable-guild" | "disable-guild" => {
         let Some(guild) = guild else {
            return "👻 This only works in a server channel.".to_owned();
         };
         if action == "disable-guild" {
            let count = stop_scope(Scope::Guild(guild));
            return format!("👻 Disabled in {} of this server.", logic::channels(count));
         }
         let done = start_scope(Scope::Guild(guild)).await;
         let limit = if done.limited {
            format!(" (limit of {most} reached)")
         } else {
            String::new()
         };
         format!("👻 Enabled in {}/{} channels{limit}.", done.added, done.total)
      },
      "disable-all" => format!("👻 Stopped everywhere ({}).", logic::channels(stop_all())),
      "pause" => {
         pause(true);
         "👻 Paused. Your list is kept, use Resume to continue.".to_owned()
      },
      "resume" => {
         pause(false);
         "👻 Resumed.".to_owned()
      },
      "list" => {
         let on = STATE.with_borrow(|state| state.ghosts.channels());
         if on.is_empty() {
            return "👻 No channels are ghost-typing.".to_owned();
         }
         let paused = if is_paused() { " (paused)" } else { "" };
         let mut reply = format!("👻 Active in {}{paused}:", logic::channels(on.len()));
         for channel in on {
            reply.push_str("\n• ");
            reply.push_str(&look_up(channel).await.full());
         }
         reply
      },
      "status" => {
         let options = Options::load();
         let total = STATE.with_borrow(|state| state.ghosts.len());
         let gap = logic::interval(options.gap) as f64 / 1000.0;
         format!(
            "👻 **GhostTyping**\n• Active: {total}/{most}{}\n• Beat: every {gap}s · method: \
             direct request\n• Saved to disk: {}",
            if is_paused() { " (paused)" } else { "" },
            if options.remember { "yes" } else { "no" },
         )
      },
      _ => {
         let Some(channel) = channel else {
            return "👻 Open a channel first.".to_owned();
         };
         let on = STATE.with_borrow(|state| state.ghosts.has(channel));
         if action == "disable" || (action == "toggle" && on) {
            stop(&[channel]);
            return "👻 Ghost Typing is off for this channel. (Others may still see \"typing…\" \
                    for up to ~10 s.)"
               .to_owned();
         }
         match start(channel).await {
            Start::Limit => {
               format!("👻 Limit reached ({most}), raise it in the plugin settings.")
            },
            Start::Invalid => format!("👻 {NOT_HERE}"),
            Start::Added if action == "toggle" => "👻 Ghost Typing is on for this channel. It \
                                                   keeps going until you turn it off."
               .to_owned(),
            Start::Added | Start::Exists => "👻 Ghost Typing is on for this channel.".to_owned(),
         }
      },
   }
}

struct GhostTyping;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [gateway, discord_write],
   description: "Keeps your typing indicator on non-stop in the channels you pick",
   version: "0.2.0",
   author: "HaloCord (from TestCord's GhostTyping by sirphantom89)",
   enabled: false,
)]
impl Plugin for GhostTyping {
   async fn init() -> Result<(), String> {
      define_page();
      let options = Options::load();
      place_commands(options.command);
      place_menus(options.menus);
      let session = [
         (GONE, Event::ChannelDelete.name()),
         (GONE, "THREAD_DELETE"),
         (SESSION, Event::Ready.name()),
         (SESSION, "RESUMED"),
      ]
      .into_iter()
      .filter_map(|(tag, event)| listen(tag, event, any()))
      .collect();
      STATE.with_borrow_mut(|state| state.session = session);
      listen_to_me();
      show_button(current_place().channel);
      defer(LOAD, 0);
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      match key {
         OptionsKey::Button => show_button(current_place().channel),
         OptionsKey::Command => place_commands(options.command),
         OptionsKey::Menus => place_menus(options.menus),
         OptionsKey::Remember => changed(true),
         OptionsKey::Gap => refresh(),
         OptionsKey::Most | OptionsKey::Stop | OptionsKey::Rearm | OptionsKey::Announce => {},
      }
   }

   async fn setting_pressed(key: String) {
      if key == ACTIVE_KEY {
         open_window().await;
      }
   }

   async fn invoked(_tag: u32, invocation: Invocation, place: Place) -> Outcome {
      let action = invocation.arguments.into_iter().find_map(|argument| match argument.value {
         OptionValue::Text(action) if argument.name == "action" => Some(action),
         _ => None,
      });
      Outcome::Reply(run_command(action.as_deref().unwrap_or("toggle"), place).await)
   }

   async fn ui_event(tag: u32, event: ui_handler::Event, place: Place) {
      match event {
         ui_handler::Event::Press if tag == BUTTON => {
            if let Some(channel) = place.channel.or(current_place().channel) {
               toggle(channel).await;
            }
         },
         ui_handler::Event::Press => window_press(tag),
         ui_handler::Event::Dismissed if tag == WINDOW => {
            STATE.with_borrow_mut(|state| state.window = None);
         },
         _ => {},
      }
   }

   async fn deferred(tag: u32, id: u64) {
      match tag {
         BEAT => beat(id).await,
         LOAD => load().await,
         SAVE => save(id).await,
         WINDOW => draw_window(id).await,
         SCOPE => {
            load_writable(id).await;
            STATE.with_borrow_mut(|state| state.loading.remove(&id));
         },
         _ => {},
      }
   }

   async fn gateway_event(tag: u32, payload: &Payload) {
      match tag {
         SENT => {
            if Options::load().rearm
               && let Some(channel) = payload.channel()
            {
               STATE.with_borrow_mut(|state| state.ghosts.rearm(channel, now()));
               timers();
            }
         },
         GONE => {
            if let Some(channel) = payload.id().or(payload.channel()) {
               STATE.with_borrow_mut(|state| state.index.remove(&channel));
               stop(&[channel]);
            }
         },
         SESSION => {
            if STATE.with_borrow(|state| state.me != current_user()) {
               listen_to_me();
            }
            refresh();
         },
         _ => {},
      }
   }

   async fn account_switched(user: u64) {
      // Only a real change: the first sign-in must not clear the saved list.
      if STATE.with_borrow(|state| state.me.is_some_and(|me| me != user)) {
         stop_all();
         load_index().await;
      }
      listen_to_me();
   }

   async fn place_changed(place: Place) {
      show_button(place.channel);
   }

   fn menu_action_visible(tag: u32, _target: MenuTarget, id: u64) -> bool {
      STATE.with_borrow_mut(|state| {
         if (tag % 2 == 1) != (state.ghosts.len() > 0) {
            return false;
         }
         let at = state.index.get(&id).copied();
         let kind = at.and_then(|at| at.kind);
         let guild = match tag & !1 {
            CHANNEL => return logic::typable(kind),
            PERSON => return current_place().guild.is_none() && state.people.contains_key(&id),
            CATEGORY if kind == Some(CATEGORY_KIND) => at.and_then(|at| at.guild),
            GUILD => Some(id),
            _ => return false,
         };
         if let Some(guild) = guild
            && state.loading.insert(guild)
         {
            defer(SCOPE, guild);
         }
         true
      })
   }

   fn menu_children(tag: u32, _target: MenuTarget, id: u64) -> Vec<Choice> {
      STATE.with_borrow(|state| children(state, tag, id))
   }

   async fn menu_action(tag: u32, child: Option<u32>, _target: MenuTarget, id: u64) {
      let Some(child) = child else {
         return;
      };
      let scope = match tag & !1 {
         CATEGORY => Scope::Category(id),
         GUILD => Scope::Guild(id),
         menu => {
            let person = STATE.with_borrow(|state| state.people.get(&id).copied());
            let Some(channel) = (if menu == PERSON { person } else { Some(id) }) else {
               return;
            };
            match child {
               0 => toggle(channel).await,
               1 => send_now(channel).await,
               2 => flip_pause(),
               _ => note(&logic::all_off(stop_all())),
            }
            return;
         },
      };
      let everything = STATE.with_borrow(|state| {
         scope_channels(state, scope).is_some_and(|channels| all_on(state, &channels))
      });
      match child {
         0 if !everything => {
            let done = start_scope(scope).await;
            let most = logic::most(Options::load().most);
            let place = scope_name(scope).await;
            let words = logic::scope_on(done.added, done.limited, done.total, most, &place);
            if done.limited || done.total == 0 { toast(&words) } else { note(&words) }
         },
         0 | 1 => {
            let stopped = stop_scope(scope);
            note(&logic::scope_off(stopped, &scope_name(scope).await));
         },
         _ => note(&logic::all_off(stop_all())),
      }
   }
}
