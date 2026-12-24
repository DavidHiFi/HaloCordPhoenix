mod logic;

use std::{
   cell::RefCell,
   collections::{
      HashMap,
      HashSet,
   },
};

use logic::{
   Answer,
   Poll,
   Shown,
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
      defer,
   },
   json::Value,
   stores::{
      Cell,
      sql,
   },
   ui::{
      Decorator,
      Piece,
      Rendered,
      decorate,
   },
};
use sunbird_sdk::{
   Decoration,
   Event,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(key = "showPercent", title = "Show percentages", description = "Each answer's share of the votes", default = true)]
   percent: bool,
   #[setting(key = "showCount", title = "Show vote counts", description = "How many votes each answer has", default = true)]
   count:   bool,
   #[setting(key = "showBars", title = "Show bars", description = "A small bar for each answer's share", default = false)]
   bars:    bool,
   #[setting(key = "barWidth", title = "Bar width", description = "How many blocks wide each bar is, from 4 to 30", default = 10.0)]
   width:   f64,
   #[setting(
      key = "always",
      title = "Keep showing after voting",
      description = "Stay under the poll after you vote or it ends, when Discord shows its own results too",
      default = false
   )]
   always:  bool,
}

impl Options {
   fn shown(&self) -> Shown {
      Shown {
         percent: self.percent,
         count:   self.count,
         bars:    self.bars,
         width:   self.width.clamp(4.0, 30.0) as usize,
         always:  self.always,
      }
   }
}

const LINE: u32 = 1;
const CREATE: u32 = 2;
const UPDATE: u32 = 3;
const VOTE_ADD: u32 = 4;
const VOTE_REMOVE: u32 = 5;
/// Keeps memory flat in long sessions; dropped polls are read again from the cache when shown.
const MOST_POLLS: usize = 2000;

