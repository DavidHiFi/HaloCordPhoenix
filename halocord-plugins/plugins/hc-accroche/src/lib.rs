//! Hook (accroche): keeps a picked person in your voice channel, and keeps
//! you in an anchored person's channel.
//!
//! Right-click a person to hook them: when they change voice channel away
//! from yours, or you change yours while they are hooked, they are moved
//! back to your channel after the wait in the settings (your server role
//! must allow moving members). Anchor to a person and when you are moved,
//! you return to their channel after its wait. A five-second check also
//! returns you while anchoring is on.

mod logic;

use std::{
   cell::RefCell,
   collections::HashMap,
};

use exports::sunbird::plugin::gateway_send_handler::Verdict;
use sunbird::plugin::{
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   gateway_send::{
      SendHook,
      intercept,
   },
   host::{
      current_user,
      defer,
      now,
      sleep,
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
      notify,
   },
   voice,
};
use sunbird_sdk::{
   Event,
   SendOp,
};

const HOOKED_KEY: &str = "hookedUser";
const ANCHORED_KEY: &str = "anchoredUser";

const MONITOR_MS: u32 = 5_000;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "isEnabled",
      title = "Enabled inside the plugin",
      description = "Hooking and anchoring work while this is on. The plugin's own switch above it turns the whole plugin on and off",
      default = true
   )]
   enabled:             bool,
   #[setting(
      key = "showNotifications",
      title = "Show notices",
      description = "A notice when someone is brought back, leaves, or could not be moved",
      default = true
   )]
   notices:             bool,
   #[setting(
      key = "verboseLogs",
      title = "Detailed logs",
      description = "Write each step to HaloCord's console",
      default = true
   )]
   verbose:             bool,
   #[setting(
      key = "preventSelfMove",
      title = "Prevent your own move while hooked",
      description = "While you yourself are the hooked person, your own voice changes are dropped. Right-clicking cannot hook yourself, so this only matters if one is already saved",
      default = true
   )]
   prevent_self_move:   bool,
   #[setting(
      key = "autoReconnectDelay",
      title = "Wait before bringing them back (seconds)",
      description = "How long after a hooked person changes channel before they are moved back to yours",
      default = 1.0
   )]
   reconnect_delay:     f64,
   #[setting(
      key = "enableAnchor",
      title = "Anchoring",
      description = "Show the anchor row on a person's menu and return you to their channel when you are moved",
      default = true
   )]
   anchor_on:           bool,
   #[setting(
      key = "anchorDelay",
      title = "Wait before returning (seconds)",
      description = "How long after you are moved before you go back to the anchored person's channel",
      default = 2.0
   )]
   anchor_delay:        f64,
   #[setting(
      key = "anchorNotifications",
      title = "Show anchor notices",
      description = "A notice when anchoring is suspended or the return fails",
      default = true
   )]
   anchor_notices:      bool,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Ready,
   Supplemental,
   GuildCreate,
   Voice,
   VoiceBatch,
   Tick,
   MenuToggle,
   AnchorToggle,
   Send,
}

