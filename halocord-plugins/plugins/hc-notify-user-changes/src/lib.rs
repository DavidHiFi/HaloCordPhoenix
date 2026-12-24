mod logic;

use std::{
   cell::RefCell,
   collections::{
      HashMap,
      HashSet,
   },
};

use logic::Voice;
use sunbird::plugin::{
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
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
      notify,
      notify_picture,
      toast,
   },
};
use sunbird_sdk::Event;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "notifyStatus",
      title = "Status changes",
      description = "Tell me when someone I watch goes online, idle, Do Not Disturb or offline",
      default = true
   )]
   status:   bool,
   #[setting(
      key = "notifyVoice",
      title = "Voice changes",
      description = "Tell me when someone I watch joins or leaves a voice channel",
      default = false
   )]
   voice:    bool,
   #[setting(
      key = "notifyMoves",
      title = "Voice moves",
      description = "Also tell me when they move from one voice channel to another",
      default = true
   )]
   moves:    bool,
   #[setting(
      key = "skipMyChannel",
      title = "Quiet when they join me",
      description = "Say nothing when they join the voice channel I'm already in",
      default = true
   )]
   mine:     bool,
   #[setting(
      key = "notifyMessage",
      title = "Messages",
      description = "Tell me when someone I watch sends a message anywhere I can see",
      default = false
   )]
   message:  bool,
   #[setting(
      key = "messagePreview",
      title = "Show the message",
      description = "Put the start of their message in the alert",
      default = true
   )]
   preview:  bool,
   #[setting(
      key = "previewLength",
      title = "Preview length",
      description = "How many characters of the message to show",
      default = 200.0
   )]
   length:   f64,
   #[setting(
      key = "persistNotifications",
      title = "Keep alerts open",
      description = "Alerts stay until closed, instead of going after a few seconds",
      default = false
   )]
   sticky:   bool,
   #[setting(
      key = "showAvatar",
      title = "Show their picture",
      description = "Show the person's profile picture in the alert",
      default = true
   )]
   avatar:   bool,
   #[setting(
      key = "skipOpenChannel",
      title = "Quiet in the open chat",
      description = "Say nothing for messages in the chat you are reading right now",
      default = false
   )]
   skip_open: bool,
   #[setting(
      key = "userIds",
      title = "More people to watch",
      description = "User IDs to watch as well as those picked from the right-click menu, split by commas",
      default = ""
   )]
   user_ids: String,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Watch,
   Unwatch,
   Ready,
   Supplemental,
   Guild,
   Presence,
   Voice,
   Message,
}

const WATCHED: &str = "watched";

