mod logic;

use std::{
   cell::RefCell,
   collections::BTreeMap,
};

use logic::Counts;
use sunbird::plugin::{
   commands::{
      Argument,
      Command,
      Outcome,
      declare,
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
      sleep,
   },
   json::Value as Json,
   log::{
      Level,
      write,
   },
   storage,
   stores::{
      Cell,
      sql,
   },
   types::Place,
   ui::{
      PictureShape,
      notify,
      notify_picture,
   },
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "emojiToTrack",
      title = "Emoji to count",
      description = "Only count reactions whose emoji name holds this. Empty counts every emoji",
      default = ""
   )]
   emoji:      String,
   #[setting(
      key = "label",
      title = "Name for one reaction",
      description = "What the stats call one counted reaction",
      default = "reaction"
   )]
   label:      String,
   #[setting(
      key = "countSelf",
      title = "Count your own reactions",
      description = "Also count when you react to your own messages",
      default = false
   )]
   count_self: bool,
   #[setting(
      key = "top",
      title = "Rows in the stats",
      description = "How many people and channels /reactionstats lists",
      default = 10.0
   )]
   top:        f64,
   #[setting(
      key = "delay",
      title = "Wait before notifying (seconds)",
      description = "Reactions within this long of each other share a notification",
      default = 15.0
   )]
   delay:      f64,
   #[setting(
      key = "ignoreSelf",
      title = "Ignore your own reactions",
      description = "No notification when you react to your own message",
      default = true
   )]
   ignore_self: bool,
   #[setting(
      key = "notify",
      title = "Notify about reactions",
      description = "Show a notification when someone reacts to one of your messages",
      default = true
   )]
   notify:     bool,
}

const ADD: u32 = 0;
const REMOVE: u32 = 1;
const STATS: u32 = 2;
const CLEAR: u32 = 3;
const NOTIFY: u32 = 4;

const KEY: &str = "counts";

