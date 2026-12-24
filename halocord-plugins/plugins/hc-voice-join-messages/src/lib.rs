mod logic;
mod tracker;

use std::{
   cell::RefCell,
   collections::{
      HashMap,
      HashSet,
   },
};

use hcs_logic::local::{
   self,
   Author,
   Local,
};
use sunbird::plugin::{
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::{
      current_user,
      now,
   },
   json::{
      Kind,
      Value,
   },
   rewrite::enqueue,
};
use sunbird_sdk::Event;
use tracker::{
   EVENTS,
   Moved,
   Tracker,
   id,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "friendDirectMessages",
      title = "Messages in friends' DMs",
      description = "Get a message in a friend's DM when they join a voice channel",
      default = true
   )]
   direct:  bool,
   #[setting(
      key = "friendDirectMessagesShowMembers",
      title = "Name who else is there",
      description = "List the other people already in the voice channel",
      default = true
   )]
   members: bool,
   #[setting(
      key = "friendDirectMessagesShowMemberCount",
      title = "Count who else is there",
      description = "Say how many other people are in the voice channel",
      default = false
   )]
   count:   bool,
   #[setting(
      key = "friendDirectMessagesSelf",
      title = "Even when you are there",
      description = "Still get the message when your friend joins the channel you are in",
      default = false
   )]
   self_in: bool,
   #[setting(
      key = "friendDirectMessagesSilent",
      title = "Silent",
      description = "Add join messages without a ping",
      default = false
   )]
   silent:  bool,
   #[setting(
      key = "allowedFriends",
      title = "Only these friends",
      description = "Comma or space separated user IDs. Empty means every friend",
      default = ""
   )]
   allow:   String,
   #[setting(
      key = "ignoredFriends",
      title = "Never these friends",
      description = "Comma or space separated user IDs to leave out",
      default = ""
   )]
   ignore:  String,
   #[setting(
      key = "ignoreBlockedUsers",
      title = "Ignore blocked users",
      description = "No messages about people you have blocked",
      default = true
   )]
   blocked: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Ready,
   Supplemental,
   Guild,
   GuildGone,
   Voice,
   Passive,
   ChannelNew,
   ChannelChanged,
   ChannelGone,
   Friend,
   FriendChanged,
   FriendGone,
}

const READS: [Hook; 9] = [
   Hook::Ready,
   Hook::Supplemental,
   Hook::Guild,
   Hook::GuildGone,
   Hook::Voice,
   Hook::Passive,
   Hook::ChannelNew,
   Hook::ChannelChanged,
   Hook::ChannelGone,
];

/// Relationship types Discord sends.
const FRIEND: u64 = 1;
const BLOCKED: u64 = 2;

#[derive(Clone)]
struct Person {
   username:    String,
   global_name: Option<String>,
   avatar:      Option<String>,
}

#[derive(Default)]
struct State {
   tracker:  Tracker,
   friends:  HashSet<u64>,
   blocked:  HashSet<u64>,
   /// Friend to their DM channel.
   dms:      HashMap<u64, u64>,
   /// Friends only, so this stays as small as the friends list.
   people:   HashMap<u64, Person>,
   sequence: u64,
   hooks:    Vec<Subscription>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

fn text(json: &Value, key: &str) -> Option<String> {
   json.get(key).and_then(|value| value.text())
}

fn person(user: &Value) -> Option<(u64, Person)> {
   Some((id(user, "id")?, Person {
      username:    text(user, "username")?,
      global_name: text(user, "global_name"),
      avatar:      text(user, "avatar"),
   }))
}

fn items(json: &Value, key: &str) -> Vec<Value> {
   json
      .get(key)
      .filter(|list| list.kind() == Kind::Array)
      .map(|list| list.items())
      .unwrap_or_default()
}

impl State {
   fn relationship(&mut self, row: &Value, users: &HashMap<u64, Person>) {
      let Some(user) = id(row, "id").or_else(|| id(row, "user_id")) else {
         return;
      };
      let kind = row
         .get("type")
         .and_then(|kind| kind.unsigned())
         .unwrap_or(0);
      self.forget(user);
      match kind {
         FRIEND => {
            self.friends.insert(user);
            let known = row
               .get("user")
               .and_then(|user| person(&user))
               .map(|(_, person)| person);
            if let Some(person) = known.or_else(|| users.get(&user).cloned()) {
               self.people.insert(user, person);
            }
         },
         BLOCKED => {
            self.blocked.insert(user);
         },
         _ => {},
      }
   }

   fn forget(&mut self, user: u64) {
      self.friends.remove(&user);
      self.blocked.remove(&user);
      self.people.remove(&user);
   }