#[derive(Default)]
struct State {
   /// Picked from the menu and kept in storage.
   picked:   HashSet<u64>,
   me:       Option<u64>,
   names:    HashMap<u64, (String, Option<String>)>,
   statuses: HashMap<u64, String>,
   seats:    HashMap<u64, u64>,
   rows:     Vec<Action>,
   hooks:    Vec<Subscription>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn id(json: &Value, key: &str) -> Option<u64> {
   let value = json.get(key)?;
   value.text().and_then(|text| text.parse().ok()).or_else(|| value.unsigned())
}

fn watching(user: u64) -> bool {
   STATE.with_borrow(|state| state.picked.contains(&user))
      || logic::parse_ids(&Options::load().user_ids).contains(&user)
}

fn save(picked: &HashSet<u64>) {
   let mut ids: Vec<u64> = picked.iter().copied().collect();
   ids.sort_unstable();
   let _ = storage::set(WATCHED, &logic::encode(&ids));
}

/// Learns a name and picture from any user object.
fn learn(user: &Value) {
   let Some(user_id) = id(user, "id") else {
      return;
   };
   let name = user
      .get("global_name")
      .and_then(|name| name.text())
      .filter(|name| !name.is_empty())
      .or_else(|| user.get("username")?.text());
   if let Some(name) = name {
      let avatar = user.get("avatar").and_then(|hash| hash.text());
      STATE.with_borrow_mut(|state| state.names.insert(user_id, (name, avatar)));
   }
}

fn seat(state: &Value) {
   if let Some(user) = id(state, "user_id") {
      match id(state, "channel_id") {
         Some(channel) => STATE.with_borrow_mut(|s| s.seats.insert(user, channel)),
         None => STATE.with_borrow_mut(|s| s.seats.remove(&user)),
      };
   }
}

fn guild(guild: &Value) {
   for state in guild.get("voice_states").map(|list| list.items()).unwrap_or_default() {
      seat(&state);
   }
}

fn presence_seed(list: Option<Value>) {
   for presence in list.map(|list| list.items()).unwrap_or_default() {
      let user = id(&presence, "user_id").or_else(|| presence.get("user").and_then(|user| id(&user, "id")));
      if let (Some(user), Some(status)) = (user, presence.get("status").and_then(|status| status.text())) {
         STATE.with_borrow_mut(|state| state.statuses.insert(user, status));
      }
   }
}

async fn first_text(query: &str, key: String) -> Option<String> {
   let rows = sql(query.to_owned(), vec![key]).await.ok()?;
   match rows.rows.into_iter().next()?.into_iter().next()? {
      Cell::Text(text) => Some(text),
      Cell::Blob(bytes) => String::from_utf8(bytes).ok(),
      _ => None,
   }
}

async fn channel_name(channel: u64) -> Option<String> {
   first_text(
      "SELECT json_extract(CAST(v AS TEXT), '$.name') FROM channels WHERE k LIKE ? LIMIT 1",
      format!("%:{channel:020}"),
   )
   .await
   .filter(|name| !name.is_empty())
}

async fn guild_name(guild: u64) -> Option<String> {
   first_text(
      "SELECT COALESCE(json_extract(CAST(v AS TEXT), '$.name'), json_extract(CAST(v AS TEXT), '$.properties.name')) FROM guilds WHERE k = ? LIMIT 1",
      format!("{guild:020}"),
   )
   .await
}

/// A member row is the last place a name hides when the gateway sent only an ID.
async fn member_name(user: u64) -> Option<String> {
   first_text(
      "SELECT COALESCE(json_extract(CAST(v AS TEXT), '$.nick'), json_extract(CAST(v AS TEXT), '$.user.global_name'), json_extract(CAST(v AS TEXT), '$.user.username')) FROM members WHERE k LIKE ? LIMIT 1",
      format!("%:{user:020}"),
   )
   .await
}

async fn alert(user: u64, body: String) {
   let options = Options::load();
   let known = STATE.with_borrow(|state| state.names.get(&user).cloned());
   let (name, avatar) = match known {
      Some(known) => known,
      None => (member_name(user).await.unwrap_or_else(|| format!("User {user}")), None),
   };
   let title = name;
   let picture = options.avatar.then(|| avatar_url(user, avatar.as_deref()));
   match picture {
      Some(url) => notify_picture(&title, Some(&body), options.sticky, &url, PictureShape::Circle),
      None => notify(&title, Some(&body), options.sticky),
   }
}

fn avatar_url(user: u64, hash: Option<&str>) -> String {
   match hash {
      Some(hash) if !hash.is_empty() => format!("https://cdn.discordapp.com/avatars/{user}/{hash}.png?size=128"),
      _ => format!("https://cdn.discordapp.com/embed/avatars/{}.png", (user >> 22) % 6),
   }
}

fn add_rows() -> Result<(), String> {
   let row = |label: &str| MenuAction {
      row:         Choice {
         label:  label.to_owned(),
         icon:   None,
         danger: false,
      },
      priority:    0,
      conditional: true,
      children:    Vec::new(),
   };
   let menu = |err: sunbird::plugin::ui::UiError| format!("menu row: {}", err.name());
   let rows = vec![
      add_menu_action(Hook::Watch.into(), MenuTarget::User, &row("Notify on changes")).map_err(menu)?,
      add_menu_action(Hook::Unwatch.into(), MenuTarget::User, &row("Stop notifying on changes")).map_err(menu)?,
   ];
   STATE.with_borrow_mut(|state| state.rows = rows);
   Ok(())
}

struct NotifyUserChanges;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway],
   description: "Adds Notify on changes to a person's right-click menu, then tells you when they change status, move in voice or send a message",
   version: "0.2.0",
   author: "DavidHiFi",
   tags: Hook,
)]
impl Plugin for NotifyUserChanges {
   async fn init() -> Result<(), String> {
      let picked: HashSet<u64> = storage::get(WATCHED).map(|json| logic::decode(&json)).unwrap_or_default().into_iter().collect();
      STATE.with_borrow_mut(|state| state.picked = picked);
      let all = || Filter {
         channel: None,
         guild:   None,
         author:  None,
      };
      let gateway = |err: sunbird::plugin::gateway::GatewayError| err.name().to_owned();
      let mut hooks = Vec::new();
      for (hook, event) in [
         (Hook::Ready, Event::Ready.name()),
         (Hook::Supplemental, Event::ReadySupplemental.name()),
         (Hook::Guild, Event::GuildCreate.name()),
         (Hook::Presence, "PRESENCE_UPDATE"),
         (Hook::Voice, Event::VoiceStateUpdate.name()),
         (Hook::Message, Event::MessageCreate.name()),
      ] {
         hooks.push(subscribe(hook.into(), event, all()).map_err(gateway)?);
      }
      STATE.with_borrow_mut(|state| state.hooks = hooks);
      add_rows()
   }