#[derive(Default)]
struct State {
   counts:   Counts,
   /// Who reacted with each emoji since the last notification.
   waiting:  BTreeMap<String, Vec<u64>>,
   /// Goes up with each reaction, so only the last one's wait notifies.
   run:      u64,
   watch:    Vec<Subscription>,
   commands: Vec<Command>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn id(value: &Json, key: &str) -> Option<u64> {
   let value = value.get(key)?;
   value.text().and_then(|text| text.parse().ok()).or_else(|| value.unsigned())
}

fn load() -> Counts {
   let mut counts = Counts::default();
   let Some(saved) = storage::get(KEY).and_then(|text| Json::parse(&text)) else {
      return counts;
   };
   for (key, map) in [("users", &mut counts.users), ("channels", &mut counts.channels)] {
      if let Some(found) = saved.get(key) {
         for (id, n) in found.entries() {
            if let (Ok(id), Some(n)) = (id.parse(), n.unsigned()) {
               map.insert(id, n);
            }
         }
      }
   }
   counts
}

fn save() {
   let text = STATE.with_borrow(|state| state.counts.encode());
   if let Err(err) = storage::set(KEY, &text) {
      write(Level::Warn, &format!("reaction-tracker: saving failed: {}", err.name()));
   }
}

/// A person's username and picture address, from the client's cache.
async fn person(user: u64) -> Option<(String, String)> {
   let query = "SELECT json_extract(CAST(v AS TEXT), '$.username'), \
                json_extract(CAST(v AS TEXT), '$.avatar') FROM users WHERE k = ? LIMIT 1";
   let rows = sql(query.to_owned(), vec![format!("{user:020}")]).await.ok()?;
   let mut row = rows.rows.into_iter().next()?.into_iter();
   let Cell::Text(name) = row.next()? else { return None };
   let picture = match row.next() {
      Some(Cell::Text(hash)) => {
         format!("https://cdn.discordapp.com/avatars/{user}/{hash}.png?size=128")
      }
      _ => format!("https://cdn.discordapp.com/embed/avatars/{}.png", (user >> 22) % 6),
   };
   Some((name, picture))
}

/// Who wrote message `id`, from the client's cache.
async fn author_of(id: u64) -> Option<u64> {
   let query = "SELECT CAST(v AS TEXT) FROM messages WHERE k LIKE ? LIMIT 1".to_owned();
   let rows = sql(query, vec![format!("%:{id:020}")]).await.ok()?;
   let text = match rows.rows.into_iter().next()?.into_iter().next()? {
      Cell::Text(text) => text,
      Cell::Blob(bytes) => String::from_utf8(bytes).ok()?,
      _ => return None,
   };
   self::id(&Json::parse(&text)?.get("author")?, "id")
}

struct ReactionTracker;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway],
   description: "Tells you when someone reacts to your messages, and counts who does and where",
   version: "0.2.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for ReactionTracker {
   async fn init() -> Result<(), String> {
      let watch = [(ADD, "MESSAGE_REACTION_ADD"), (REMOVE, "MESSAGE_REACTION_REMOVE")]
         .into_iter()
         .map(|(tag, event)| {
            let all = Filter { channel: None, guild: None, author: None };
            subscribe(tag, event, all)
         })
         .collect::<Result<Vec<_>, _>>()
         .map_err(|err| format!("{err:?}"))?;
      let commands = vec![
         declare(STATS, "reactionstats", "Who reacts to your messages the most", None, &[]),
         declare(CLEAR, "reactionclear", "Forget every counted reaction", None, &[]),
      ]
      .into_iter()
      .collect::<Result<Vec<_>, _>>()
      .map_err(|err| format!("{err:?}"))?;
      let counts = load();
      STATE.with_borrow_mut(|state| {
         state.counts = counts;
         state.watch = watch;
         state.commands = commands;
      });
      Ok(())
   }

   async fn gateway_event(tag: u32, payload: &Payload) {
      let json = payload.json();
      let options = Options::load();
      let emoji = json.get("emoji").and_then(|emoji| emoji.get("name")?.text());
      let emoji = emoji.unwrap_or_default();
      let counts = logic::matches(&emoji, &options.emoji);
      let tells = tag == ADD && options.notify;
      if !(counts || tells) {
         return;
      }
      let (Some(me), Some(user), Some(channel), Some(message)) =
         (current_user(), id(&json, "user_id"), id(&json, "channel_id"), id(&json, "message_id"))
      else {
         return;
      };
      let counts = counts && (user != me || options.count_self);
      let tells = tells && (user != me || !options.ignore_self);
      if !(counts || tells) {
         return;
      }
      let author = match id(&json, "message_author_id") {
         Some(author) => Some(author),
         None => author_of(message).await,
      };
      if author != Some(me) {
         return;
      }
      if tells {
         let run = STATE.with_borrow_mut(|state| {
            state.waiting.entry(emoji.to_lowercase()).or_default().push(user);
            state.run += 1;
            state.run
         });
         defer(NOTIFY, run);
      }
      if !counts {
         return;
      }
      STATE.with_borrow_mut(|state| {
         if tag == ADD {
            state.counts.add(user, channel);
         } else {
            state.counts.remove(user, channel);
         }
      });
      save();
   }

   async fn deferred(_tag: u32, run: u64) {
      let wait = Options::load().delay.clamp(0.0, 3600.0) * 1000.0;
      #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
      sleep(wait as u32).await;
      let waiting = STATE.with_borrow_mut(|state| {
         if state.run == run { std::mem::take(&mut state.waiting) } else { BTreeMap::new() }
      });
      for (emoji, users) in waiting {
         let first = match users.first() {
            Some(user) => person(*user).await,
            None => None,
         };
         let name = first.as_ref().map(|(name, _)| name.as_str());
         let body = logic::notice(&emoji, name, users.len());
         match &first {
            Some((_, picture)) => {
               notify_picture("Reaction Logger", Some(&body), false, picture, PictureShape::Circle);
            }
            None => notify("Reaction Logger", Some(&body), false),
         }
      }
   }

   async fn command_with(tag: u32, _arguments: Vec<Argument>, _place: Place) -> Outcome {
      if tag == CLEAR {
         STATE.with_borrow_mut(|state| state.counts = Counts::default());
         save();
         return Outcome::Reply("Cleared every counted reaction.".to_owned());
      }
      let options = Options::load();
      // Clamped to 1 through 25 first, so the cast keeps the value.
      let top = options.top.clamp(1.0, 25.0) as usize;
      Outcome::Reply(STATE.with_borrow(|state| logic::report(&state.counts, top, &options.label)))
   }
}
