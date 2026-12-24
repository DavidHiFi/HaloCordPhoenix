mod logic;

use std::{
   cell::RefCell,
   collections::{
      BTreeSet,
      HashMap,
   },
};

use logic::{
   Lists,
   Rules,
   Seen,
   Status,
};
use sunbird::plugin::{
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::current_user,
   json::Value,
   storage,
   stores::{
      Cell,
      sql,
   },
   ui::{
      Action,
      Choice,
      MenuAction,
      MenuTarget,
      PictureShape,
      add_menu_action,
      current_place,
      notify_picture,
      toast,
   },
};
use sunbird_sdk::Event;

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum StatusChoice {
   #[choice(value = "online", label = "Online")]
   Online,
   #[choice(value = "idle", label = "Idle")]
   Idle,
   #[choice(value = "dnd", label = "Do Not Disturb")]
   Dnd,
   #[choice(value = "invisible", label = "Invisible")]
   Invisible,
}

impl StatusChoice {
   const fn logic(self) -> Status {
      match self {
         Self::Online => Status::Online,
         Self::Idle => Status::Idle,
         Self::Dnd => Status::Dnd,
         Self::Invisible => Status::Invisible,
      }
   }
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "guilds",
      title = "Servers that bypass",
      description = "Server ids, separated with commas. You get a banner when someone pings you anywhere in them",
      default = ""
   )]
   guilds:         String,
   #[setting(
      key = "channels",
      title = "Channels that bypass",
      description = "Channel ids, separated with commas. You get a banner when someone pings you in them",
      default = ""
   )]
   channels:       String,
   #[setting(
      key = "users",
      title = "People who bypass",
      description = "User ids, separated with commas. You get a banner for every message they send you in DMs",
      default = ""
   )]
   users:          String,
   #[setting(
      key = "allowOutsideOfDms",
      title = "People bypass outside DMs too",
      description = "Also a banner when one of those people pings you in a server, like a server or channel bypass",
      default = false
   )]
   outside_dms:    bool,
   #[setting(
      key = "notificationSound",
      title = "Notification sound",
      description = "Play Discord's message sound with the banner. HaloCord has no sound call for plugins yet, so the banner shows without it",
      default = true
   )]
   #[expect(dead_code, reason = "HaloCord has no sound call for plugins yet")]
   sound:          bool,
   #[setting(
      key = "respectSilentPings",
      title = "Respect silent pings",
      description = "No banner for messages sent with @silent",
      default = true
   )]
   respect_silent: bool,
   #[setting(key = "statusToUse", title = "Status to bypass", description = "The status these banners get through", default = StatusChoice::Dnd)]
   status:         StatusChoice,
   #[setting(
      key = "skipOpenChannel",
      title = "Skip the open channel",
      description = "No banner for a message in the channel you have open",
      default = true
   )]
   skip_open:      bool,
   #[setting(
      key = "menuRows",
      title = "Right-click rows",
      description = "Add or Remove Status Bypass rows on people, channels and servers",
      default = true
   )]
   menu_rows:      bool,
   #[setting(key = "addLabel", title = "Add row label", description = "The row that lets something bypass", default = "Add Status Bypass")]
   add_label:      String,
   #[setting(key = "removeLabel", title = "Remove row label", description = "The row that stops it", default = "Remove Status Bypass")]
   remove_label:   String,
}

const MESSAGE: u32 = 1;
const READY: u32 = 2;
const SESSIONS: u32 = 3;
const ADD: u32 = 10;
const REMOVE: u32 = 11;
/// Where the right-click list lives, apart from the settings a plugin cannot write.
const KEY: &str = "bypass";
/// The most ids one list keeps from right clicks.
const MOST_IDS: usize = 1000;
/// The most channel mentions one banner looks up.
const MOST_LOOKUPS: usize = 5;

