mod logic;

use std::cell::RefCell;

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
   host::current_user,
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
}

const ADD: u32 = 0;
const REMOVE: u32 = 1;
const STATS: u32 = 2;
const CLEAR: u32 = 3;

const KEY: &str = "counts";

#[derive(Default)]
struct State {
   counts:   Counts,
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
   description: "Counts who reacts to your messages with an emoji, and in which channels",
   version: "0.1.0",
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
      if !logic::matches(&emoji, &options.emoji) {
         return;
      }
      let (Some(me), Some(user), Some(channel), Some(message)) =
         (current_user(), id(&json, "user_id"), id(&json, "channel_id"), id(&json, "message_id"))
      else {
         return;
      };
      if user == me && !options.count_self {
         return;
      }
      let author = match id(&json, "message_author_id") {
         Some(author) => Some(author),
         None => author_of(message).await,
      };
      if author != Some(me) {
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
