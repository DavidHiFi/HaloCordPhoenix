mod logic;

use std::cell::{
   Cell,
   RefCell,
};
use std::collections::HashMap;

use exports::sunbird::plugin::commands_handler::Outcome;
use exports::sunbird::plugin::ui_handler::Event;
use logic::Loc;
use sunbird::plugin::{
   commands::{
      Command,
      register,
   },
   discord::get,
   gateway::{
      subscribe,
      Filter,
      Payload,
      Subscription,
   },
   stores::sql,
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
   storage,
   types::Place,
   ui::{
      Align,
      Button,
      ButtonStyle,
      Component,
      Dialog,
      DialogSize,
      Input,
      InputStyle,
      Mounted,
      Node,
      Shortcut,
      Space,
      Stack,
      Text,
      TextStyle,
      UiError,
      add_shortcut,
      current_place,
      navigate,
      open_dialog,
      toast,
   },
};
use sunbird_sdk::Event as GatewayEvent;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "maxRecentChannels",
      title = "Recent chats kept",
      description = "How many recent chats the switcher remembers",
      default = 25.0
   )]
   max_recents:     f64,
   #[setting(
      key = "starredFirst",
      title = "Starred chats first",
      description = "Show starred chats above recent ones in the switcher",
      default = true
   )]
   starred_first:   bool,
   #[setting(
      key = "persistRecents",
      title = "Remember after restart",
      description = "Keep the recent list after Discord restarts",
      default = true
   )]
   persist:         bool,
   #[setting(
      key = "showUnreadBadges",
      title = "Unread counts",
      description = "Show how many mentions are waiting in each chat",
      default = true
   )]
   badges:          bool,
   #[setting(
      key = "addMentionedChannels",
      title = "Mentioned chats join the list",
      description = "Put a chat at the front of the list when a message there mentions you",
      default = true
   )]
   mentioned:       bool,
   #[setting(
      key = "shortcut",
      title = "Open shortcut",
      description = "Key combination that opens the switcher, like ctrl+tab",
      default = "ctrl+tab"
   )]
   shortcut_text:   String,
}

const RECENTS_KEY: &str = "recents";
const STARRED_KEY: &str = "starred";
const ROOT: u32 = 0;
const FIELD: u32 = 1;
const CMD_TAG: u32 = 2;
const TAG_BASE: u32 = 100;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Act {
   Go,
   Star,
   Remove,
}

type Targets = HashMap<u32, (Loc, Act)>;

struct State {
   hooks:    Vec<Subscription>,
   shortcut: Option<Mounted>,
   command:  Option<Command>,
   recents:  Vec<Loc>,
   starred:  Vec<Loc>,
   names:    HashMap<u64, String>,
   mentions: HashMap<u64, u64>,
   here:     Option<Loc>,
   filter:   String,
   targets:  Targets,
   dialog:   Option<Mounted>,
   root:     Option<Node>,
   body:     Option<Node>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State {
      hooks: Vec::new(),
      shortcut: None,
      command: None,
      recents: Vec::new(),
      starred: Vec::new(),
      names: HashMap::new(),
      mentions: HashMap::new(),
      here: None,
      filter: String::new(),
      targets: HashMap::new(),
      dialog: None,
      root: None,
      body: None,
   });
   static RUN: Cell<u64> = const { Cell::new(0) };
}

fn stack(gap: Space, align: Align) -> Stack {
   Stack { gap, align, wrap: false }
}

fn save_recents() {
   if Options::load().persist {
      let text = STATE.with_borrow(|state| logic::encode(&state.recents));
      let _ = storage::set(RECENTS_KEY, &text);
   }
}

fn save_starred() {
   let text = STATE.with_borrow(|state| logic::encode(&state.starred));
   let _ = storage::set(STARRED_KEY, &text);
}