#[derive(Default)]
struct State {
   hooks:  Vec<Subscription>,
   rows:   Vec<Action>,
   status: Option<Status>,
   /// Added with a right click.
   picked: Lists,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn load_picked() -> Lists {
   let Some(json) = storage::get(KEY).and_then(|text| Value::parse(&text)) else {
      return Lists::default();
   };
   let read = |key: &str| json.get(key).and_then(|value| value.text()).map(|text| logic::ids(&text)).unwrap_or_default();
   Lists { guilds: read("guilds"), channels: read("channels"), users: read("users") }
}

fn save_picked(lists: &Lists) {
   let join = |set: &BTreeSet<u64>| set.iter().map(u64::to_string).collect::<Vec<_>>().join(", ");
   let json = format!(
      r#"{{"guilds":"{}","channels":"{}","users":"{}"}}"#,
      join(&lists.guilds),
      join(&lists.channels),
      join(&lists.users)
   );
   if let Err(err) = storage::set(KEY, &json) {
      toast(&format!("Status Bypass: could not save ({})", err.name()));
   }
}

fn typed(options: &Options) -> Lists {
   Lists { guilds: logic::ids(&options.guilds), channels: logic::ids(&options.channels), users: logic::ids(&options.users) }
}

fn list_for(lists: &mut Lists, target: MenuTarget) -> &mut BTreeSet<u64> {
   match target {
      MenuTarget::User => &mut lists.users,
      MenuTarget::Channel => &mut lists.channels,
      MenuTarget::Guild => &mut lists.guilds,
   }
}

fn place_rows(options: &Options) {
   let mut rows = Vec::new();
   if options.menu_rows {
      for (tag, label) in [(ADD, &options.add_label), (REMOVE, &options.remove_label)] {
         let row = MenuAction {
            row:         Choice { label: label.clone(), icon: None, danger: false },
            priority:    0,
            conditional: true,
            children:    Vec::new(),
         };
         for target in [MenuTarget::User, MenuTarget::Channel, MenuTarget::Guild] {
            rows.extend(add_menu_action(tag, target, &row).ok());
         }
      }
   }
   STATE.with_borrow_mut(|state| state.rows = rows);
}

/// Your status from a session list, the combined "all" session first.
fn status_of(sessions: &[Value]) -> Option<Status> {
   let pick = sessions
      .iter()
      .find(|session| session.get("session_id").and_then(|id| id.text()).as_deref() == Some("all"))
      .or_else(|| sessions.first())?;
   Status::parse(&pick.get("status")?.text()?)
}

fn id(value: &Value) -> Option<u64> {
   value.text().and_then(|text| text.parse().ok()).or_else(|| value.unsigned())
}

fn text(cell: Option<&Cell>) -> Option<String> {
   match cell? {
      Cell::Text(text) => Some(text.clone()),
      Cell::Blob(bytes) => String::from_utf8(bytes.clone()).ok(),
      _ => None,
   }
}

async fn row_json(query: &str, key: String) -> Option<Value> {
   let rows = sql(query.to_owned(), vec![key]).await.ok()?;
   Value::parse(&text(rows.rows.first()?.first())?)
}

async fn channel(channel: u64) -> Option<Value> {
   row_json("SELECT CAST(v AS TEXT) FROM channels WHERE substr(k, -20) = ? LIMIT 1", format!("{channel:020}")).await
}

/// Your roles in a server, from the member cache.
async fn my_roles(guild: u64, me: u64) -> Vec<u64> {
   row_json("SELECT CAST(v AS TEXT) FROM members WHERE k = ? LIMIT 1", format!("{guild:020}:{me:020}"))
      .await
      .and_then(|member| member.get("roles"))
      .map(|roles| roles.items().iter().filter_map(id).collect())
      .unwrap_or_default()
}

fn person_name(user: &Value) -> Option<String> {
   ["global_name", "username"].into_iter().find_map(|key| user.get(key)?.text().filter(|name| !name.is_empty()))
}

fn avatar(user: &Value, user_id: u64) -> String {
   match user.get("avatar").and_then(|hash| hash.text()) {
      Some(hash) => format!("https://cdn.discordapp.com/avatars/{user_id}/{hash}.png?size=128"),
      None => format!("https://cdn.discordapp.com/embed/avatars/{}.png", (user_id >> 22) % 6),
   }
}

async fn message(json: Value) {
   let options = Options::load();
   let Some(me) = current_user() else {
      return;
   };
   let Some(author) = json.get("author") else {
      return;
   };
   let Some(author_id) = author.get("id").as_ref().and_then(id) else {
      return;
   };
   let Some(channel_id) = json.get("channel_id").as_ref().and_then(id) else {
      return;
   };
   let guild = json.get("guild_id").as_ref().and_then(id);
   let content = json.get("content").and_then(|content| content.text()).unwrap_or_default();
   let flags = json.get("flags").and_then(|flags| flags.unsigned()).unwrap_or(0);
   let mentions = json.get("mentions").map(|list| list.items()).unwrap_or_default();
   let (status, picked) = STATE.with_borrow(|state| (state.status, state.picked.clone()));
   let lists = typed(&options).with(&picked);
   let mut mentions_me = mentions.iter().any(|user| user.get("id").as_ref().and_then(id) == Some(me))
      || json.get("mention_everyone").and_then(|all| all.boolean()).unwrap_or(false);
   let place = guild.is_some_and(|guild| lists.guilds.contains(&guild)) || lists.channels.contains(&channel_id);
   if !mentions_me && let Some(guild) = guild.filter(|_| place || options.outside_dms) {
      let pinged: Vec<u64> = json.get("mention_roles").map(|list| list.items().iter().filter_map(id).collect()).unwrap_or_default();
      if !pinged.is_empty() {
         mentions_me = my_roles(guild, me).await.iter().any(|role| pinged.contains(role));
      }
   }
   let kind = json.get("channel_type").and_then(|kind| kind.unsigned());
   let seen = Seen {
      author: author_id,
      channel: channel_id,
      guild,
      dm: guild.is_none() && kind.is_none_or(|kind| kind == 1),
      silent: flags & logic::SILENT != 0,
      empty: content.is_empty(),
      mentions_me,
      open: current_place().channel == Some(channel_id),
   };
   let rules = Rules {
      status:         options.status.logic(),
      respect_silent: options.respect_silent,
      outside_dms:    options.outside_dms,
      skip_open:      options.skip_open,
   };
   if !logic::notifies(&seen, me, status, rules, &lists) {
      return;
   }
   let mut channels = HashMap::new();
   for mentioned in logic::channel_mentions(&content).into_iter().take(MOST_LOOKUPS) {
      if let Some(name) = channel(mentioned).await.and_then(|json| json.get("name")?.text()) {
         channels.insert(mentioned, name);
      }
   }
   let people: HashMap<u64, String> =
      mentions.iter().filter_map(|user| Some((user.get("id").as_ref().and_then(id)?, person_name(user)?))).collect();
   let body = logic::readable(&content, &|id| channels.get(&id).cloned(), &|id| people.get(&id).cloned());
   let mut title = person_name(&author).unwrap_or_else(|| "Someone".to_owned());
   if guild.is_some() {
      let here = channel(channel_id).await;
      let name = here.as_ref().and_then(|json| json.get("name")?.text());
      let parent = here.as_ref().and_then(|json| json.get("parent_id")).as_ref().and_then(id);
      let category = match parent {
         Some(parent) => channel(parent).await.and_then(|json| json.get("name")?.text()),
         None => None,
      };
      title = logic::title(&title, name.as_deref(), category.as_deref());
   }
   notify_picture(&title, Some(&body), false, &avatar(&author, author_id), PictureShape::Circle);
}

struct BypassStatus;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [gateway],
   description: "Still get a banner from chosen people, channels and servers while you are on Do Not Disturb. Right-click one to let it through",
   version: "0.1.2",
   author: "DavidHiFi",
)]
impl Plugin for BypassStatus {
   async fn init() -> Result<(), String> {
      let all = || Filter { channel: None, guild: None, author: None };
      let gateway = |err: sunbird::plugin::gateway::GatewayError| err.name().to_owned();
      let mut hooks = Vec::new();
      for (tag, event) in [(MESSAGE, Event::MessageCreate.name()), (READY, Event::Ready.name()), (SESSIONS, "SESSIONS_REPLACE")] {
         hooks.push(subscribe(tag, event, all()).map_err(gateway)?);
      }
      let picked = load_picked();
      STATE.with_borrow_mut(|state| {
         state.hooks = hooks;
         state.picked = picked;
      });
      place_rows(&Options::load());
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      if matches!(key, OptionsKey::MenuRows | OptionsKey::AddLabel | OptionsKey::RemoveLabel) {
         STATE.with_borrow_mut(|state| state.rows.clear());
         place_rows(&settings);
      }
   }

