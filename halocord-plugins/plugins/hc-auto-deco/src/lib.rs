//! AutoDeco: disconnects you from voice when a picked person joins.
//!
//! Right-click a person and turn AutoDeco on for them. The next time they
//! join the voice channel you are in, you leave it, as the TestCord plugin
//! did. Your own menu row turns it back off. One person at a time, like the
//! original.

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
   host::current_user,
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
      notify,
   },
   voice,
};
use sunbird_sdk::Event;

const TARGET_KEY: &str = "targetUser";


#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "isEnabled",
      title = "Enabled inside the plugin",
      description = "Disconnect when the picked person joins your voice channel. The plugin's own switch above it turns the whole plugin on and off",
      default = true
   )]
   enabled: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Ready,
   Supplemental,
   GuildCreate,
   Voice,
   VoiceBatch,
   MenuRow,
}

#[derive(Default)]
struct State {
   me:     Option<u64>,
   seats:  HashMap<u64, (u64, u64)>,
   target: Option<u64>,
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

fn stored_target() -> Option<u64> {
   storage::get(TARGET_KEY).and_then(|text| text.parse().ok())
}

fn set_target(target: Option<u64>) {
   match target {
      Some(target) => {
         let _ = storage::set(TARGET_KEY, &target.to_string());
      },
      None => storage::delete(TARGET_KEY),
   }
   STATE.with_borrow_mut(|state| state.target = target);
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

fn seat_of(json: &Value, guild_hint: Option<u64>) -> Option<(u64, u64, u64)> {
   let user = id(json, "user_id")?;
   let guild = id(json, "guild_id").or(guild_hint)?;
   let channel = id(json, "channel_id")?;
   Some((user, guild, channel))
}

/// Updates the seats one voice state speaks for, and reports this person's
/// channel before the update, their channel now, and your channel now.
fn note(json: &Value, guild_hint: Option<u64>) -> Option<(Option<u64>, u64, Option<u64>)> {
   let (user, guild, channel) = seat_of(json, guild_hint)?;
   Some(STATE.with_borrow_mut(|state| {
      let before = state.seats.insert(user, (guild, channel));
      let mine = state.me.and_then(|me| state.seats.get(&me).map(|seat| seat.1));
      (before.map(|seat| seat.1), channel, mine)
   }))
}

/// A voice state with no channel: that person left voice.
fn note_left(json: &Value) {
   if let Some(user) = id(json, "user_id") {
      STATE.with_borrow_mut(|state| {
         state.seats.remove(&user);
      });
   }
}

struct AutoDeco;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway, voice],
   tags: Hook,
   description: "Leaves your voice channel when a picked person joins it",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
   warning: "Disconnects you from voice, without asking, when the picked person joins your channel",
)]
impl Plugin for AutoDeco {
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
      ] {
         match subscribe(tag.into(), event, all()) {
            Ok(hook) => hooks.push(hook),
            Err(err) => write(Level::Warn, &format!("AutoDeco: no {event} hook ({})", err.name())),
         }
      }
      let row = MenuAction {
         row:         Choice { label: "AutoDeco for this person".to_owned(), icon: None, danger: false },
         priority:    0,
         conditional: true,
         children:    Vec::new(),
      };
      let placed = match add_menu_action(Hook::MenuRow.into(), MenuTarget::User, &row) {
         Ok(placed) => Some(placed),
         Err(err) => {
            write(Level::Warn, &format!("AutoDeco: no person menu row here ({})", err.name()));
            None
         },
      };
      STATE.with_borrow_mut(|state| {
         state.hooks = hooks;
         state.me = current_user();
         state.target = stored_target();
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
         Hook::Voice => {
            decide(&json, None).await;
         },
         Hook::VoiceBatch => {
            for seat in json.get("voice_states").map(|list| list.items()).unwrap_or_default() {
               decide(&seat, None).await;
            }
         },
         Hook::MenuRow => {},
      }
   }

   fn menu_action_visible(_tag: Hook, _target: MenuTarget, id: u64) -> bool {
      current_user().is_some_and(|me| me != id)
   }

   fn menu_children(_tag: Hook, _target: MenuTarget, id: u64) -> Vec<Choice> {
      let on = STATE.with_borrow(|state| state.target == Some(id));
      vec![Choice {
         label: if on {
            "Turn AutoDeco off for this person".to_owned()
         } else {
            "Turn AutoDeco on for this person".to_owned()
         },
         icon:  None,
         danger: false,
      }]
   }

   async fn menu_action(_tag: Hook, _child: Option<u32>, _target: MenuTarget, id: u64) {
      let on = STATE.with_borrow(|state| state.target == Some(id));
      if on {
         set_target(None);
         notify("AutoDeco", Some("AutoDeco turned off"), false);
      } else {
         set_target(Some(id));
         let name = person_name(id).await;
         notify("AutoDeco", Some(&format!("AutoDeco on for {name}: you will leave voice when they join your channel")), false);
      }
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

async fn decide(json: &Value, guild_hint: Option<u64>) {
   if !Options::load().enabled {
      return;
   }
   let target = STATE.with_borrow(|state| state.target);
   let Some(target) = target else {
      // Still track seats, so a later turn-on starts from the truth.
      if id(json, "channel_id").is_some() {
         let _ = note(json, guild_hint);
      } else {
         note_left(json);
      }
      return;
   };
   let Some(user) = id(json, "user_id") else {
      return;
   };
   if id(json, "channel_id").is_none() {
      note_left(json);
      return;
   }
   let Some((before, now, mine)) = note(json, guild_hint) else {
      return;
   };
   if user != target {
      return;
   }
   if logic::should_disconnect(Some(now), before, mine) {
      let name = person_name(target).await;
      if let Err(err) = voice::leave().await {
         write(Level::Info, &format!("AutoDeco: could not leave voice ({})", err.name()));
         notify("AutoDeco", Some(&format!("{name} joined your voice channel, but you could not leave")), false);
         return;
      }
      notify(
         "AutoDeco",
         Some(&format!("Automatic disconnection: {name} joined your voice channel")),
         false,
      );
   }
}