async fn name_of(loc: Loc) -> Option<String> {
   let reply = get(format!("/channels/{}", loc.channel)).await.ok()?;
   if reply.status >= 300 {
      return None;
   }
   let body = Value::parse(&reply.body)?;
   let channel_name = body.get("name").and_then(|one| one.text()).unwrap_or_default();
   let guild_id = body.get("guild_id").and_then(|one| snowflake(&one));
   let text = match guild_id {
      Some(guild) if guild != loc.guild && loc.guild != 0 => channel_name,
      Some(guild) => {
         match get(format!("/guilds/{guild}")).await {
            Ok(g) if g.status < 300 => {
               let gname = Value::parse(&g.body).and_then(|one| one.get("name")).and_then(|one| one.text()).unwrap_or_default();
               if gname.is_empty() || channel_name.is_empty() { channel_name } else { format!("{gname} / {channel_name}") }
            },
            _ => channel_name,
         }
      },
      None => {
         // A DM: name the other person.
         let recipient = body.get("recipients").map(|list| list.items()).unwrap_or_default().into_iter().next();
         let who = recipient.as_ref().and_then(|one| one.get("global_name").or_else(|| one.get("username"))).and_then(|one| one.text());
         who.unwrap_or_else(|| "Direct message".to_owned())
      },
   };
   Some(text)
}

async fn note_place(loc: Loc, max: usize) {
   let mut changed = false;
   STATE.with_borrow_mut(|state| {
      if state.here != Some(loc) {
         state.here = Some(loc);
         logic::front(&mut state.recents, loc, max);
         changed = true;
      }
   });
   if changed {
      save_recents();
      let missing = STATE.with_borrow(|state| !state.names.contains_key(&loc.channel));
      if missing && let Some(name) = name_of(loc).await {
         STATE.with_borrow_mut(|state| {
            state.names.insert(loc.channel, name);
         });
      }
   }
}

fn button(tag: u32, label: &str, style: ButtonStyle) -> Result<Node, UiError> {
   Node::create(tag, &Component::Button(Button {
      label: label.to_owned(),
      icon: None,
      style,
      active: false,
      disabled: false,
   }))
}

fn snowflake(value: &Value) -> Option<u64> {
   value.unsigned().or_else(|| value.text()?.parse().ok())
}

fn cell_text(cell: &sunbird::plugin::stores::Cell) -> Option<String> {
   use sunbird::plugin::stores::Cell;
   match cell {
      Cell::Text(text) => Some(text.clone()),
      Cell::Integer(number) => Some(number.to_string()),
      _ => None,
   }
}

fn redraw() {
   let options = Options::load();
   let (places, names, starred, mentions, filter) = STATE.with_borrow(|state| {
      (
         logic::ordered(&state.recents, &state.starred, options.starred_first),
         state.names.clone(),
         state.starred.clone(),
         state.mentions.clone(),
         state.filter.clone(),
      )
   });
   let name_of = |loc: &Loc| names.get(&loc.channel).cloned();
   let places = logic::filtered(&places, &name_of, &filter);
   let built = (|| -> Result<(Node, Targets), UiError> {
      let body = Node::create(ROOT, &Component::Column(stack(Space::Sm, Align::Stretch)))?;
      let mut targets: Targets = HashMap::new();
      let next = |targets: &mut Targets, loc: Loc, act: Act| {
         let tag = TAG_BASE + targets.len() as u32;
         targets.insert(tag, (loc, act));
         tag
      };
      for loc in places {
         let go = next(&mut targets, loc, Act::Go);
         let star = next(&mut targets, loc, Act::Star);
         let remove = next(&mut targets, loc, Act::Remove);
         let mut label = names.get(&loc.channel).cloned().unwrap_or_else(|| format!("Chat {}", loc.channel));
         if options.badges && let Some(count) = mentions.get(&loc.channel).filter(|count| **count > 0) {
            label = format!("{label} ({count} mentions)");
         }
         if starred.contains(&loc) {
            label = format!("★ {label}");
         }
         let row = Node::create(ROOT, &Component::Row(stack(Space::Sm, Align::Center)))?;
         row.insert(&button(go, &label, ButtonStyle::Primary)?, None);
         row.insert(&button(star, if starred.contains(&loc) { "Unstar" } else { "Star" }, ButtonStyle::Secondary)?, None);
         row.insert(&button(remove, "Remove", ButtonStyle::Danger)?, None);
         body.insert(&row, None);
      }
      if targets.is_empty() {
         body.insert(
            &Node::create(ROOT, &Component::Text(Text {
               value: "No chats here yet. Visit a chat and it lands in this list.".to_owned(),
               style: TextStyle::Muted,
               color: None,
            }))?,
            None,
         );
      }
      Ok((body, targets))
   })();
   match built {
      Ok((body, targets)) => STATE.with_borrow_mut(|state| {
         state.targets = targets;
         if let Some(root) = &state.root {
            if let Some(old) = state.body.take() {
               root.remove(&old);
            }
            root.insert(&body, None);
         }
         state.body = Some(body);
      }),
      Err(err) => write(Level::Info, &format!("hc-recent-channel-switcher: could not draw ({})", err.name())),
   }
}

