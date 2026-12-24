//! Relationship Notifier: tells you when a friend, a group chat or a server removes you, or a
//! friend request is taken back, also for what happened while Discord was closed. A port of
//! Vencord's RelationshipNotifier.
//!
//! The four lists are kept per account and compared with the full lists Discord sends when it
//! connects. What you remove yourself is known by the client's own DELETE request and stays quiet.
//! Plugins have no bar across the top of the window, so the extra notice is a notice that stays
//! until you close it. Plugins cannot open a profile, so pressing a notice does nothing.

mod logic;

use std::{
   cell::RefCell,
   collections::{
      HashMap,
      HashSet,
   },
};

use hcs_logic::json::{
   object,
   string,
};
use logic::{
   BLOCKED,
   FRIEND,
   INCOMING,
   Kind,
   Notice,
   OUTGOING,
   Snapshot,
   Thing,
   Things,
   Wanted,
};
use sunbird::plugin::{
   discord::{
      Endpoint,
      Interceptor,
      Method,
      Pattern,
      Request,
      Route,
      get,
      observe,
   },
   entities::Body,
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
   storage,
   ui::{
      PictureShape,
      notify,
      notify_picture,
   },
};
use sunbird_sdk::Event;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "notices",
      title = "Notices",
      description = "Also keep the notice on your screen when removed, until you close it (use this if you don't want to miss any notifications).",
      default = false
   )]
   notices:  bool,
   #[setting(
      key = "offlineRemovals",
      title = "Offline Removals",
      description = "Notify you when starting discord if you were removed while offline.",
      default = true
   )]
   offline:  bool,
   #[setting(
      key = "friends",
      title = "Friends",
      description = "Notify when a friend removes you",
      default = true
   )]
   friends:  bool,
   #[setting(
      key = "friendRequestCancels",
      title = "Friend Request Cancels",
      description = "Notify when a friend request is cancelled",
      default = true
   )]
   requests: bool,
   #[setting(
      key = "servers",
      title = "Servers",
      description = "Notify when removed from a server",
      default = true
   )]
   servers:  bool,
   #[setting(
      key = "groups",
      title = "Groups",
      description = "Notify when removed from a group chat",
      default = true
   )]
   groups:   bool,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Ready,
   Guild,
   GuildGone,
   Channel,
   ChannelGone,
   Person,
   PersonGone,
   Removing,
   Load,
}

const TITLE: &str = "Relationship Notifier";
/// Group chats' channel type.
const GROUP: u64 = 3;
/// How long a removal waits for the answer to a request of your own that caused it.
const OWN_WAIT_MS: u32 = 2500;
/// How long to wait for Discord's own full lists before asking for them.
const READY_WAIT_MS: u32 = 20_000;
/// Notices shown at once for one start, so a long absence does not fill the screen.
const MOST_NOTICES: usize = 10;