#[derive(Default)]
struct State {
   line:    Option<Decorator>,
   _events: Vec<Subscription>,
   /// Each message seen, with its poll or none when it has none.
   polls:   HashMap<u64, Option<Poll>>,
   asked:   HashSet<u64>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn id(value: &Value) -> Option<u64> {
   value.unsigned().or_else(|| value.text()?.parse().ok())
}

/// The poll in a message's JSON, or none when it has none.
fn read(message: &Value) -> Option<Poll> {
   let poll = message.get("poll")?;
   let results = poll.get("results");
   let counts: Vec<(u64, u64, bool)> = results
      .as_ref()
      .and_then(|results| results.get("answer_counts"))
      .map(|list| list.items())
      .unwrap_or_default()
      .iter()
      .filter_map(|entry| {
         Some((
            id(&entry.get("id")?)?,
            entry.get("count").and_then(|count| count.unsigned()).unwrap_or(0),
            entry.get("me_voted").and_then(|mine| mine.boolean()).unwrap_or(false),
         ))
      })
      .collect();
   let answers = poll
      .get("answers")
      .map(|list| list.items())
      .unwrap_or_default()
      .iter()
      .filter_map(|answer| {
         let answer_id = id(&answer.get("answer_id")?)?;
         let media = answer.get("poll_media");
         let text = media.as_ref().and_then(|media| media.get("text")).and_then(|text| text.text());
         let emoji = media.as_ref().and_then(|media| media.get("emoji")).and_then(|emoji| emoji.get("name")).and_then(|name| name.text());
         let (count, mine) =
            counts.iter().find(|(found, ..)| *found == answer_id).map_or((0, false), |(_, count, mine)| (*count, *mine));
         Some(Answer { id: answer_id, text: text.or(emoji).unwrap_or_default(), count, mine })
      })
      .collect();
   let finalized = results.and_then(|results| results.get("is_finalized")).and_then(|done| done.boolean()).unwrap_or(false);
   Some(Poll { answers, finalized })
}

fn remember(message: u64, poll: Option<Poll>) {
   STATE.with_borrow_mut(|state| {
      if state.polls.len() >= MOST_POLLS && !state.polls.contains_key(&message) {
         state.polls.clear();
         state.asked.clear();
      }
      state.polls.insert(message, poll);
   });
}

fn redraw(message: Option<u64>) {
   STATE.with_borrow(|state| {
      if let Some(line) = &state.line {
         line.invalidate(message);
      }
   });
}

/// Message `message` from the client's cache.
async fn cached(message: u64) -> Option<Value> {
   let query = "SELECT CAST(v AS TEXT) FROM messages WHERE k LIKE ? LIMIT 1".to_owned();
   let rows = sql(query, vec![format!("%:{message:020}")]).await.ok()?;
   match rows.rows.into_iter().next()?.into_iter().next()? {
      Cell::Text(text) => Value::parse(&text),
      Cell::Blob(bytes) => Value::parse(&String::from_utf8(bytes).ok()?),
      _ => None,
   }
}

struct BetterPollDetails;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [gateway],
   description: "Shows each poll answer's votes and share before you vote, while you can still vote",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for BetterPollDetails {
   async fn init() -> Result<(), String> {
      let all = Filter { channel: None, guild: None, author: None };
      let mut events = vec![
         subscribe(CREATE, Event::MessageCreate.name(), all).map_err(|err| format!("{err:?}"))?,
         subscribe(UPDATE, Event::MessageUpdate.name(), all).map_err(|err| format!("{err:?}"))?,
      ];
      // Live counts need the vote events; a build without them still shows the counts on load.
      events.extend(subscribe(VOTE_ADD, "MESSAGE_POLL_VOTE_ADD", all).ok());
      events.extend(subscribe(VOTE_REMOVE, "MESSAGE_POLL_VOTE_REMOVE", all).ok());
      let line = decorate(LINE, Decoration::MessageContentMarkup.name(), 0).map_err(|err| err.name().to_owned())?;
      STATE.with_borrow_mut(|state| {
         state._events = events;
         state.line = Some(line);
      });
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, _settings: Options) {
      redraw(None);
   }

   async fn gateway_event(tag: u32, payload: &Payload) {
      let json = payload.json();
      match tag {
         CREATE | UPDATE => {
            let Some(message) = payload.id() else {
               return;
            };
            // An update without the poll keeps the counts already known.
            if let Some(poll) = read(&json) {
               remember(message, Some(poll));
               redraw(Some(message));
            } else if tag == CREATE {
               remember(message, None);
            }
         },
         VOTE_ADD | VOTE_REMOVE => {
            let field = |key: &str| json.get(key).as_ref().and_then(id);
            let (Some(message), Some(answer)) = (field("message_id"), field("answer_id")) else {
               return;
            };
            let mine = field("user_id").is_some_and(|user| Some(user) == current_user());
            let known = STATE.with_borrow_mut(|state| {
               let Some(Some(poll)) = state.polls.get_mut(&message) else {
                  return false;
               };
               poll.vote(answer, tag == VOTE_ADD, mine);
               true
            });
            if known {
               redraw(Some(message));
            }
         },
         _ => {},
      }
   }

   fn render(_tag: u32, message: u64) -> Option<Rendered> {
      let poll = STATE.with_borrow_mut(|state| {
         match state.polls.get(&message) {
            Some(poll) => poll.clone(),
            None => {
               if state.asked.insert(message) {
                  defer(LINE, message);
               }
               None
            },
         }
      })?;
      let text = logic::lines(&poll, Options::load().shown())?;
      Some(Rendered { pieces: vec![Piece { text, color: None, icons: Vec::new() }], tint: None })
   }

   async fn deferred(_tag: u32, message: u64) {
      let poll = cached(message).await.and_then(|json| read(&json));
      let found = poll.is_some();
      remember(message, poll);
      STATE.with_borrow_mut(|state| state.asked.remove(&message));
      if found {
         redraw(Some(message));
      }
   }
}
