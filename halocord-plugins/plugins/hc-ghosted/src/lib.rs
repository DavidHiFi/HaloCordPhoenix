mod logic;

use std::{
   cell::RefCell,
   collections::BTreeMap,
};

use exports::sunbird::plugin::ui_handler::Event as UiEvent;
use logic::{
   Dm,
   Ghosts,
   Last,
   Rules,
};
use sunbird::plugin::{
   discord::get,
   gateway::{
      Filter,
      GatewayError,
      Payload,
      Subscription,
      subscribe,
   },
   host::{
      current_user,
      local_offset,
      now,
   },
   json::Value,
   storage,
   types::Place,
   ui::{
      Action,
      Align,
      Button,
      ButtonStyle,
      Choice,
      Component,
      Decorator,
      Dialog,
      DialogSize,
      Glyph,
      GlyphArt,
      Icon,
      Image,
      MenuAction,
      MenuTarget,
      Mounted,
      Node,
      Piece,
      Rendered,
      Scroll,
      Space,
      Stack,
      Text,
      TextStyle,
      UiError,
      add_menu_action,
      decorate,
      mount,
      open_dialog,
      open_url,
      toast,
   },
};
use sunbird_sdk::{
   Decoration,
   Event,
   Slot,
};

const READY: u32 = 1;
const CHANNEL_NEW: u32 = 2;
const CHANNEL_GONE: u32 = 3;
const MESSAGE: u32 = 4;
const MESSAGE_GONE: u32 = 5;
const NAMES: u32 = 6;
const BUTTON: u32 = 7;
const DIALOG: u32 = 8;
const CLEAR_ALL: u32 = 9;
const CLOSE: u32 = 10;
const ROW: u32 = 11;
/// `CLEAR + n` clears the n-th entry of the open list, `OPEN + n` opens it.
const CLEAR: u32 = 1000;
const OPEN: u32 = 3000;
/// Most entries the list draws.
const MOST_SHOWN: usize = 200;
const KEY: &str = "cleared";

/// The original's ghost, 24 by 24.
const GHOST_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="currentColor" d="M12 4a7 7 0 0 0-7 7v8.62a.4.4 0 0 0 .594.35l.943-.523a4 4 0 0 1 3.927.023l.544.311a2 2 0 0 0 1.984 0l.544-.31a4 4 0 0 1 3.927-.024l.943.523a.4.4 0 0 0 .594-.35V11a7 7 0 0 0-7-7m-9 7a9 9 0 0 1 18 0v8.62c0 1.83-1.966 2.987-3.565 2.099l-.943-.524a2 2 0 0 0-1.964.012l-.543.31a4 4 0 0 1-3.970 0l-.543-.31a2 2 0 0 0-1.964-.012l-.942.524C4.966 22.607 3 21.45 3 19.62zm7.5-.5a1.5 1.5 0 1 1-3 0a1.5 1.5 0 0 1 3 0M15 12a1.5 1.5 0 1 0 0-3a1.5 1.5 0 0 0 0 3"/></svg>"#;

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Inactive {
   #[choice(value = "0", label = "No limit")]
   NoLimit,
   #[choice(value = "3600000", label = "1 hour")]
   Hour,
   #[choice(value = "86400000", label = "1 day")]
   Day,
   #[choice(value = "604800000", label = "1 week")]
   Week,
   #[choice(value = "2592000000", label = "1 month")]
   Month,
}

