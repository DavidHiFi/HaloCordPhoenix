mod logic;

use std::{
   cell::RefCell,
   collections::VecDeque,
};

use exports::sunbird::plugin::messages_handler::Verdict;
use logic::Emoji;
use sunbird::plugin::{
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   host::defer,
   json::Value,
   messages::{
      SendHook,
      hook_send,
   },
   stores::{
      Cell,
      sql,
   },
   types::Place,
   ui::toast,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "mostPlus",
      title = "Most plus signs",
      description = "How far back a run of plus signs can reach, from 1 to 100 messages",
      default = 50.0
   )]
   most:   f64,
   #[setting(
      key = "single",
      title = "Handle a single plus",
      description = "Also react for +:emoji: with one plus, the last message. Off leaves that to Discord",
      default = true
   )]
   single: bool,
   #[setting(
      key = "toastMiss",
      title = "Say when it cannot react",
      description = "A short note when there is no message that far back or the emoji is unknown",
      default = true
   )]
   toast:  bool,
}

const SEND: u32 = 1;
const LATER: u32 = 2;
/// Plus messages waiting for their reaction, across every channel.
const MOST_WAITING: usize = 16;
const MOST_PLUS: f64 = 100.0;

struct Waiting {
   place: Place,
   back:  usize,
   emoji: Emoji,
}

#[derive(Default)]
struct State {
   _send:   Option<SendHook>,
   waiting: VecDeque<Waiting>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn say(text: &str) {
   if Options::load().toast {
      toast(text);
   }
}

fn text(cell: Option<&Cell>) -> Option<String> {
   match cell? {
      Cell::Text(text) => Some(text.clone()),
      Cell::Blob(bytes) => String::from_utf8(bytes.clone()).ok(),
      _ => None,
   }
}

/// The message `back` places from the newest in `channel`, from the client's cache.
async fn target(channel: u64, back: usize) -> Option<u64> {
   let (low, high) = logic::bounds(channel);
   let skip = back.saturating_sub(1);
   let query = format!("SELECT k FROM messages WHERE k > ? AND k < ? ORDER BY k DESC LIMIT 1 OFFSET {skip}");
   let rows = sql(query, vec![low, high]).await.ok()?;
   let key = text(rows.rows.first()?.first())?;
   logic::message_id(&key)
}

/// The id of the server emoji called `name` in `guild`.
async fn named(guild: u64, name: &str) -> Option<u64> {
   let query = "SELECT json_extract(CAST(v AS TEXT), '$.emojis') FROM guilds WHERE k = ? LIMIT 1";
   let rows = sql(query.to_owned(), vec![format!("{guild:020}")]).await.ok()?;
   let list = Value::parse(&text(rows.rows.first()?.first())?)?;
   let items = list.items();
   let items = if items.is_empty() { list.entries().into_iter().map(|(_, emoji)| emoji).collect() } else { items };
   items.iter().find_map(|emoji| {
      (emoji.get("name")?.text()? == name).then_some(())?;
      let id = emoji.get("id")?;
      id.unsigned().or_else(|| id.text()?.parse().ok())
   })
}

async fn react(waiting: Waiting) {
   let Some(channel) = waiting.place.channel else {
      return;
   };
   let emoji = match waiting.emoji {
      Emoji::Named(name) => {
         let found = match waiting.place.guild {
            Some(guild) => named(guild, &name).await,
            None => None,
         };
         let Some(id) = found else {
            say(&format!("No emoji called :{name}: here"));
            return;
         };
         Emoji::Custom { name, id }
      },
      other => other,
   };
   let Some(reaction) = logic::reaction(&emoji) else {
      return;
   };
   let Some(message) = target(channel, waiting.back).await else {
      say("No message that far back is loaded");
      return;
   };
   let write = Write {
      method: WriteMethod::Put,
      path:   format!("/channels/{channel}/messages/{message}/reactions/{reaction}/@me"),
      body:   None,
   };
   match send(write).await {
      Ok(response) if response.status < 300 => {},
      Ok(response) => say(&format!("Discord refused the reaction ({})", response.status)),
      Err(err) => say(&format!("Could not react ({})", err.name())),
   }
}

struct BetterPlusReacts;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [gateway, messages, discord_write],
   description: "The number of plus signs before an emoji picks the message to react to: +++:emoji: reacts to the third newest",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
   warning: "Adds reactions on your account in place of sending the plus message",
)]
impl Plugin for BetterPlusReacts {
   async fn init() -> Result<(), String> {
      STATE.with_borrow_mut(|state| state._send = Some(hook_send(SEND)));
      Ok(())
   }

   fn send(_tag: u32, text: String, place: Place) -> Verdict {
      let options = Options::load();
      let most = options.most.clamp(1.0, MOST_PLUS) as usize;
      let Some((back, emoji)) = logic::parse(&text, most) else {
         return Verdict::Keep;
      };
      let Some(channel) = place.channel else {
         return Verdict::Keep;
      };
      if back == 1 && !options.single {
         return Verdict::Keep;
      }
      STATE.with_borrow_mut(|state| {
         if state.waiting.len() >= MOST_WAITING {
            state.waiting.pop_front();
         }
         state.waiting.push_back(Waiting { place, back, emoji });
      });
      defer(LATER, channel);
      Verdict::Drop
   }

   async fn deferred(tag: u32, _channel: u64) {
      if tag != LATER {
         return;
      }
      while let Some(waiting) = STATE.with_borrow_mut(|state| state.waiting.pop_front()) {
         react(waiting).await;
      }
   }
}