   async fn gateway_event(tag: u32, payload: &Payload) {
      let json = payload.json();
      match tag {
         READY => {
            let status = status_of(&json.get("sessions").map(|list| list.items()).unwrap_or_default());
            STATE.with_borrow_mut(|state| state.status = status);
         },
         SESSIONS => {
            if let Some(status) = status_of(&json.items()) {
               STATE.with_borrow_mut(|state| state.status = Some(status));
            }
         },
         MESSAGE => message(json).await,
         _ => {},
      }
   }

   fn menu_action_visible(tag: u32, target: MenuTarget, id: u64) -> bool {
      if target == MenuTarget::User && current_user() == Some(id) {
         return false;
      }
      let listed = STATE.with_borrow_mut(|state| {
         let mut lists = typed(&Options::load()).with(&state.picked);
         list_for(&mut lists, target).contains(&id)
      });
      if tag == REMOVE { listed } else { !listed }
   }

   fn menu_children(_tag: u32, _target: MenuTarget, _id: u64) -> Vec<Choice> {
      Vec::new()
   }

   async fn menu_action(tag: u32, _child: Option<u32>, target: MenuTarget, id: u64) {
      let typed_in = list_for(&mut typed(&Options::load()), target).contains(&id);
      let (picked, full) = STATE.with_borrow_mut(|state| {
         let list = list_for(&mut state.picked, target);
         let full = tag == ADD && list.len() >= MOST_IDS;
         if tag == ADD && !full {
            list.insert(id);
         } else if tag == REMOVE {
            list.remove(&id);
         }
         (state.picked.clone(), full)
      });
      if full {
         toast("Status Bypass: that list is full, remove one first");
         return;
      }
      save_picked(&picked);
      if tag == REMOVE && typed_in {
         toast("Status Bypass: that id is typed in the plugin's settings, remove it there too");
      }
   }
}