impl Inactive {
   fn ms(self) -> u64 {
      match self {
         Self::NoLimit => 0,
         Self::Hour => 3_600_000,
         Self::Day => 86_400_000,
         Self::Week => 604_800_000,
         Self::Month => 2_592_000_000,
      }
   }
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "showIndicator",
      title = "Ghost counter",
      description = "Show the ghost counter at the top of the server list",
      default = true
   )]
   indicator: bool,
   #[setting(key = "showDmIcons", title = "Ghosts beside DMs", description = "Show ghost icons next to individual DMs", default = true)]
   icons:     bool,
   #[setting(key = "ignoreGroupDms", title = "Ignore group DMs", description = "Exclude all group dms from ghosting", default = false)]
   groups:    bool,
   #[setting(
      key = "exemptedChannels",
      title = "Exempted channels",
      description = "Comma-separated list of channel IDs to exempt from ghosting (right-click a DM channel to copy its ID)",
      default = ""
   )]
   exempt:    String,
   #[setting(key = "ignoreBots", title = "Ignore bots", description = "Ignore DMs from bots", default = true)]
   bots:      bool,
   #[setting(
      key = "maxInactiveTimeMs",
      title = "Inactive after",
      description = "Only ghost DMs active within this timeframe",
      default = Inactive::NoLimit
   )]
   inactive:  Inactive,
   #[setting(
      key = "startupCheck",
      title = "DMs checked at start",
      description = "How many of your newest DMs to look at when Discord starts, one at a time (0 to 100). Later messages are seen as they arrive",
      default = 20.0
   )]
   check:     f64,
   #[setting(
      key = "rememberClears",
      title = "Remember unghosted DMs",
      description = "Keeps a DM unghosted after Discord restarts, until a new message arrives in it",
      default = true
   )]
   remember:  bool,
   #[setting(key = "menuRow", title = "Unghost row", description = "Adds unghost to the right-click menu of a person you have ghosted", default = true)]
   row:       bool,
   #[setting(key = "menuLabel", title = "Row label", description = "The words on that row", default = "unghost")]
   label:     String,
}

impl Options {
   fn rules(&self) -> Rules {
      Rules {
         exempt:        logic::parse_exempt(&self.exempt),
         ignore_groups: self.groups,
         ignore_bots:   self.bots,
         max_ms:        self.inactive.ms(),
      }
   }

   fn most_checked(&self) -> usize {
      if self.check.is_finite() { self.check.clamp(0.0, 100.0) as usize } else { 0 }
   }
}

/// The open list.
struct Shown {
   _dialog:   Mounted,
   root:      Node,
   list:      Option<Node>,
   clear_all: Node,
   channels:  Vec<u64>,
}