#[derive(Default)]
struct State {
   me:           Option<u64>,
   seats:        HashMap<u64, logic::Seat>,
   hooked:       Option<u64>,
   anchored:     Option<u64>,
   last_anchor:  u64,
   hooks:        Vec<Subscription>,
   rows:         Vec<Action>,
   _send:        Option<SendHook>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn id(json: &Value, key: &str) -> Option<u64> {
   let value = json.get(key)?;
   value.text().and_then(|text| text.parse().ok()).or_else(|| value.unsigned())
}

fn stored(key: &str) -> Option<u64> {
   storage::get(key).and_then(|text| text.trim().trim_matches('"').parse().ok())
}

fn store(key: &str, who: Option<u64>) {
   match who {
      Some(who) => {
         let _ = storage::set(key, &who.to_string());
      },
      None => storage::delete(key),
   }
}

fn say(options: &Options, text: &str) {
   if options.verbose {
      write(Level::Info, &format!("Hook: {text}"));
   }
}

/// A person's display name from the client's own store, for notices.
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

fn seat_of(json: &Value, guild_hint: Option<u64>) -> Option<(u64, logic::Seat)> {
   let user = id(json, "user_id")?;
   let guild = id(json, "guild_id").or(guild_hint)?;
   let channel = id(json, "channel_id")?;
   Some((user, (guild, channel)))
}

fn my_seat(state: &State) -> Option<logic::Seat> {
   state.me.and_then(|me| state.seats.get(&me).copied())
}

/// Moves `user` to `seat`'s channel over the server member endpoint.
async fn move_user(options: &Options, user: u64, seat: logic::Seat, name: &str) {
   let (guild, channel) = seat;
   let moved = send(Write {
      method: WriteMethod::Patch,
      path:   format!("/guilds/{guild}/members/{user}"),
      body:   Some(format!("{{\"channel_id\":\"{channel}\"}}")),
   })
   .await;
   match moved {
      Ok(response) if (200..300).contains(&response.status) => {
         say(options, &format!("brought {name} back to your channel"));
         if options.notices {
            notify("Hook", Some(&format!("{name} has been brought back to your voice channel")), false);
         }
      },
      Ok(response) => {
         write(Level::Warn, &format!("Hook: moving {name} was refused ({})", response.status));
         if options.notices {
            notify("Hook: could not move them", Some(&format!("Unable to bring {name} back to your channel")), false);
         }
      },
      Err(err) => {
         write(Level::Warn, &format!("Hook: moving {name} failed ({err:?})"));
         if options.notices {
            notify("Hook: could not move them", Some(&format!("Unable to bring {name} back to your channel")), false);
         }
      },
   }
}

/// Returns you to the anchored person's seat when the wait is over.
async fn return_to_anchor(options: &Options) {
   let (Some(anchor), Some(seat)) = (
      STATE.with_borrow(|state| state.anchored),
      STATE.with_borrow(|state| {
         let anchor = state.anchored?;
         logic::anchor_return(my_seat(state), state.seats.get(&anchor).copied())
      }),
   ) else {
      return;
   };
   let name = person_name(anchor).await;
   match voice::join(Some(seat.0), seat.1).await {
      Ok(()) => say(options, &format!("returned to {name}'s channel")),
      Err(err) => {
         write(Level::Warn, &format!("Hook: returning failed ({})", err.name()));
         if options.anchor_notices {
            notify("Anchor: could not return", Some(&format!("Unable to return to {name}'s channel")), false);
         }
      },
   }
}

/// One voice state: refresh seats, then the hook and anchor decisions.
async fn voice(json: &Value, guild_hint: Option<u64>) {
   let options = Options::load();
   if !options.enabled {
      return;
   }
   let me = current_user();
   let (user, before, seat_now) = if id(json, "channel_id").is_none() {
      let Some(user) = id(json, "user_id") else {
         return;
      };
      let before = STATE.with_borrow_mut(|state| state.seats.remove(&user));
      (user, before, None)
   } else {
      let Some((user, seat)) = seat_of(json, guild_hint) else {
         return;
      };
      let before = STATE.with_borrow_mut(|state| state.seats.insert(user, seat));
      (user, before, Some(seat))
   };
   let (hooked, anchored) = STATE.with_borrow(|state| (state.hooked, state.anchored));
   let mine = STATE.with_borrow(my_seat);

   if Some(user) == anchored && options.anchor_on {
      if seat_now.is_none() {
         if options.anchor_notices {
            let name = person_name(user).await;
            notify("Anchor: suspended", Some(&format!("{name} left the voice channel")), false);
         }
      } else if mine.is_some() && mine != seat_now {
         sleep(logic_ms_anchor(&options)).await;
         STATE.with_borrow_mut(|state| state.last_anchor = now());
         if STATE.with_borrow(|state| state.anchored) == anchored {
            return_to_anchor(&options).await;
         }
      }
   }

   if Some(user) == hooked {
      match seat_now {
         None => {
            if options.notices {
               let name = person_name(user).await;
               notify("Hook", Some(&format!("{name} left the voice channel")), false);
            }
         },
         Some(_) => {
            if logic::hook_move(mine, seat_now).is_some() {
               say(&options, "hooked person changed channel, bringing them back after the wait");
               sleep(logic_ms_reconnect(&options)).await;
               let again = STATE.with_borrow(|state| {
                  (
                     state.hooked,
                     my_seat(state),
                     state.hooked.and_then(|hooked| state.seats.get(&hooked).copied()),
                  )
               });
               if again.0 == hooked
                  && let Some(seat) = logic::hook_move(again.1, again.2)
               {
                  let name = person_name(user).await;
                  move_user(&options, user, seat, &name).await;
               }
            }
         },
      }
   }

   if Some(user) == me
      && let Some(hooked_id) = hooked
      && before != seat_now
   {
      let theirs = STATE.with_borrow(|state| state.seats.get(&hooked_id).copied());
      if logic::hook_move(seat_now, theirs).is_some() {
         say(&options, "you changed channel, bringing the hooked person with you after the wait");
         sleep(logic_ms_reconnect(&options)).await;
         let again = STATE.with_borrow(|state| {
            (
               state.hooked,
               my_seat(state),
               state.hooked.and_then(|hooked| state.seats.get(&hooked).copied()),
            )
         });
         if again.0 == hooked
            && let Some(seat) = logic::hook_move(again.1, again.2)
         {
            let name = person_name(hooked_id).await;
            move_user(&options, hooked_id, seat, &name).await;
         }
      }
   }
}

fn logic_ms_reconnect(options: &Options) -> u32 {
   logic::reconnect_ms(options.reconnect_delay)
}

fn logic_ms_anchor(options: &Options) -> u32 {
   logic::anchor_ms(options.anchor_delay)
}

async fn tick() {
   let options = Options::load();
   if !options.enabled || !options.anchor_on {
      return;
   }
   let (anchored, last) = STATE.with_borrow(|state| (state.anchored, state.last_anchor));
   if anchored.is_none() {
      return;
   }
   if now().saturating_sub(last) < u64::from(logic_ms_anchor(&options)) {
      return;
   }
   STATE.with_borrow_mut(|state| state.last_anchor = now());
   return_to_anchor(&options).await;
}

struct Accroche;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway, gateway_send, voice, discord_write],
   tags: Hook,
   description: "Hooks a person into your voice channel and anchors you to a person's channel",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
   warning: "Moves people in voice channels and moves you, on your account, without asking",
)]
impl Plugin for Accroche {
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
            Err(err) => write(Level::Warn, &format!("Hook: no {event} hook ({})", err.name())),
         }
      }
      let send = match intercept(Hook::Send.into(), SendOp::VoiceStateUpdate.op()) {
         Ok(send) => Some(send),
         Err(err) => {
            write(Level::Warn, &format!("Hook: no voice-send hook ({err:?})"));
            None
         },
      };
      let mut rows = Vec::new();
      for (tag, label) in [(Hook::MenuToggle, "Hook this person"), (Hook::AnchorToggle, "Anchor to this person")] {
         let row = MenuAction {
            row:         Choice { label: label.to_owned(), icon: None, danger: false },
            priority:    0,
            conditional: true,
            children:    Vec::new(),
         };
         match add_menu_action(tag.into(), MenuTarget::User, &row) {
            Ok(placed) => rows.push(placed),
            Err(err) => write(Level::Warn, &format!("Hook: no person menu row here ({})", err.name())),
         }
      }
      STATE.with_borrow_mut(|state| {
         state.hooks = hooks;
         state.rows = rows;
         state._send = send;
         state.me = current_user();
         state.hooked = stored(HOOKED_KEY);
         state.anchored = stored(ANCHORED_KEY);
      });
      defer(Hook::Tick.into(), 0);
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, _settings: Options) {}

   fn gateway_send(_tag: Hook, op: u32, _d: String) -> Verdict {
      if op == SendOp::VoiceStateUpdate.op()
         && Options::load().prevent_self_move
         && STATE.with_borrow(|state| state.hooked.is_some() && state.hooked == state.me)
      {
         return Verdict::Drop;
      }
      Verdict::Keep
   }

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
         Hook::Tick | Hook::MenuToggle | Hook::AnchorToggle | Hook::Send => {},
      }
   }

   async fn deferred(tag: Hook, _id: u64) {
      if tag == Hook::Tick {
         loop {
            sleep(MONITOR_MS).await;
            tick().await;
         }
      }
   }

   fn menu_action_visible(tag: Hook, _target: MenuTarget, id: u64) -> bool {
      if current_user().is_some_and(|me| me == id) {
         return false;
      }
      match tag {
         Hook::MenuToggle => true,
         Hook::AnchorToggle => Options::load().anchor_on,
         _ => false,
      }
   }

   fn menu_children(tag: Hook, _target: MenuTarget, id: u64) -> Vec<Choice> {
      let on = STATE.with_borrow(|state| match tag {
         Hook::MenuToggle => state.hooked == Some(id),
         Hook::AnchorToggle => state.anchored == Some(id),
         _ => false,
      });
      let label = match (tag, on) {
         (Hook::MenuToggle, true) => "Unhook this person",
         (Hook::MenuToggle, false) => "Hook this person",
         (Hook::AnchorToggle, true) => "Unanchor from this person",
         (Hook::AnchorToggle, false) => "Anchor to this person",
         _ => return Vec::new(),
      };
      vec![Choice { label: label.to_owned(), icon: None, danger: false }]
   }

   async fn menu_action(tag: Hook, _child: Option<u32>, _target: MenuTarget, id: u64) {
      let options = Options::load();
      let name = person_name(id).await;
      match tag {
         Hook::MenuToggle => {
            let on = STATE.with_borrow(|state| state.hooked == Some(id));
            let next = if on { None } else { Some(id) };
            store(HOOKED_KEY, next);
            STATE.with_borrow_mut(|state| state.hooked = next);
            if options.notices {
               let body = if on {
                  format!("{name} unhooked")
               } else {
                  format!("{name} hooked: they will be brought back to your channel if they leave it")
               };
               notify("Hook", Some(&body), false);
            }
         },
         Hook::AnchorToggle => {
            let on = STATE.with_borrow(|state| state.anchored == Some(id));
            let next = if on { None } else { Some(id) };
            store(ANCHORED_KEY, next);
            STATE.with_borrow_mut(|state| {
               state.anchored = next;
               state.last_anchor = 0;
            });
            if options.anchor_notices {
               let body = if on {
                  format!("Unanchored from {name}")
               } else {
                  format!("Anchored to {name}: you will return to their channel if you are moved")
               };
               notify("Anchor", Some(&body), false);
            }
         },
         _ => {},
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
      if let Some((user, seat)) = seat_of(&seat, Some(guild_id)) {
         state.seats.insert(user, seat);
      }
   }
}
