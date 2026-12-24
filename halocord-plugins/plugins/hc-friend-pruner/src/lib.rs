//! Friend Pruner: the friend half of TestCord's RelationshipPruner. Goes through your friends
//! one by one with a Keep or Unfriend choice, showing when you became friends and when you last
//! messaged in DMs. The server half already ships as hc-server-pruner. Mutual friend and server
//! counts from the original have no source in Phoenix, so those two lines are not shown.

mod logic;

use std::{
   cell::Cell,
   collections::HashMap,
};

use logic::{
   Answer,
   Friend,
   Tally,
};
use sunbird::plugin::{
   commands::{
      Command,
      Outcome,
      register,
   },
   discord::get,
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   host::{
      now,
      sleep,
   },
   json::Value,
   log::{
      Level,
      write,
   },
   types::Place,
   ui::{
      Choice,
      choose,
      toast,
   },
};

const TRIES: u32 = 4;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "command",
      title = "Command name",
      description = "The name you type after the slash",
      default = "prunefriends"
   )]
   name:    String,
   #[setting(
      key = "confirm",
      title = "Ask before unfriending",
      description = "Ask once more before unfriending each person. Being friends again needs a new friend request",
      default = true
   )]
   confirm: bool,
   #[setting(
      key = "lastMessage",
      title = "Show last DM message",
      description = "Look up when you last messaged each person in your DMs",
      default = true
   )]
   last:    bool,
   #[setting(
      key = "delayMs",
      title = "Wait between unfriends (ms)",
      description = "Lower is faster but hits Discord's rate limit sooner",
      default = 800.0
   )]
   delay_ms: f64,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Prune,
}

thread_local! {
   static COMMAND: Cell<Option<Command>> = const { Cell::new(None) };
   static RUNNING: Cell<bool> = const { Cell::new(false) };
}

fn choice(label: &str, danger: bool) -> Choice {
   Choice { label: label.to_owned(), icon: None, danger }
}

async fn load() -> Result<Vec<Friend>, String> {
   let reply = get("/users/@me/relationships".to_owned()).await.map_err(|err| err.name().to_owned())?;
   if reply.status != 200 {
      return Err(format!("HTTP {}", reply.status));
   }
   let body = Value::parse(&reply.body).ok_or("unreadable reply")?;
   let mut friends: Vec<Friend> = body
      .items()
      .into_iter()
      .filter(|row| row.get("type").and_then(|kind| kind.integer()) == Some(1))
      .filter_map(|row| {
         let user = row.get("user")?;
         let id = user.get("id")?.unsigned()?;
         let username = user.get("username")?.text()?;
         let name = user
            .get("global_name")
            .and_then(|name| name.text())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| username.clone());
         let since_ms = row.get("since").and_then(|since| since.text()).and_then(|stamp| logic::epoch_ms(&stamp));
         Some(Friend { id, username, name, since_ms })
      })
      .collect();
   logic::sort(&mut friends);
   Ok(friends)
}

/// Each friend's newest DM channel and its last message id: friend id to (channel, message).
async fn dm_channels() -> HashMap<u64, (u64, u64)> {
   let mut found = HashMap::new();
   let Ok(reply) = get("/users/@me/channels".to_owned()).await else {
      return found;
   };
   if reply.status != 200 {
      return found;
   }
   let Some(body) = Value::parse(&reply.body) else {
      return found;
   };
   for channel in body.items() {
      let (Some(person), Some(last)) = (
         channel.get("recipient_id").and_then(|id| id.unsigned()),
         channel.get("last_message_id").and_then(|id| id.unsigned()),
      ) else {
         continue;
      };
      if let Some(id) = channel.get("id").and_then(|id| id.unsigned()) {
         found.insert(person, (id, last));
      }
   }
   found
}

/// When the given DM message was sent, in unix milliseconds.
async fn message_time(channel: u64, message: u64) -> Option<u64> {
   let reply = get(format!("/channels/{channel}/messages/{message}")).await.ok()?;
   if reply.status != 200 {
      return None;
   }
   Value::parse(&reply.body)?.get("timestamp")?.text().and_then(|stamp| logic::epoch_ms(&stamp))
}

fn retry_after(body: &str) -> Option<f64> {
   Value::parse(body)?.get("retry_after")?.number()
}

