//! Leash (TestCord's laisse plugin): hook one person so Discord moves them to
//! your voice channel whenever you change channels.
//!
//! Moving someone needs Discord's move-members permission in that server, and
//! the move only happens while they are in a voice channel themselves, as in the
//! original. It starts switched off because it moves other people.

#[path = "../../shared/cache.rs"]
mod cache;
mod logic;

use std::cell::RefCell;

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
   host::current_user,
   json::Value,
   log::{
      Level,
      write,
   },
   ui::{
      Action,
      Choice,
      MenuAction,
      MenuTarget,
      add_menu_action,
      notify,
   },
};
use sunbird_sdk::Event;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "isEnabled",
      title = "Leash on",
      description = "Move the leashed person when you change voice channel",
      default = true
   )]
   on:       bool,
   #[setting(
      key = "onlyWhenInVoice",
      title = "Only while you are in voice",
      description = "Do nothing at all when you are not in a voice channel yourself",
      default = true
   )]
   in_voice: bool,
   #[setting(
      key = "showNotifications",
      title = "Say when they move",
      description = "Show a short note each time the person is moved, or fails to move",
      default = true
   )]
   notes:    bool,
}

const FAILED: &str = "Unable to move user (insufficient permissions)";

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Leash,
   Unleash,
   Voice,
}

#[derive(Default)]
struct State {
   hooks:        Vec<Subscription>,
   rows:         Vec<Action>,
   me:           Option<u64>,
   leashed:      Option<u64>,
   leashed_seat: Option<u64>,
   my_seat:      Option<u64>,
   my_guild:     Option<u64>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

fn id(json: &Value, key: &str) -> Option<u64> {
   let value = json.get(key)?;
   value.unsigned().or_else(|| value.text()?.parse().ok())
}

fn say(options: &Options, title: &str, body: &str) {
   if options.notes {
      notify(title, Some(body), false);
   }
}

/// Moves the leashed person to `channel` in `guild`, and says how it went.
async fn move_user(guild: Option<u64>, user: u64, channel: u64, options: &Options) {
   let Some(guild) = guild else {
      return;
   };
   let name = cache::username(user).await;
   say(options, "Leash", &format!("Attempting to move {name} to your voice channel"));
   let request = Write {
      method: WriteMethod::Patch,
      path:   format!("/guilds/{guild}/members/{user}"),
      body:   Some(logic::body(channel)),
   };
   match send(request).await {
      Ok(reply) if (200..300).contains(&reply.status) => {
         say(options, "Leash - Success", &format!("{name} has been moved to your voice channel"));
      },
      Ok(reply) => {
         write(Level::Warn, &format!("leash: move refused with status {}", reply.status));
         say(options, "Leash - Error", FAILED);
      },
      Err(err) => {
         write(Level::Warn, &format!("leash: move failed: {}", err.name()));
         say(options, "Leash - Error", FAILED);
      },
   }
}

fn add_rows() -> Result<(), String> {
   let row = |label: &str| MenuAction {
      row:         Choice { label: label.to_owned(), icon: None, danger: false },
      priority:    0,
      conditional: true,
      children:    Vec::new(),
   };
   let menu = |err: sunbird::plugin::ui::UiError| format!("menu row: {}", err.name());
   let rows = vec![
      add_menu_action(Hook::Leash.into(), MenuTarget::User, &row("Leash - Hook the user")).map_err(menu)?,
      add_menu_action(Hook::Unleash.into(), MenuTarget::User, &row("Leash - Unhook the user")).map_err(menu)?,
   ];
   STATE.with_borrow_mut(|state| state.rows = rows);
   Ok(())
}

struct Leash;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway, discord_write],
   enabled: false,
   warning: "Moves another person between voice channels when you change channel",
   description: "Leashes one person to you: when you change voice channel, so do they",
   version: "0.2.0",
   author: "HaloCord (from TestCord's Leash by x2b)",
   tags: Hook,
)]
impl Plugin for Leash {
   async fn init() -> Result<(), String> {
      STATE.with_borrow_mut(|state| state.me = current_user());
      let all = Filter { channel: None, guild: None, author: None };
      let hook = subscribe(Hook::Voice.into(), Event::VoiceStateUpdate.name(), all)
         .map_err(|err| err.name().to_owned())?;
      STATE.with_borrow_mut(|state| state.hooks = vec![hook]);
      add_rows()
   }

   fn menu_action_visible(tag: Hook, target: MenuTarget, user: u64) -> bool {
      if target != MenuTarget::User {
         return false;
      }
      let (me, leashed) = STATE.with_borrow(|state| (state.me, state.leashed));
      if me == Some(user) {
         return false;
      }
      match tag {
         Hook::Leash => leashed != Some(user),
         Hook::Unleash => leashed == Some(user),
         Hook::Voice => false,
      }
   }

   async fn menu_action(tag: Hook, _child: Option<u32>, target: MenuTarget, user: u64) {
      if target != MenuTarget::User {
         return;
      }
      match tag {
         Hook::Leash => {
            STATE.with_borrow_mut(|state| {
               state.leashed = Some(user);
               state.leashed_seat = None;
            });
            let name = cache::username(user).await;
            notify("Leash", Some(&format!("User {name} is now hooked to you")), false);
         },
         Hook::Unleash => {
            STATE.with_borrow_mut(|state| {
               state.leashed = None;
               state.leashed_seat = None;
            });
            let name = cache::username(user).await;
            notify("Leash", Some(&format!("User {name} is no longer hooked")), false);
         },
         Hook::Voice => {},
      }
   }

   async fn gateway_event(tag: Hook, payload: &Payload) {
      if tag != Hook::Voice {
         return;
      }
      let json = payload.json();
      let Some(user) = id(&json, "user_id") else { return };
      let seat = id(&json, "channel_id");
      let options = Options::load();
      let (me, leashed) = STATE.with_borrow(|state| (state.me, state.leashed));
      if Some(user) == leashed {
         STATE.with_borrow_mut(|state| state.leashed_seat = seat);
      }
      if Some(user) != me {
         return;
      }
      let (before, theirs, guild) = STATE.with_borrow_mut(|state| {
         let before = state.my_seat;
         state.my_seat = seat;
         if let Some(guild) = id(&json, "guild_id") {
            state.my_guild = Some(guild);
         }
         (before, state.leashed_seat, state.my_guild)
      });
      if !options.on || (options.in_voice && seat.is_none()) {
         return;
      }
      let (Some(leashed_user), Some(target)) = (leashed, logic::move_to(seat, before, theirs)) else {
         return;
      };
      move_user(guild, leashed_user, target, &options).await;
   }
}
