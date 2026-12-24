//! Show Timeout Duration: how much longer someone's timeout lasts, by their name in chat. A port
//! of Vencord's ShowTimeoutDuration, and a lighter one than Sunbird's own: it reads the author of
//! a message from what Discord drew instead of searching the whole message cache, and redraws only
//! the messages on screen that show a timeout, only when the words change.
//!
//! What plugins draw by a name has no hover tip, so the original's "In the Tooltip" style shows
//! the icon alone.

mod logic;

use std::{
   cell::RefCell,
   collections::{
      HashMap,
      HashSet,
   },
};

use sunbird::plugin::{
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::{
      defer,
      now,
      sleep,
   },
   json::Value,
   stores::{
      Cell,
      drawn_message,
      sql,
   },
   ui::{
      Decorator,
      Glyph,
      GlyphArt,
      Piece,
      Rendered,
      decorate,
   },
};
use sunbird_sdk::Decoration;

/// Where the time goes.
#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Style {
   #[choice(value = "tooltip", label = "In the Tooltip")]
   Tooltip,
   #[choice(value = "ssalggnikool", label = "Next to the timeout icon")]
   Inline,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "displayStyle",
      title = "Display Style",
      description = "How to display the timeout duration. Plugins have no hover tips yet, so In the Tooltip shows the icon alone",
      default = Style::Inline
   )]
   style: Style,
}

const RED: u32 = 0xFFED_4245;
const CLOCK: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill-rule="evenodd" d="M12 2a10 10 0 1 0 0 20a10 10 0 1 0 0-20zm-1 5h2v5.4l3.6 2.1l-1 1.7L11 13.6z"/></svg>"#;
/// The most people looked up and remembered at once.
const MOST_PEOPLE: usize = 4096;

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Icon,
   Words,
   Member,
   Members,
   Tick,
   Read,
}

/// Someone in a server: `(server, person)`.
type Seat = (u64, u64);