fn open_switcher() {
   if STATE.with_borrow(|state| state.dialog.is_some()) {
      redraw();
      return;
   }
   let built = (|| -> Result<(Mounted, Node), UiError> {
      let root = Node::create(ROOT, &Component::Column(stack(Space::Sm, Align::Stretch)))?;
      root.insert(
         &Node::create(FIELD, &Component::Input(Input {
            initial:     String::new(),
            placeholder: "Search recent chats".to_owned(),
            style:       InputStyle::Plain,
            multiline:   false,
         }))?,
         None,
      );
      let dialog = open_dialog(
         &Dialog {
            title:    "Recent chats".to_owned(),
            subtitle: None,
            size:     DialogSize::Medium,
         },
         &root,
         None,
      )?;
      Ok((dialog, root))
   })();
   match built {
      Ok((dialog, root)) => {
         STATE.with_borrow_mut(|state| {
            state.dialog = Some(dialog);
            state.root = Some(root);
            state.filter.clear();
         });
         redraw();
      },
      Err(err) => toast(&format!("Recent Channel Switcher: could not open ({})", err.name())),
   }
}

fn close_switcher() {
   STATE.with_borrow_mut(|state| {
      state.dialog = None;
      state.root = None;
      state.body = None;
      state.targets.clear();
      state.filter.clear();
   });
}

async fn refresh_mentions() {
   if !Options::load().badges {
      return;
   }
   match sql("SELECT channel_id, mention_count FROM read_states WHERE mention_count > 0 LIMIT 200".to_owned(), Vec::new()).await {
      Ok(rows) => {
         let mut found = HashMap::new();
         for row in &rows.rows {
            let (Some(channel), Some(count)) = (
               row.first().and_then(cell_text).and_then(|text| text.trim().parse().ok()),
               row.get(1).and_then(cell_text).and_then(|text| text.trim().parse().ok()),
            ) else {
               continue;
            };
            found.insert(channel, count);
         }
         STATE.with_borrow_mut(|state| state.mentions = found);
      },
      Err(err) => write(Level::Info, &format!("hc-recent-channel-switcher: mention counts failed: {err}")),
   }
}

fn place_shortcut() {
   let options = Options::load();
   let placed = logic::keys(&options.shortcut_text).and_then(|keys| {
      add_shortcut(
         0,
         &Shortcut { key: keys.key, ctrl: keys.ctrl, shift: keys.shift, alt: keys.alt },
      )
      .inspect_err(|err| write(Level::Info, &format!("hc-recent-channel-switcher: no shortcut ({})", err.name())))
      .ok()
   });
   STATE.with_borrow_mut(|state| state.shortcut = placed);
}

struct RecentChannelSwitcher;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway, discord_read],
   description: "Jumps back to chats you were just in, with stars and unread counts",
   version: "0.1.0",
   author: "x2b",
)]
impl Plugin for RecentChannelSwitcher {
   async fn init() -> Result<(), String> {
      let options = Options::load();
      if options.persist && let Some(text) = storage::get(RECENTS_KEY).as_deref() {
         STATE.with_borrow_mut(|state| state.recents = logic::decode(text));
      }
      if let Some(text) = storage::get(STARRED_KEY).as_deref() {
         STATE.with_borrow_mut(|state| state.starred = logic::decode(text));
      }
      match subscribe(
         0,
         GatewayEvent::MessageCreate.name(),
         Filter { channel: None, guild: None, author: None },
      ) {
         Ok(hook) => STATE.with_borrow_mut(|state| state.hooks = vec![hook]),
         Err(err) => write(Level::Info, &format!("hc-recent-channel-switcher: could not watch messages ({})", err.name())),
      }
      place_shortcut();
      let command = register(CMD_TAG, "recentchats", "Open the recent channel switcher", None)
         .inspect_err(|err| write(Level::Info, &format!("hc-recent-channel-switcher: no command: {err:?}")))
         .ok();
      STATE.with_borrow_mut(|state| state.command = command);
      let run = RUN.get() + 1;
      RUN.set(run);
      defer(0, run);
      Ok(())
   }