   fn menu_action_visible(tag: Hook, target: MenuTarget, user: u64) -> bool {
      if target != MenuTarget::User || STATE.with_borrow(|state| state.me == Some(user)) {
         return false;
      }
      let picked = STATE.with_borrow(|state| state.picked.contains(&user));
      match tag {
         Hook::Watch => !watching(user),
         Hook::Unwatch => picked,
         _ => false,
      }
   }

   async fn menu_action(tag: Hook, _child: Option<u32>, _target: MenuTarget, user: u64) {
      let now = STATE.with_borrow_mut(|state| {
         let watched = match tag {
            Hook::Watch => {
               state.picked.insert(user);
               true
            },
            Hook::Unwatch => {
               state.picked.remove(&user);
               false
            },
            _ => return None,
         };
         save(&state.picked);
         Some(watched)
      });
      match now {
         Some(true) => toast("You'll be told when they change"),
         Some(false) => toast("No longer watching them"),
         None => {},
      }
   }

   async fn gateway_event(tag: Hook, payload: &Payload) {
      let json = payload.json();
      let options = Options::load();
      match tag {
         Hook::Ready => {
            let me = json.get("user").and_then(|user| id(&user, "id"));
            if let Some(user) = json.get("user") {
               learn(&user);
            }
            STATE.with_borrow_mut(|state| {
               state.me = me;
               state.seats.clear();
            });
            for user in json.get("users").map(|list| list.items()).unwrap_or_default() {
               learn(&user);
            }
            for each in json.get("guilds").map(|list| list.items()).unwrap_or_default() {
               guild(&each);
            }
            presence_seed(json.get("presences"));
         },
         Hook::Supplemental => {
            for each in json.get("guilds").map(|list| list.items()).unwrap_or_default() {
               guild(&each);
            }
            presence_seed(json.get("merged_presences").and_then(|merged| merged.get("friends")));
         },
         Hook::Guild => guild(&json),
         Hook::Presence => {
            let Some(user) = json.get("user") else {
               return;
            };
            learn(&user);
            let (Some(user), Some(status)) = (id(&user, "id"), json.get("status").and_then(|status| status.text()))
            else {
               return;
            };
            // Every server sends its own copy, and activity changes come through here too.
            let before = STATE.with_borrow_mut(|state| state.statuses.insert(user, status.clone()));
            if options.status && before.is_some_and(|before| before != status) && watching(user) {
               alert(user, format!("is now {}", logic::status_word(&status))).await;
            }
         },
         Hook::Voice => {
            let Some(user) = id(&json, "user_id") else {
               return;
            };
            if let Some(member) = json.get("member").and_then(|member| member.get("user")) {
               learn(&member);
            }
            let new = id(&json, "channel_id");
            let (old, mine) = STATE.with_borrow(|state| {
               (state.seats.get(&user).copied(), state.me.and_then(|me| state.seats.get(&me).copied()))
            });
            seat(&json);
            if !options.voice || !watching(user) {
               return;
            }
            if let Some(change) = logic::voice_change(old, new, mine, options.mine, options.moves) {
               let name = match new {
                  Some(channel) if change != Voice::Left => channel_name(channel).await,
                  _ => None,
               };
               alert(user, logic::voice_text(change, name.as_deref())).await;
            }
         },
         Hook::Message => {
            let Some(author) = json.get("author") else {
               return;
            };
            let Some(user) = id(&author, "id") else {
               return;
            };
            if !options.message || STATE.with_borrow(|state| state.me == Some(user)) || !watching(user) {
               return;
            }
            if options.skip_open
               && let Some(open) = current_place().channel
               && Some(open) == id(&json, "channel_id")
            {
               return;
            }
            learn(&author);
            let channel = id(&json, "channel_id");
            let place = match (id(&json, "guild_id"), channel) {
               (Some(guild), Some(channel)) => {
                  let room = channel_name(channel).await.map(|name| format!("#{name}"));
                  match (guild_name(guild).await, room) {
                     (Some(server), Some(room)) => format!("in {server} › {room}"),
                     (None, Some(room)) => format!("in {room}"),
                     (Some(server), None) => format!("in {server}"),
                     (None, None) => "in a server".to_owned(),
                  }
               },
               _ => "in a DM".to_owned(),
            };
            let content = json.get("content").and_then(|content| content.text()).unwrap_or_default();
            let body = if options.preview && !content.is_empty() {
               let limit = options.length.clamp(10.0, 2000.0) as usize;
               format!("sent a message {place}: {}", logic::preview(&content, limit))
            } else {
               format!("sent a message {place}")
            };
            alert(user, body).await;
         },
         Hook::Watch | Hook::Unwatch => {},
      }
   }
}