#[derive(Default)]
struct State {
   ghosts:    Ghosts,
   hooks:     Vec<Subscription>,
   names:     Option<Decorator>,
   row:       Option<Action>,
   button:    Option<(Node, Mounted)>,
   shown:     Option<Shown>,
   /// What was last drawn, so nothing redraws when nothing changed.
   drawn:     Vec<(u64, bool)>,
   /// Bumped by each READY so an older start-up check stops.
   generation: u32,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn id(value: Option<Value>) -> Option<u64> {
   value?.text()?.parse().ok()
}

fn button(label: String, icon: Option<Icon>, style: ButtonStyle, disabled: bool) -> Component {
   Component::Button(Button { label, icon, style, active: false, disabled })
}

fn line(value: String, style: TextStyle) -> Component {
   Component::Text(Text { value, style, color: None })
}

fn avatar_url(user: u64, hash: Option<String>) -> String {
   match hash {
      Some(hash) => format!("https://cdn.discordapp.com/avatars/{user}/{hash}.png?size=64"),
      None => format!("https://cdn.discordapp.com/embed/avatars/{}.png", (user >> 22) % 6),
   }
}

/// A person's name and picture out of a user object.
fn person(user: &Value) -> Option<(u64, String, String)> {
   let id = id(user.get("id"))?;
   let name = user.get("username").and_then(|n| n.text()).unwrap_or_else(|| "Unknown User".to_owned());
   Some((id, name, avatar_url(id, user.get("avatar").and_then(|a| a.text()))))
}

/// A DM out of a channel object, with `people` filling in recipients READY gives only by id.
fn dm_of(channel: &Value, people: &BTreeMap<u64, (String, String)>) -> Option<(u64, Dm)> {
   let kind = channel.get("type").and_then(|t| t.integer())?;
   if kind != 1 && kind != 3 {
      return None;
   }
   let channel_id = id(channel.get("id"))?;
   let mut recipients: Vec<(u64, String, String)> = channel.get("recipients").map(|r| r.items()).unwrap_or_default().iter().filter_map(person).collect();
   if recipients.is_empty() {
      recipients = channel
         .get("recipient_ids")
         .map(|r| r.items())
         .unwrap_or_default()
         .iter()
         .filter_map(|r| r.text()?.parse().ok())
         .map(|user: u64| {
            let (name, avatar) = people.get(&user).cloned().unwrap_or_else(|| ("Unknown User".to_owned(), avatar_url(user, None)));
            (user, name, avatar)
         })
         .collect();
   }
   let group = kind == 3;
   let newest = id(channel.get("last_message_id")).unwrap_or(0);
   let dm = if group {
      let name = channel.get("name").and_then(|n| n.text()).filter(|n| !n.is_empty()).unwrap_or_else(|| "Unnamed Group".to_owned());
      let avatar = channel.get("icon").and_then(|i| i.text()).map(|icon| format!("https://cdn.discordapp.com/channel-icons/{channel_id}/{icon}.png?size=64"));
      Dm { user: None, group, name, avatar, newest, last: None }
   } else {
      let (user, name, avatar) = recipients.into_iter().next()?;
      Dm { user: Some(user), group, name, avatar: Some(avatar), newest, last: None }
   };
   Some((channel_id, dm))
}

/// A message out of a message object: its channel and what matters about it.
fn message_of(message: &Value) -> Option<(u64, Last)> {
   let channel = id(message.get("channel_id"))?;
   let message_id = id(message.get("id"))?;
   let author = message.get("author")?;
   let me = current_user();
   let mine = me.is_some() && id(author.get("id")) == me;
   let bot = author.get("bot").and_then(|b| b.boolean()).unwrap_or(false);
   let question = !mine && message.get("content").and_then(|c| c.text()).is_some_and(|c| c.contains('?'));
   Some((channel, Last { id: message_id, mine, bot, question, at: logic::made_at(message_id) }))
}

fn load_cleared() -> BTreeMap<u64, u64> {
   let Some(json) = storage::get(KEY).and_then(|text| Value::parse(&text)) else { return BTreeMap::new() };
   json
      .entries()
      .into_iter()
      .filter_map(|(channel, at)| Some((channel.parse().ok()?, at.text()?.parse().ok()?)))
      .take(logic::MOST_CLEARED)
      .collect()
}

fn store_cleared(cleared: &BTreeMap<u64, u64>, options: &Options) {
   if !options.remember {
      return;
   }
   let body = cleared.iter().map(|(channel, at)| format!("\"{channel}\":\"{at}\"")).collect::<Vec<_>>().join(",");
   if let Err(err) = storage::set(KEY, &format!("{{{body}}}")) {
      toast(&format!("Ghosted: could not save ({})", err.name()));
   }
}

/// One entry of the list: picture, name, date and Clear.
fn entry(dm: &Dm, n: u32, offset: i32) -> Result<Node, UiError> {
   let row = Node::create(DIALOG, &Component::Row(Stack { gap: Space::Md, align: Align::Center, wrap: false }))?;
   if let Some(url) = &dm.avatar
      && let Ok(picture) = Node::create(DIALOG, &Component::Image(Image { url: url.clone(), width: 40, height: 40 }))
   {
      row.insert(&picture, None);
   }
   let words = Node::create(DIALOG, &Component::Column(Stack { gap: Space::Xs, align: Align::Start, wrap: false }))?;
   words.insert(&Node::create(OPEN + n, &button(dm.name.clone(), None, ButtonStyle::Ghost, false))?, None);
   if let Some(last) = &dm.last {
      words.insert(&Node::create(DIALOG, &line(logic::date(last.at, offset), TextStyle::Muted))?, None);
   }
   row.insert(&words, None);
   row.insert(&Node::create(CLEAR + n, &button("Clear".to_owned(), None, ButtonStyle::Secondary, false))?, None);
   Ok(row)
}

fn list(ghosts: &Ghosts, channels: &[u64]) -> Result<Node, UiError> {
   let scroll = Node::create(DIALOG, &Component::Scroll(Scroll { max_height: Some(480), columns: 1 }))?;
   if channels.is_empty() {
      scroll.insert(&Node::create(DIALOG, &line("No ghosts here!".to_owned(), TextStyle::Body))?, None);
      return Ok(scroll);
   }
   let offset = local_offset(now()).unwrap_or(0);
   for (n, channel) in channels.iter().enumerate() {
      if let Some(dm) = ghosts.dms.get(channel) {
         scroll.insert(&entry(dm, n as u32, offset)?, None);
      }
   }
   Ok(scroll)
}

/// Brings the counter, the ghosts beside names and the open list up to date.
fn refresh(state: &mut State) {
   let options = Options::load();
   let rules = options.rules();
   let found = state.ghosts.ghosts(&rules, now());
   let drawn: Vec<(u64, bool)> = found
      .iter()
      .map(|c| (*c, state.ghosts.dms[c].last.as_ref().is_some_and(|l| l.question)))
      .collect();
   if drawn == state.drawn && (state.button.is_some() == (options.indicator && !found.is_empty())) {
      return;
   }
   state.drawn = drawn;
   if let Some(names) = &state.names {
      names.invalidate(None);
   }
   let label = found.len().to_string();
   let icon = Some(Icon::Svg(GHOST_SVG.to_owned()));
   if !options.indicator || found.is_empty() {
      state.button = None;
   } else if let Some((node, _)) = &state.button {
      let _ = node.update(&button(label, icon, ButtonStyle::Secondary, false));
   } else {
      match Node::create(BUTTON, &button(label, icon, ButtonStyle::Secondary, false)).and_then(|node| Ok((mount(Slot::ServerList.name(), &node)?, node))) {
         Ok((mounted, node)) => state.button = Some((node, mounted)),
         Err(err) => toast(&format!("Ghosted: no room for the counter in the server list ({})", err.name())),
      }
   }
   redraw_list(state, found);
}

fn redraw_list(state: &mut State, mut found: Vec<u64>) {
   let Some(shown) = state.shown.as_mut() else { return };
   found.truncate(MOST_SHOWN);
   match list(&state.ghosts, &found) {
      Ok(fresh) => {
         if let Some(old) = shown.list.take() {
            shown.root.remove(&old);
         }
         shown.root.insert(&fresh, None);
         shown.list = Some(fresh);
         let _ = shown.clear_all.update(&button("Clear All".to_owned(), None, ButtonStyle::Primary, found.is_empty()));
         shown.channels = found;
      },
      Err(err) => toast(&format!("Ghosted: could not draw the list ({})", err.name())),
   }
}

fn open_list() {
   STATE.with_borrow_mut(|state| {
      state.shown = None;
      let options = Options::load();
      let mut found = state.ghosts.ghosts(&options.rules(), now());
      found.truncate(MOST_SHOWN);
      let names: Vec<String> = found.iter().filter_map(|c| state.ghosts.dms.get(c)).map(|dm| dm.name.clone()).collect();
      let opened = (|| {
         let root = Node::create(DIALOG, &Component::Column(Stack { gap: Space::Md, align: Align::Stretch, wrap: false }))?;
         let footer = Node::create(DIALOG, &Component::Row(Stack { gap: Space::Sm, align: Align::End, wrap: false }))?;
         let clear_all = Node::create(CLEAR_ALL, &button("Clear All".to_owned(), None, ButtonStyle::Primary, found.is_empty()))?;
         footer.insert(&clear_all, None);
         footer.insert(&Node::create(CLOSE, &button("Close".to_owned(), None, ButtonStyle::Secondary, false))?, None);
         let dialog = Dialog { title: format!("Ghosted Users ({})", found.len()), subtitle: Some(logic::hint(&names)), size: DialogSize::Medium };
         let mounted = open_dialog(&dialog, &root, Some(&footer))?;
         Ok::<_, UiError>(Shown { _dialog: mounted, root, list: None, clear_all, channels: Vec::new() })
      })();
      match opened {
         Ok(shown) => {
            state.shown = Some(shown);
            redraw_list(state, found);
         },
         Err(err) => toast(&format!("Ghosted: could not open the list ({})", err.name())),
      }
   });
}

fn clear(channels: &[u64]) {
   STATE.with_borrow_mut(|state| {
      let options = Options::load();
      let rules = options.rules();
      let at = now();
      let mut changed = false;
      for channel in channels {
         changed |= state.ghosts.clear(*channel, &rules, at);
      }
      if changed {
         store_cleared(&state.ghosts.cleared, &options);
      }
      refresh(state);
   });
}

fn place_row(options: &Options) {
   let placed = if options.row {
      let row = MenuAction {
         row:         Choice { label: options.label.clone(), icon: Some(Icon::Svg(GHOST_SVG.to_owned())), danger: false },
         priority:    0,
         conditional: true,
         children:    Vec::new(),
      };
      match add_menu_action(ROW, MenuTarget::User, &row) {
         Ok(placed) => Some(placed),
         Err(err) => {
            toast(&format!("Ghosted: no menu row here ({})", err.name()));
            None
         },
      }
   } else {
      None
   };
   STATE.with_borrow_mut(|state| state.row = placed);
}

fn place_names(options: &Options) {
   let names = if options.icons {
      match decorate(NAMES, Decoration::MemberName.name(), 0) {
         Ok(names) => Some(names),
         Err(err) => {
            toast(&format!("Ghosted: this Discord build has no spot for ghosts beside DMs ({})", err.name()));
            None
         },
      }
   } else {
      None
   };
   STATE.with_borrow_mut(|state| state.names = names);
}

/// Looks up the newest message of the newest DMs, one at a time, after READY.
async fn check(generation: u32) {
   let (todo, stale) = STATE.with_borrow(|state| {
      let options = Options::load();
      (state.ghosts.unknown(&options.rules(), options.most_checked()), state.generation != generation)
   });
   if stale {
      return;
   }
   for channel in todo {
      let response = match get(format!("/channels/{channel}/messages?limit=1")).await {
         Ok(response) => response,
         Err(_) => continue,
      };
      if response.status == 429 {
         break;
      }
      if response.status != 200 {
         continue;
      }
      let newest = Value::parse(&response.body).and_then(|list| list.items().into_iter().next()).and_then(|m| message_of(&m));
      let gone = STATE.with_borrow_mut(|state| {
         if state.generation != generation {
            return true;
         }
         if let Some((found, last)) = newest.filter(|(found, _)| *found == channel) {
            state.ghosts.message(found, last);
            refresh(state);
         }
         false
      });
      if gone {
         return;
      }
   }
}

struct Ghosted;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway, discord_read],
   description: "A cute ghost will appear if you don't answer their DMs",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for Ghosted {
   async fn init() -> Result<(), String> {
      let all = || Filter { channel: None, guild: None, author: None };
      let gateway = |err: GatewayError| err.name().to_owned();
      let hooks = vec![
         subscribe(READY, Event::Ready.name(), all()).map_err(gateway)?,
         subscribe(CHANNEL_NEW, Event::ChannelCreate.name(), all()).map_err(gateway)?,
         subscribe(CHANNEL_GONE, Event::ChannelDelete.name(), all()).map_err(gateway)?,
         subscribe(MESSAGE, Event::MessageCreate.name(), all()).map_err(gateway)?,
         subscribe(MESSAGE_GONE, Event::MessageDelete.name(), all()).map_err(gateway)?,
      ];
      let options = Options::load();
      let cleared = if options.remember { load_cleared() } else { BTreeMap::new() };
      STATE.with_borrow_mut(|state| {
         state.hooks = hooks;
         state.ghosts.cleared = cleared;
      });
      place_names(&options);
      place_row(&options);
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      match key {
         OptionsKey::Row | OptionsKey::Label => {
            STATE.with_borrow_mut(|state| state.row = None);
            place_row(&settings);
         },
         OptionsKey::Icons => place_names(&settings),
         OptionsKey::Remember => {
            if settings.remember {
               STATE.with_borrow(|state| store_cleared(&state.ghosts.cleared, &settings));
            } else {
               storage::delete(KEY);
            }
         },
         OptionsKey::Check => {
            let generation = STATE.with_borrow(|state| state.generation);
            check(generation).await;
            return;
         },
         _ => {},
      }
      STATE.with_borrow_mut(|state| {
         state.drawn.clear();
         if let Some(names) = &state.names {
            names.invalidate(None);
         }
         refresh(state);
      });
   }

   async fn gateway_event(tag: u32, payload: &Payload) {
      let json = payload.json();
      match tag {
         READY => {
            let people: BTreeMap<u64, (String, String)> = json
               .get("users")
               .map(|u| u.items())
               .unwrap_or_default()
               .iter()
               .filter_map(person)
               .map(|(id, name, avatar)| (id, (name, avatar)))
               .collect();
            let dms: Vec<(u64, Dm)> = json.get("private_channels").map(|p| p.items()).unwrap_or_default().iter().filter_map(|c| dm_of(c, &people)).collect();
            let generation = STATE.with_borrow_mut(|state| {
               let cleared = std::mem::take(&mut state.ghosts.cleared);
               state.ghosts = Ghosts { cleared, ..Ghosts::default() };
               for (channel, dm) in dms {
                  state.ghosts.add(channel, dm);
               }
               state.generation = state.generation.wrapping_add(1);
               refresh(state);
               state.generation
            });
            check(generation).await;
         },
         CHANNEL_NEW => {
            if let Some((channel, dm)) = dm_of(&json, &BTreeMap::new()) {
               STATE.with_borrow_mut(|state| state.ghosts.add(channel, dm));
            }
         },
         CHANNEL_GONE => {
            if let Some(channel) = id(json.get("id")) {
               STATE.with_borrow_mut(|state| {
                  state.ghosts.remove(channel);
                  refresh(state);
               });
            }
         },
         MESSAGE => {
            if json.get("guild_id").is_some() {
               return;
            }
            let Some((channel, last)) = message_of(&json) else { return };
            STATE.with_borrow_mut(|state| {
               if state.ghosts.message(channel, last) {
                  refresh(state);
               }
            });
         },
         MESSAGE_GONE => {
            if json.get("guild_id").is_some() {
               return;
            }
            let (Some(channel), Some(message)) = (id(json.get("channel_id")), id(json.get("id"))) else { return };
            let refetch = STATE.with_borrow_mut(|state| {
               let gone = state.ghosts.deleted(channel, message);
               if gone {
                  refresh(state);
               }
               gone
            });
            if refetch {
               let generation = STATE.with_borrow(|state| state.generation);
               check(generation).await;
            }
         },
         _ => {},
      }
   }

   fn render(tag: u32, user: u64) -> Option<Rendered> {
      if tag != NAMES {
         return None;
      }
      let options = Options::load();
      if !options.icons {
         return None;
      }
      let question = STATE.with_borrow(|state| {
         let channel = state.ghosts.ghost_with(user, &options.rules(), now())?;
         Some(state.ghosts.dms.get(&channel)?.last.as_ref()?.question)
      })?;
      let color = question.then_some(logic::QUESTION);
      let glyph = Glyph { art: GlyphArt::Svg(GHOST_SVG.to_owned()), color, uri: None };
      Some(Rendered { pieces: vec![Piece { text: String::new(), color, icons: vec![glyph] }], tint: None })
   }

   fn menu_action_visible(_tag: u32, target: MenuTarget, user: u64) -> bool {
      target == MenuTarget::User && STATE.with_borrow(|state| state.ghosts.ghost_with(user, &Options::load().rules(), now()).is_some())
   }

   fn menu_children(_tag: u32, _target: MenuTarget, _id: u64) -> Vec<Choice> {
      Vec::new()
   }

   async fn menu_action(_tag: u32, _child: Option<u32>, target: MenuTarget, user: u64) {
      if target != MenuTarget::User {
         return;
      }
      let channel = STATE.with_borrow(|state| state.ghosts.ghost_with(user, &Options::load().rules(), now()));
      match channel {
         Some(channel) => clear(&[channel]),
         None => toast("Ghosted: nothing to unghost here"),
      }
   }

   async fn ui_event(tag: u32, event: UiEvent, _place: Place) {
      match (tag, event) {
         (BUTTON, UiEvent::Press) => open_list(),
         (CLOSE, UiEvent::Press) | (DIALOG, UiEvent::Dismissed) => STATE.with_borrow_mut(|state| state.shown = None),
         (CLEAR_ALL, UiEvent::Press) => {
            let all = STATE.with_borrow(|state| state.shown.as_ref().map(|s| s.channels.clone()).unwrap_or_default());
            clear(&all);
         },
         (tag, UiEvent::Press) if (CLEAR..OPEN).contains(&tag) => {
            let channel = STATE.with_borrow(|state| state.shown.as_ref()?.channels.get((tag - CLEAR) as usize).copied());
            if let Some(channel) = channel {
               clear(&[channel]);
            }
         },
         (tag, UiEvent::Press) if tag >= OPEN => {
            let channel = STATE.with_borrow(|state| state.shown.as_ref()?.channels.get((tag - OPEN) as usize).copied());
            if let Some(channel) = channel {
               STATE.with_borrow_mut(|state| state.shown = None);
               if let Err(err) = open_url(&format!("discord://-/channels/@me/{channel}")) {
                  toast(&format!("Ghosted: could not open that DM ({})", err.name()));
               }
            }
         },
         _ => {},
      }
   }
}
