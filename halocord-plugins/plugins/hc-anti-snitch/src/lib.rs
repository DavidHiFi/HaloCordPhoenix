//! AntiSnitch: an alarm when a watched person joins your voice or types.
//!
//! The TestCord plugin carried a built-in list of user ids. This one starts
//! with your own list from the settings, and right-clicking a person toggles
//! them on it. A watched person joining the voice channel you are in, you
//! joining theirs, or them starting to type in the chat you have open plays
//! the alarm and shows a notice.

mod logic;

use std::{
   cell::RefCell,
   collections::HashMap,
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
   json::Value,
   log::{
      Level,
      write,
   },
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
      add_menu_action,
      current_place,
      notify,
      play_sound,
      toast,
   },
};
use sunbird_sdk::Event;

const PEOPLE_KEY: &str = "people";

/// Quiet time between two alerts for the same person, in milliseconds. The
/// original alerted on every typing event; this keeps typing alerts sane.
const ALERT_QUIET_MS: u64 = 15_000;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "volume",
      title = "Alarm volume",
      description = "How loud the alarm plays, from 0 to 100",
      default = 100.0
   )]
   volume:       f64,
   #[setting(
      key = "typingAlerts",
      title = "Alert when they type",
      description = "Also alert when a watched person starts typing in the chat you have open",
      default = true
   )]
   typing:       bool,
   #[setting(
      key = "people",
      title = "People to watch",
      description = "User ids, one per line or split with commas. Right-click a person to add or remove them",
      default = "",
      multiline
   )]
   people:       String,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Ready,
   Supplemental,
   GuildCreate,
   Voice,
   VoiceBatch,
   Typing,
   MenuRow,
}

#[derive(Default)]
struct State {
   me:     Option<u64>,
   seats:  HashMap<u64, (u64, u64)>,
   last:   HashMap<u64, u64>,
   hooks:  Vec<Subscription>,
   row:    Option<Action>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn id(json: &Value, key: &str) -> Option<u64> {
   let value = json.get(key)?;
   value.text().and_then(|text| text.parse().ok()).or_else(|| value.unsigned())
}

fn stored_people() -> Vec<u64> {
   storage::get(PEOPLE_KEY).map_or_else(Vec::new, |text| {
      logic::parse_ids(text.trim().trim_start_matches('[').trim_end_matches(']'))
   })
}

fn watched(options: &Options, user: u64) -> bool {
   logic::merged(&logic::parse_ids(&options.people), &stored_people()).contains(&user)
}

/// A person's display name from the client's own store, for the notice.
async fn person_name(user: u64) -> String {
   let row = sql(
      "SELECT COALESCE(json_extract(CAST(v AS TEXT), '$.global_name'), json_extract(CAST(v AS TEXT), '$.username')) FROM users WHERE k = ? LIMIT 1".to_owned(),
      vec![format!("{user:020}")],
   )
   .await
   .ok()
   .and_then(|rows| rows.rows.into_iter().next())
   .and_then(|mut row| row.pop());
   match row {
      Some(Cell::Text(text)) if !text.is_empty() => text,
      _ => format!("User {user}"),
   }
}

/// Shows the alert for one person when the quiet time allows, with the alarm.
async fn alert(user: u64, what: &str) {
   let at = now();
   let allowed = STATE.with_borrow_mut(|state| {
      let last = state.last.get(&user).copied();
      if logic::due(last, at, ALERT_QUIET_MS) {
         state.last.insert(user, at);
         true
      } else {
         false
      }
   });
   if !allowed {
      return;
   }
   let name = person_name(user).await;
   notify("SNITCH ALERT", Some(&format!("User {user} ({name}) {what}")), false);
   let options = Options::load();
   if let Err(err) = play_sound(Some(&logic::alarm_wav()), logic::volume(options.volume)) {
      write(Level::Info, &format!("AntiSnitch: alarm did not play ({})", err.name()));
   }
}

fn seat_of(json: &Value, guild_hint: Option<u64>) -> Option<(u64, u64, u64)> {
   let user = id(json, "user_id")?;
   let guild = id(json, "guild_id").or(guild_hint)?;
   let channel = id(json, "channel_id")?;
   Some((user, guild, channel))
}

struct AntiSnitch;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway],
   tags: Hook,
   description: "Alarm and notice when a watched person joins your voice channel or types where you are",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for AntiSnitch {
   async fn init() -> Result<(), String> {
      let all = || Filter {
         channel: None,
         guild:   None,
         author:  None,
      };
      let mut hooks = Vec::new();
      for (tag, event) in [
         (Hook::Ready, Event::Ready.name()),
         (Hook::Supplemental, Event::ReadySupplemental.name()),
         (Hook::GuildCreate, Event::GuildCreate.name()),
         (Hook::Voice, Event::VoiceStateUpdate.name()),
         (Hook::VoiceBatch, Event::VoiceStateUpdateBatch.name()),
         (Hook::Typing, Event::TypingStart.name()),
      ] {
         match subscribe(tag.into(), event, all()) {
            Ok(hook) => hooks.push(hook),
            Err(err) => write(Level::Warn, &format!("AntiSnitch: no {event} hook ({})", err.name())),
         }
      }
      let row = MenuAction {
         row:         Choice { label: "Watch this person".to_owned(), icon: None, danger: false },
         priority:    0,
         conditional: true,
         children:    Vec::new(),
      };
      let placed = match add_menu_action(Hook::MenuRow.into(), MenuTarget::User, &row) {
         Ok(placed) => Some(placed),
         Err(err) => {
            write(Level::Warn, &format!("AntiSnitch: no person menu row here ({})", err.name()));
            None
         },
      };
      STATE.with_borrow_mut(|state| {
         state.hooks = hooks;
         state.me = current_user();
         state.row = placed;
      });
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, _settings: Options) {}

   async fn gateway_event(tag: Hook, payload: &Payload) {
      let json = payload.json();
      match tag {
         Hook::Ready => {
            if let Some(me) = json.get("user").and_then(|user| id(&user, "id")) {
               STATE.with_borrow_mut(|state| state.me = Some(me));
            }
            seed(&json);
         },
         Hook::Supplemental | Hook::GuildCreate => seed(&json),
         Hook::Voice => voice(&json, None).await,
         Hook::VoiceBatch => {
            for seat in json.get("voice_states").map(|list| list.items()).unwrap_or_default() {
               voice(&seat, None).await;
            }
         },
         Hook::Typing => {
            let options = Options::load();
            if !options.typing {
               return;
            }
            let (Some(user), Some(channel)) = (id(&json, "user_id"), id(&json, "channel_id")) else {
               return;
            };
            if Some(user) == current_user()
               || current_place().channel != Some(channel)
               || !watched(&options, user)
            {
               return;
            }
            alert(user, "is typing").await;
         },
         Hook::MenuRow => {},
      }
   }

   fn menu_action_visible(_tag: Hook, _target: MenuTarget, id: u64) -> bool {
      current_user().is_some_and(|me| me != id)
   }

   fn menu_children(_tag: Hook, _target: MenuTarget, id: u64) -> Vec<Choice> {
      let on = watched(&Options::load(), id);
      vec![Choice {
         label: if on {
            "Stop watching this person".to_owned()
         } else {
            "Watch this person".to_owned()
         },
         icon:  None,
         danger: false,
      }]
   }

   async fn menu_action(_tag: Hook, _child: Option<u32>, _target: MenuTarget, id: u64) {
      let options = Options::load();
      let current = stored_people();
      let was = watched(&options, id);
      let (next, added) = if was {
         (current.iter().copied().filter(|each| *each != id).collect::<Vec<u64>>(), false)
      } else {
         logic::toggled(&current, id)
      };
      let _ = storage::set(
         PEOPLE_KEY,
         &format!(
            "[{}]",
            next.iter().map(u64::to_string).collect::<Vec<_>>().join(",")
         ),
      );
      toast(if added {
         "AntiSnitch: watching this person now"
      } else {
         "AntiSnitch: no longer watching this person"
      });
   }
}