   /// A DM channel, as READY's `private_channels` or CHANNEL_CREATE sends it.
   fn dm(&mut self, channel: &Value) {
      if channel.get("type").and_then(|kind| kind.unsigned()) != Some(1) {
         return;
      }
      let Some(channel_id) = id(channel, "id") else {
         return;
      };
      let mut recipients: Vec<u64> = items(channel, "recipient_ids")
         .iter()
         .filter_map(|user| {
            user
               .text()
               .and_then(|text| text.parse().ok())
               .or_else(|| user.unsigned())
         })
         .collect();
      recipients.extend(
         items(channel, "recipients")
            .iter()
            .filter_map(|user| id(user, "id")),
      );
      if let [user] = recipients.as_slice() {
         self.dms.insert(*user, channel_id);
      }
   }

   fn ready(&mut self, json: &Value) {
      self.friends.clear();
      self.blocked.clear();
      self.dms.clear();
      self.people.clear();
      let users: HashMap<u64, Person> = items(json, "users").iter().filter_map(person).collect();
      for row in items(json, "relationships") {
         self.relationship(&row, &users);
      }
      for channel in items(json, "private_channels") {
         self.dm(&channel);
      }
   }
}

/// Adds the join message for `moved` to the friend's DM, if the settings want
/// one.
fn announce(state: &mut State, moved: &Moved, me: Option<u64>, options: &Options) {
   let (Some(new), None) = (moved.new, moved.old) else {
      return;
   };
   if !options.direct
      || Some(moved.user) == me
      || (options.blocked && state.blocked.contains(&moved.user))
      || !state.friends.contains(&moved.user)
      || !logic::allowed(
         moved.user,
         &logic::ids(&options.allow),
         &logic::ids(&options.ignore),
      )
   {
      return;
   }
   // Only channels this client was sent can be seen, which stands in for the
   // view permission.
   if !state.tracker.rooms.contains_key(&new.channel) && moved.guild != 0 {
      return;
   }
   let here = me
      .and_then(|me| state.tracker.seats.find(me))
      .is_some_and(|(_, seat)| seat.channel == new.channel);
   if here && !options.self_in {
      return;
   }
   let (Some(&dm), Some(person)) = (state.dms.get(&moved.user), state.people.get(&moved.user))
   else {
      return;
   };
   let others: Vec<u64> = state
      .tracker
      .seats
      .users(new.channel)
      .into_iter()
      .filter(|&user| user != moved.user)
      .collect();
   let content = logic::text(new.channel, &others, logic::Shown {
      members: options.members,
      count:   options.count,
   });
   let at = now();
   state.sequence = state.sequence.wrapping_add(1);
   let flags = local::EPHEMERAL | if options.silent { local::SILENT } else { 0 };
   let json = local::message_create(&Local {
      id: local::snowflake(at, state.sequence),
      channel: dm,
      guild: None,
      author: Author {
         id:          moved.user,
         username:    &person.username,
         global_name: person.global_name.as_deref(),
         avatar:      person.avatar.as_deref(),
         bot:         false,
      },
      content: &content,
      flags,
      now_ms: at,
      reply_to: None,
   });
   let _ = enqueue(Event::MessageCreate.name(), &json);
}

struct VoiceJoinMessages;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   tags: Hook,
   grants: [gateway, rewrite],
   description: "Adds a message only you can see to a friend's DM when they join a voice channel",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for VoiceJoinMessages {
   async fn init() -> Result<(), String> {
      let all = || {
         Filter {
            channel: None,
            guild:   None,
            author:  None,
         }
      };
      let gateway = |err: sunbird::plugin::gateway::GatewayError| err.name().to_owned();
      let mut hooks = Vec::with_capacity(EVENTS.len() + 3);
      for (hook, event) in READS.into_iter().zip(EVENTS) {
         hooks.push(subscribe(hook.into(), event, all()).map_err(gateway)?);
      }
      for (hook, event) in [
         (Hook::Friend, Event::RelationshipAdd.name()),
         (Hook::FriendChanged, Event::RelationshipUpdate.name()),
         (Hook::FriendGone, Event::RelationshipRemove.name()),
      ] {
         hooks.push(subscribe(hook.into(), event, all()).map_err(gateway)?);
      }
      STATE.with_borrow_mut(|state| state.hooks = hooks);
      Ok(())
   }

   async fn gateway_event(tag: Hook, payload: &Payload) {
      let json = payload.json();
      let options = Options::load();
      let me = current_user();
      STATE.with_borrow_mut(|state| {
         match tag {
            Hook::Friend | Hook::FriendChanged => state.relationship(&json, &HashMap::new()),
            Hook::FriendGone => {
               if let Some(user) = id(&json, "id") {
                  state.forget(user);
               }
            },
            _ => {
               let Some(index) = READS.iter().position(|&read| read == tag) else {
                  return;
               };
               if tag == Hook::Ready {
                  state.ready(&json);
               }
               if tag == Hook::ChannelNew {
                  state.dm(&json);
               }
               for moved in state.tracker.read(index, &json) {
                  announce(state, &moved, me, &options);
               }
            },
         }
      });
   }
}