   async fn deferred(_tag: u32, run: u64) {
      while RUN.get() == run {
         let options = Options::load();
         let place = current_place();
         if let Some(channel) = place.channel {
            note_place(Loc { guild: place.guild.unwrap_or(0), channel }, logic::cap(options.max_recents)).await;
         }
         if STATE.with_borrow(|state| state.dialog.is_some()) {
            refresh_mentions().await;
            redraw();
         }
         sleep(2_000).await;
      }
   }

   async fn gateway_event(_tag: u32, payload: &Payload) {
      let options = Options::load();
      if !options.mentioned {
         return;
      }
      let me = current_user();
      let json = payload.json();
      let author = json.get("author").and_then(|one| one.get("id")).and_then(|one| snowflake(&one));
      if author.is_some() && author == me {
         return;
      }
      let mentioned = json
         .get("mentions")
         .map(|list| {
            list.items().iter().any(|one| {
               one.get("id").and_then(|id| snowflake(&id)) == me && me.is_some()
            })
         })
         .unwrap_or(false);
      if !mentioned {
         return;
      }
      let Some(channel) = payload.channel() else {
         return;
      };
      let loc = Loc { guild: payload.guild().unwrap_or(0), channel };
      note_place(loc, logic::cap(options.max_recents)).await;
   }

   async fn setting_changed(_key: OptionsKey, options: Options) {
      STATE.with_borrow_mut(|state| {
         let max = logic::cap(options.max_recents);
         state.recents.truncate(max);
         state.shortcut = None;
      });
      place_shortcut();
      if !options.persist {
         storage::delete(RECENTS_KEY);
      }
      save_recents();
   }

   async fn command(_tag: u32, _args: String, _place: Place) -> Outcome {
      refresh_mentions().await;
      open_switcher();
      Outcome::Reply(String::new())
   }

   async fn ui_event(tag: u32, event: Event, _place: Place) {
      match (tag, &event) {
         (0, Event::Press) => {
            refresh_mentions().await;
            open_switcher();
         },
         (FIELD, Event::Input(text)) => {
            STATE.with_borrow_mut(|state| state.filter = text.clone());
            redraw();
         },
         (FIELD, Event::Submit(_)) => {
            let first = STATE.with_borrow(|state| {
               state
                  .targets
                  .iter()
                  .filter(|(_, (_, act))| *act == Act::Go)
                  .map(|(tag, _)| *tag)
                  .min()
            });
            if let Some(tag) = first {
               press(tag).await;
            }
         },
         (ROOT, Event::Dismissed) => close_switcher(),
         _ => {
            if matches!(event, Event::Press) {
               press(tag).await;
            }
         },
      }
   }
}

async fn press(tag: u32) {
   let hit = STATE.with_borrow(|state| state.targets.get(&tag).copied());
   let Some((loc, act)) = hit else {
      return;
   };
   match act {
      Act::Go => {
         close_switcher();
         if navigate((loc.guild != 0).then_some(loc.guild), loc.channel, None).is_err() {
            toast("Recent Channel Switcher: could not open that chat");
         }
      },
      Act::Star => {
         STATE.with_borrow_mut(|state| {
            logic::toggle_star(&mut state.starred, loc);
         });
         save_starred();
         redraw();
      },
      Act::Remove => {
         STATE.with_borrow_mut(|state| {
            logic::remove(&mut state.recents, &mut state.starred, loc);
         });
         save_recents();
         save_starred();
         redraw();
      },
   }
}