fn seed(json: &Value) {
   let guilds: Vec<Value> = json.get("guilds").map_or_else(Vec::new, |guilds| guilds.items());
   STATE.with_borrow_mut(|state| {
      if guilds.is_empty() {
         seed_guild(state, json);
      }
      for guild in &guilds {
         seed_guild(state, guild);
      }
   });
}

fn seed_guild(state: &mut State, guild: &Value) {
   let Some(guild_id) = id(guild, "id") else {
      return;
   };
   for seat in guild.get("voice_states").map(|list| list.items()).unwrap_or_default() {
      if let Some((user, _, channel)) = seat_of(&seat, Some(guild_id)) {
         state.seats.insert(user, (guild_id, channel));
      }
   }
}

/// One voice state: alert when a watched person joins the channel you are
/// in, or when you join a channel a watched person is already in.
async fn voice(json: &Value, guild_hint: Option<u64>) {
   let options = Options::load();
   if id(json, "channel_id").is_none() {
      if let Some(user) = id(json, "user_id") {
         STATE.with_borrow_mut(|state| {
            state.seats.remove(&user);
         });
      }
      return;
   }
   let Some((user, guild, channel)) = seat_of(json, guild_hint) else {
      return;
   };
   let me = current_user();
   let (before, mine) = STATE.with_borrow_mut(|state| {
      let before = state.seats.insert(user, (guild, channel));
      let mine = me.and_then(|me| state.seats.get(&me).copied());
      (before, mine)
   });
   let Some((_, my_channel)) = mine else {
      return;
   };
   if Some(user) == me {
      if before.map(|seat| seat.1) != Some(my_channel) {
         let others: Vec<u64> = STATE.with_borrow(|state| {
            state
               .seats
               .iter()
               .filter(|(other, seat)| Some(**other) != me && seat.1 == my_channel)
               .map(|(other, _)| *other)
               .collect()
         });
         for other in others {
            if watched(&options, other) {
               alert(other, "is in this voice channel").await;
            }
         }
      }
      return;
   }
   if channel == my_channel
      && before.map(|seat| seat.1) != Some(my_channel)
      && watched(&options, user)
   {
      alert(user, "joined your voice channel").await;
   }
}