async fn unfriend(id: u64) -> Answer {
   for _ in 0..TRIES {
      let reply = send(Write {
         method: WriteMethod::Delete,
         path:   format!("/users/@me/relationships/{id}"),
         body:   None,
      })
      .await;
      let answer = match reply {
         Ok(reply) => logic::answer(reply.status, retry_after(&reply.body)),
         Err(err) => {
            write(Level::Warn, &format!("hc-friend-pruner: {err:?}"));
            Answer::Failed
         },
      };
      match answer {
         Answer::Wait(ms) => sleep(ms).await,
         done => return done,
      }
   }
   Answer::Failed
}

/// Walks the friends one card at a time. Returns the summary.
async fn walk() -> String {
   if RUNNING.replace(true) {
      return "Friend Pruner is already open.".to_owned();
   }
   let friends = match load().await {
      Ok(friends) => friends,
      Err(err) => {
         RUNNING.set(false);
         return format!("Friend Pruner: could not load your friends ({err}). Try again soon.");
      },
   };
   let options = Options::load();
   let dms = if options.last { dm_channels().await } else { HashMap::new() };
   let total = friends.len();
   let mut tally = Tally::default();
   let mut stopped = false;
   for (at, friend) in friends.into_iter().enumerate() {
      let last = match dms.get(&friend.id) {
         Some(&(channel, message)) => message_time(channel, message).await,
         None => None,
      };
      let title = if friend.name.eq_ignore_ascii_case(&friend.username) {
         format!("@{} ({}/{total})", friend.username, at + 1)
      } else {
         format!("{}  ({}/{total})", friend.name, at + 1)
      };
      let body = logic::card(&friend, last, now());
      let buttons = vec![choice("Keep", false), choice("Unfriend", true), choice("Stop", false)];
      match choose(Some(title), Some(body), buttons).await {
         Some(0) => tally.kept += 1,
         Some(1) => {
            let sure = !options.confirm || {
               let ask = format!(
                  "Unfriend {}? You would have to send a new friend request to be friends again.",
                  friend.name
               );
               let buttons = vec![choice("Unfriend", true), choice("Keep them", false)];
               choose(Some("Unfriend this person?".to_owned()), Some(ask), buttons).await == Some(0)
            };
            if !sure {
               tally.kept += 1;
            } else {
               let wait = logic::delay(options.delay_ms);
               match unfriend(friend.id).await {
                  Answer::Unfriended => tally.unfriended.push(friend.name.clone()),
                  _ => tally.failed.push(friend.name.clone()),
               }
               if wait > 0 && at + 1 < total {
                  sleep(wait).await;
               }
            }
         },
         _ => {
            stopped = at + 1 < total;
            break;
         },
      }
   }
   RUNNING.set(false);
   if total == 0 {
      return "Friend Pruner: no friends to go through.".to_owned();
   }
   tally.summary(stopped)
}

fn place_command(name: &str) {
   let name: String = name
      .trim()
      .trim_start_matches('/')
      .chars()
      .filter(|letter| letter.is_ascii_alphanumeric() || matches!(letter, '-' | '_'))
      .collect::<String>()
      .to_ascii_lowercase();
   let name = if name.is_empty() { "prunefriends".to_owned() } else { name };
   let about = "Go through your friends one by one and pick which to unfriend";
   match register(Hook::Prune.into(), &name, about, None) {
      Ok(command) => COMMAND.set(Some(command)),
      Err(err) => toast(&format!("Friend Pruner: /{name} is unavailable ({err:?})")),
   }
}

struct FriendPruner;

#[sunbird_sdk::plugin(
   settings: Options,
   tags: Hook,
   grants: [discord_read, discord_write],
   description: "Goes through your friends one at a time, with when you became friends, to keep or unfriend",
   warning: "Unfriending can't be undone. You would have to send new friend requests.",
   version: "0.1.0",
   author: "Samwich",
   enabled: false,
)]
impl Plugin for FriendPruner {
   async fn init() -> Result<(), String> {
      place_command(&Options::load().name);
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      if matches!(key, OptionsKey::Name) {
         place_command(&options.name);
      }
   }

   async fn command(_tag: Hook, _args: String, _place: Place) -> Outcome {
      Outcome::Reply(walk().await)
   }
}
