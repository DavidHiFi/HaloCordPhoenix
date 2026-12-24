//! Exit Sounds (Equicord's ExitSounds): plays a soundboard sound in your voice channel as you
//! leave it, so the people there hear you go.
//!
//! The original held Discord's own disconnect until the sound was sent. Sunbird's gateway send
//! hook can keep, change or drop that frame but cannot send it later, and the client's
//! `leave_voice` does nothing once it thinks it has left, so holding it could leave you sitting in
//! the channel on Discord's side. `/leavevoice` takes the safe route instead: it sends the sound
//! while you are still in, then leaves through the client's own leave. The client's disconnect
//! button still leaves at once, without a sound. Every path ends in a leave, sound or not.
//!
//! The original filled the two IDs from a "Set as global exit sound" item on a sound's menu.
//! Phoenix has no soundboard menu Sunbird can add to, so they are typed into the settings.

mod logic;
mod tracker;

use std::cell::{
   Cell,
   RefCell,
};

use logic::{
   Here,
   Plan,
};
use sunbird::plugin::{
   commands::{
      Argument,
      Command,
      Outcome,
      declare,
   },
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
   log::{
      Level,
      write,
   },
   types::Place,
   ui::toast,
   voice,
};
use tracker::{
   EVENTS,
   Tracker,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "soundGuildId",
      title = "Sound server ID",
      description = "Select the server containing the sound.",
      default = ""
   )]
   server: String,
   #[setting(
      key = "soundId",
      title = "Sound ID",
      description = "Enter the ID of the sound you want to play.",
      default = ""
   )]
   sound:  String,
}

/// Gateway hooks are `READ + index` into `EVENTS`.
const READ: u32 = 100;

#[derive(Default)]
struct State {
   tracker: Tracker,
   hooks:   Vec<Subscription>,
   command: Option<Command>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
   static BUSY: Cell<bool> = const { Cell::new(false) };
}

fn note(text: &str) {
   write(Level::Info, &format!("hc-exit-sounds: {text}"));
}

fn here() -> Option<Here> {
   let me = current_user()?;
   STATE.with_borrow(|state| {
      state.tracker.seats.find(me).map(|(_, seat)| Here {
         channel:  seat.channel,
         deafened: seat.self_deaf || seat.deaf,
      })
   })
}

/// Sends the sound while you are still in the channel. A failure only costs the sound.
async fn play(channel: u64, sound: u64, server: Option<u64>) {
   let sent = send(Write {
      method: WriteMethod::Post,
      path:   format!("/channels/{channel}/send-soundboard-sound"),
      body:   Some(logic::body(sound, server)),
   })
   .await;
   match sent {
      Ok(response) if logic::ok(response.status) => {},
      Ok(response) => {
         note(&format!("the sound was refused ({})", response.status));
         toast("Oops! Something went wrong.");
      },
      Err(err) => {
         note(&format!("the sound failed ({err:?})"));
         toast("Oops! Something went wrong.");
      },
   }
}

async fn leave() -> Outcome {
   let options = Options::load();
   match logic::plan(here(), &options.sound, &options.server) {
      Plan::Nowhere => return Outcome::Reply("You are not in a voice channel.".to_owned()),
      Plan::Quiet { why } => note(why),
      Plan::Play { channel, sound, server } => play(channel, sound, server).await,
   }
   if let Err(err) = voice::leave().await {
      note(&format!("leaving failed ({})", err.name()));
      return Outcome::Reply("Could not leave the voice channel. Use the disconnect button.".to_owned());
   }
   Outcome::None
}

struct ExitSounds;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway, voice, discord_write],
   enabled: false,
   description: "Play soundboard sounds when you disconnect from voice.",
   warning: "Plays the sound in your voice channel on your account, so everyone there hears it",
   version: "0.1.0",
   author: "HaloCord (from Equicord's ExitSounds by prism)",
)]
impl Plugin for ExitSounds {
   async fn init() -> Result<(), String> {
      let mut hooks = Vec::with_capacity(EVENTS.len());
      for (index, event) in (0u32..).zip(EVENTS) {
         hooks.push(subscribe(READ + index, event, Filter { channel: None, guild: None, author: None }).map_err(|err| err.name().to_owned())?);
      }
      let command = declare(0, "leavevoice", "Play your exit sound, then leave voice", None, &[]).map_err(|err| format!("/leavevoice: {err:?}"))?;
      STATE.with_borrow_mut(|state| {
         state.hooks = hooks;
         state.command = Some(command);
      });
      Ok(())
   }

   async fn command_with(_tag: u32, _arguments: Vec<Argument>, _place: Place) -> Outcome {
      if BUSY.replace(true) {
         return Outcome::None;
      }
      let outcome = leave().await;
      BUSY.set(false);
      outcome
   }

   async fn gateway_event(tag: u32, payload: &Payload) {
      let Some(index) = tag.checked_sub(READ) else {
         return;
      };
      let json = payload.json();
      STATE.with_borrow_mut(|state| {
         state.tracker.read(index as usize, &json);
      });
   }
}