#[derive(Default)]
struct State {
   style:   Option<Style>,
   /// When each timeout ends, in Unix milliseconds.
   ends:    HashMap<Seat, u64>,
   /// Everyone looked up already.
   asked:   HashSet<Seat>,
   /// Who to look up next.
   queue:   Vec<Seat>,
   /// Messages that drew their time since the last redraw, with the time's end.
   drawn:   HashMap<u64, u64>,
   ticking: bool,
   hooks:   Vec<Subscription>,
   places:  Vec<Decorator>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn id(json: &Value, key: &str) -> Option<u64> {
   json.get(key)?.text()?.parse().ok()
}

fn redraw(id: Option<u64>) {
   STATE.with_borrow(|state| {
      for place in &state.places {
         place.invalidate(id);
      }
   });
}

/// Keeps when `seat`'s timeout ends, from their member entry. Whether it changed.
fn remember(seat: Seat, member: &Value) -> bool {
   let end = member
      .get("communication_disabled_until")
      .and_then(|until| until.text())
      .and_then(|until| logic::unix_ms(&until))
      .filter(|end| *end > now());
   STATE.with_borrow_mut(|state| {
      let before = match end {
         Some(end) => state.ends.insert(seat, end),
         None => state.ends.remove(&seat),
      };
      before != end
   })
}

/// Looks up everyone waiting in Discord's own member cache.
async fn read() {
   let mut found = false;
   for seat in STATE.with_borrow_mut(|state| std::mem::take(&mut state.queue)) {
      let query = "SELECT CAST(v AS TEXT) FROM members WHERE k = ? LIMIT 1";
      let rows = sql(query.to_owned(), vec![format!("{:020}:{:020}", seat.0, seat.1)]).await;
      let cell = rows.ok().and_then(|rows| rows.rows.into_iter().next()?.into_iter().next());
      let text = match cell {
         Some(Cell::Text(text)) => Some(text),
         Some(Cell::Blob(bytes)) => String::from_utf8(bytes).ok(),
         _ => None,
      };
      if let Some(member) = text.and_then(|text| Value::parse(&text)) {
         found |= remember(seat, &member);
      }
   }
   if found {
      redraw(None);
   }
}

/// Redraws the messages that show a time once their words change. Ends with nothing on screen:
/// only a message drawn again comes back to the list.
async fn tick() {
   loop {
      let at = now();
      let wait = STATE.with_borrow_mut(|state| {
         let wait = state.drawn.values().map(|end| logic::step(end.saturating_sub(at))).min();
         state.ticking = wait.is_some();
         wait
      });
      let Some(wait) = wait else {
         return;
      };
      sleep(u32::try_from(wait).unwrap_or(60_000)).await;
      let drawn = STATE.with_borrow_mut(|state| std::mem::take(&mut state.drawn));
      for id in drawn.into_keys() {
         redraw(Some(id));
      }
      // Time for Discord to draw them again.
      sleep(250).await;
   }
}

/// When the timeout of message `id`'s author ends.
fn end_of(id: u64) -> Option<u64> {
   let message = drawn_message(id)?;
   let seat = (message.guild?, message.author?);
   let at = now();
   let (end, ask) = STATE.with_borrow_mut(|state| {
      if state.asked.len() >= MOST_PEOPLE {
         state.asked.clear();
      }
      let ask = state.asked.insert(seat);
      if ask {
         state.queue.push(seat);
      }
      (state.ends.get(&seat).copied().filter(|end| *end > at), ask)
   });
   if ask {
      defer(Hook::Read.into(), 0);
   }
   end
}

struct ShowTimeoutDuration;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   tags: Hook,
   grants: [gateway],
   description: "Shows how much longer a user's timeout will last, next to the timeout icon by their name",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for ShowTimeoutDuration {
   async fn init() -> Result<(), String> {
      let mut hooks = Vec::new();
      for (hook, event) in [(Hook::Member, "GUILD_MEMBER_UPDATE"), (Hook::Members, "GUILD_MEMBERS_CHUNK")] {
         let all = Filter { channel: None, guild: None, author: None };
         hooks.push(subscribe(hook.into(), event, all).map_err(|err| err.name().to_owned())?);
      }
      let mut places = Vec::new();
      // A place draws either its icon or its words, so each has its own.
      for (hook, priority) in [(Hook::Icon, 0), (Hook::Words, 1)] {
         let place = decorate(hook.into(), Decoration::MessageHeader.name(), priority);
         places.push(place.map_err(|err| err.name().to_owned())?);
      }
      STATE.with_borrow_mut(|state| {
         state.style = Some(Options::load().style);
         state.hooks = hooks;
         state.places = places;
      });
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, options: Options) {
      STATE.with_borrow_mut(|state| state.style = Some(options.style));
      redraw(None);
   }

   async fn gateway_event(tag: Hook, payload: &Payload) {
      let json = payload.json();
      let Some(guild) = id(&json, "guild_id") else {
         return;
      };
      let person = |member: &Value| member.get("user").and_then(|user| id(&user, "id"));
      match tag {
         Hook::Member => {
            if let Some(user) = person(&json)
               && remember((guild, user), &json)
            {
               redraw(None);
            }
         },
         // Members Discord had not loaded yet when their messages drew.
         Hook::Members => {
            let asked = STATE.with_borrow(|state| state.asked.iter().any(|(of, _)| *of == guild));
            if !asked {
               return;
            }
            let mut changed = false;
            for member in json.get("members").map(|members| members.items()).unwrap_or_default() {
               if let Some(user) = person(&member)
                  && STATE.with_borrow(|state| state.asked.contains(&(guild, user)))
               {
                  changed |= remember((guild, user), &member);
               }
            }
            if changed {
               redraw(None);
            }
         },
         _ => {},
      }
   }

   fn render(tag: Hook, id: u64) -> Option<Rendered> {
      let end = end_of(id)?;
      let piece = if tag == Hook::Icon {
         Piece {
            text:  String::new(),
            color: Some(RED),
            icons: vec![Glyph { art: GlyphArt::Svg(CLOCK.to_owned()), color: Some(RED), uri: None }],
         }
      } else {
         let start = STATE.with_borrow_mut(|state| {
            if state.style == Some(Style::Tooltip) {
               return None;
            }
            state.drawn.insert(id, end);
            Some(!std::mem::replace(&mut state.ticking, true))
         })?;
         if start {
            defer(Hook::Tick.into(), 0);
         }
         Piece {
            text:  format!("{} timeout remaining", logic::left(end.saturating_sub(now()))),
            color: Some(RED),
            icons: Vec::new(),
         }
      };
      Some(Rendered { pieces: vec![piece], tint: None })
   }

   async fn deferred(tag: Hook, _id: u64) {
      match tag {
         Hook::Read => read().await,
         Hook::Tick => tick().await,
         _ => {},
      }
   }
}