#[derive(Default)]
struct State {
   account: Option<u64>,
   now:     Snapshot,
   /// Everyone with a relationship of any kind, by its type.
   kinds:   HashMap<u64, u64>,
   /// What you removed yourself in this run.
   mine:    HashSet<u64>,
   hooks:   Vec<Subscription>,
   watched: Vec<Interceptor>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn id(json: &Value, key: &str) -> Option<u64> {
   let value = json.get(key)?;
   value.text().and_then(|text| text.parse().ok()).or_else(|| value.unsigned())
}

fn text(json: &Value, key: &str) -> Option<String> {
   json.get(key)?.text().filter(|text| !text.is_empty())
}

fn list(json: &Value, key: &str) -> Vec<Value> {
   json.get(key).map(|list| list.items()).unwrap_or_default()
}

fn person(user: &Value, who: u64) -> Option<Thing> {
   let name = text(user, "username").or_else(|| text(user, "global_name"))?;
   Some(Thing { name, picture: logic::picture("avatars", who, text(user, "avatar").as_deref()) })
}

/// A server, whose name sits in `properties` in the list Discord sends at first.
fn server(json: &Value) -> Option<(u64, Thing)> {
   let guild = id(json, "id")?;
   let inner = json.get("properties");
   let read = |key: &str| text(json, key).or_else(|| inner.as_ref().and_then(|inner| text(inner, key)));
   let name = read("name")?;
   Some((guild, Thing { name, picture: logic::picture("icons", guild, read("icon").as_deref()) }))
}

fn group(json: &Value, users: &HashMap<u64, Thing>) -> Option<(u64, Thing)> {
   let channel = id(json, "id")?;
   if json.get("type")?.unsigned()? != GROUP {
      return None;
   }
   let name = text(json, "name").unwrap_or_else(|| {
      let mut names = list(json, "recipients").iter().filter_map(|user| text(user, "username")).collect::<Vec<_>>();
      if names.is_empty() {
         let ids = list(json, "recipient_ids");
         names = ids
            .iter()
            .filter_map(|each| each.text()?.parse().ok())
            .filter_map(|who: u64| users.get(&who).map(|user| user.name.clone()))
            .collect();
      }
      names.join(", ")
   });
   Some((channel, Thing { name, picture: logic::picture("channel-icons", channel, text(json, "icon").as_deref()) }))
}

fn stored(account: u64) -> Option<Snapshot> {
   let json = Value::parse(&storage::get(&format!("seen-{account}"))?)?;
   let things = |key: &str| {
      let mut out = Things::new();
      for (id, each) in json.get(key).map(|map| map.entries()).unwrap_or_default() {
         if let Ok(id) = id.parse() {
            out.insert(id, Thing {
               name:    text(&each, "name").unwrap_or_default(),
               picture: text(&each, "picture").unwrap_or_default(),
            });
         }
      }
      out
   };
   Some(Snapshot {
      friends:  things("friends"),
      requests: things("requests"),
      guilds:   things("guilds"),
      groups:   things("groups"),
   })
}

fn save() {
   let things = |things: &Things| {
      let ids = things.keys().map(ToString::to_string).collect::<Vec<_>>();
      object(ids.iter().map(String::as_str).zip(
         things.values().map(|thing| object([("name", string(&thing.name)), ("picture", string(&thing.picture))])),
      ))
   };
   STATE.with_borrow(|state| {
      let Some(account) = state.account else {
         return;
      };
      let text = object([
         ("friends", things(&state.now.friends)),
         ("requests", things(&state.now.requests)),
         ("guilds", things(&state.now.guilds)),
         ("groups", things(&state.now.groups)),
      ]);
      let _ = storage::set(&format!("seen-{account}"), &text);
   });
}

fn show(notice: &Notice, options: &Options) {
   if notice.picture.is_empty() {
      notify(TITLE, Some(&notice.text), options.notices);
   } else {
      notify_picture(TITLE, Some(&notice.text), options.notices, &notice.picture, PictureShape::Circle);
   }
}

/// One relationship as Discord lists it: the person in `user`, or in `users` by `user_id`.
fn relationship(each: &Value, users: &HashMap<u64, Thing>) {
   let user = each.get("user");
   let Some(who) = id(each, "id").or_else(|| id(each, "user_id")).or_else(|| id(user.as_ref()?, "id")) else {
      return;
   };
   let Some(kind) = each.get("type").and_then(|kind| kind.unsigned()) else {
      return;
   };
   let thing = user.as_ref().and_then(|user| person(user, who)).or_else(|| users.get(&who).cloned());
   STATE.with_borrow_mut(|state| {
      let before = state.now.friends.remove(&who);
      let before = state.now.requests.remove(&who).or(before);
      state.kinds.insert(who, kind);
      state.mine.remove(&who);
      let thing = thing.or(before).unwrap_or_else(|| Thing { name: who.to_string(), picture: String::new() });
      match kind {
         FRIEND => _ = state.now.friends.insert(who, thing),
         INCOMING => _ = state.now.requests.insert(who, thing),
         _ => {},
      }
   });
}

/// Takes Discord's full lists: compares them with what `account` had last time, then keeps them.
fn full(account: u64, relationships: &[Value], guilds: &[Value], channels: &[Value], users: &HashMap<u64, Thing>) {
   let old = stored(account);
   STATE.with_borrow_mut(|state| {
      state.account = Some(account);
      state.now = Snapshot::default();
      state.kinds.clear();
      state.mine.clear();
   });
   for each in relationships {
      relationship(each, users);
   }
   let options = Options::load();
   let notices = STATE.with_borrow_mut(|state| {
      for each in guilds {
         match (server(each), id(each, "id")) {
            (Some((guild, thing)), _) => _ = state.now.guilds.insert(guild, thing),
            // A server that is down or sent in part still lists its id: keep what was known.
            (None, Some(guild)) => {
               let known = old.as_ref().and_then(|old| old.guilds.get(&guild).cloned());
               state.now.guilds.insert(guild, known.unwrap_or_else(|| Thing {
                  name:    guild.to_string(),
                  picture: String::new(),
               }));
            },
            (None, None) => {},
         }
      }
      state.now.groups = channels.iter().filter_map(|each| group(each, users)).collect();
      let old = old.filter(|_| options.offline)?;
      let wanted = Wanted {
         friends:  options.friends,
         requests: options.requests,
         servers:  options.servers,
         groups:   options.groups,
      };
      let answered = |who: u64| matches!(state.kinds.get(&who), Some(&(FRIEND | BLOCKED | OUTGOING)));
      Some(logic::offline(&old, &state.now, wanted, answered))
   });
   save();
   for notice in notices.iter().flatten().take(MOST_NOTICES) {
      show(notice, &options);
   }
}

/// Reads the full lists from Discord, for when the plugin is turned on after they arrived.
async fn load() {
   sleep(READY_WAIT_MS).await;
   if STATE.with_borrow(|state| state.account.is_some()) {
      return;
   }
   let Some(account) = current_user() else {
      return;
   };
   let mut lists = Vec::new();
   for path in ["/users/@me/relationships", "/users/@me/guilds", "/users/@me/channels"] {
      let Ok(response) = get(path.to_owned()).await else {
         return;
      };
      let Some(json) = Some(response).filter(|response| response.status == 200).and_then(|response| Value::parse(&response.body)) else {
         return;
      };
      lists.push(json.items());
   }
   if let ([relationships, guilds, channels], None) = (lists.as_slice(), STATE.with_borrow(|state| state.account)) {
      full(account, relationships, guilds, channels, &HashMap::new());
   }
}

/// Tells about `gone` unless you did it yourself, which the client's own request shows.
async fn removed(kind: Kind, who: u64, gone: Option<Thing>) {
   save();
   let Some(thing) = gone else {
      return;
   };
   let options = Options::load();
   let wanted = match kind {
      Kind::Friend => options.friends,
      Kind::Request => options.requests,
      Kind::Guild => options.servers,
      Kind::Group => options.groups,
   };
   if !wanted {
      return;
   }
   sleep(OWN_WAIT_MS).await;
   if !STATE.with_borrow_mut(|state| state.mine.remove(&who)) {
      show(&logic::live(kind, &thing), &options);
   }
}

struct RelationshipNotifier;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   tags: Hook,
   grants: [gateway, discord_read],
   description: "Notifies you when a friend, group chat, or server removes you.",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for RelationshipNotifier {
   async fn init() -> Result<(), String> {
      let mut hooks = Vec::new();
      for (hook, event) in [
         (Hook::Ready, Event::Ready.name()),
         (Hook::Guild, Event::GuildCreate.name()),
         (Hook::Guild, "GUILD_UPDATE"),
         (Hook::GuildGone, Event::GuildDelete.name()),
         (Hook::Channel, Event::ChannelCreate.name()),
         (Hook::Channel, Event::ChannelUpdate.name()),
         (Hook::ChannelGone, Event::ChannelDelete.name()),
         (Hook::Person, Event::RelationshipAdd.name()),
         (Hook::Person, Event::RelationshipUpdate.name()),
         (Hook::PersonGone, Event::RelationshipRemove.name()),
      ] {
         let all = Filter { channel: None, guild: None, author: None };
         hooks.push(subscribe(hook.into(), event, all).map_err(|err| err.name().to_owned())?);
      }
      let mut watched = Vec::new();
      for prefix in ["/users/@me/relationships/", "/users/@me/guilds/", "/guilds/", "/channels/"] {
         watched.push(observe(Hook::Removing.into(), &Route {
            method:   Some(Method::Delete),
            endpoint: Endpoint::Path(Pattern { prefix: prefix.to_owned(), suffix: None }),
         }));
      }
      STATE.with_borrow_mut(|state| {
         state.hooks = hooks;
         state.watched = watched;
      });
      defer(Hook::Load.into(), 0);
      Ok(())
   }

   async fn deferred(_tag: Hook, _id: u64) {
      load().await;
   }

   async fn gateway_event(tag: Hook, payload: &Payload) {
      let json = payload.json();
      match tag {
         Hook::Ready => {
            let Some(account) = json.get("user").and_then(|user| id(&user, "id")).or_else(current_user) else {
               return;
            };
            let users = list(&json, "users")
               .iter()
               .filter_map(|user| id(user, "id").and_then(|who| Some((who, person(user, who)?))))
               .collect();
            full(account, &list(&json, "relationships"), &list(&json, "guilds"), &list(&json, "private_channels"), &users);
         },
         Hook::Guild => {
            let Some((guild, thing)) = server(&json) else {
               return;
            };
            let changed = STATE.with_borrow_mut(|state| {
               state.mine.remove(&guild);
               state.now.guilds.insert(guild, thing.clone()) != Some(thing)
            });
            if changed {
               save();
            }
         },
         Hook::GuildGone => {
            let down = json.get("unavailable").and_then(|down| down.boolean()) == Some(true);
            if let Some(guild) = id(&json, "id").filter(|_| !down) {
               let gone = STATE.with_borrow_mut(|state| state.now.guilds.remove(&guild));
               removed(Kind::Guild, guild, gone).await;
            }
         },
         Hook::Channel => {
            let Some((channel, thing)) = group(&json, &HashMap::new()) else {
               return;
            };
            let changed = STATE.with_borrow_mut(|state| {
               state.mine.remove(&channel);
               state.now.groups.insert(channel, thing.clone()) != Some(thing)
            });
            if changed {
               save();
            }
         },
         Hook::ChannelGone => {
            if let Some(channel) = id(&json, "id")
               && let Some(gone) = STATE.with_borrow_mut(|state| state.now.groups.remove(&channel))
            {
               removed(Kind::Group, channel, Some(gone)).await;
            }
         },
         Hook::Person => {
            relationship(&json, &HashMap::new());
            save();
         },
         Hook::PersonGone => {
            let Some(who) = id(&json, "id") else {
               return;
            };
            let (friend, request) = STATE.with_borrow_mut(|state| {
               state.kinds.remove(&who);
               (state.now.friends.remove(&who), state.now.requests.remove(&who))
            });
            let kind = if friend.is_some() { Kind::Friend } else { Kind::Request };
            removed(kind, who, friend.or(request)).await;
         },
         Hook::Removing | Hook::Load => {},
      }
   }

   async fn discord_response(_tag: Hook, request: Request, status: u16, _body: &Body) {
      if (200..300).contains(&status)
         && let Some(who) = logic::own_removal(&request.path)
      {
         STATE.with_borrow_mut(|state| state.mine.insert(who));
      }
   }
}
