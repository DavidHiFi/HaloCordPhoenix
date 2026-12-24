mod logic;

use std::cell::RefCell;

use logic::{
   Seat,
   Tries,
   Wants,
};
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
   ui::toast,
};
use sunbird_sdk::Event;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "mute",
      title = "Lift server mutes",
      description = "Take a server mute off your own account as soon as it lands",
      default = true
   )]
   mute:    bool,
   #[setting(
      key = "deaf",
      title = "Lift server deafens",
      description = "Take a server deafen off your own account as soon as it lands",
      default = true
   )]
   deaf:    bool,
   #[setting(
      key = "skipServers",
      title = "Leave these servers alone",
      description = "Server ids, one per line, where a mute is left in place",
      default = "",
      multiline
   )]
   skip:    String,
   #[setting(
      key = "onlyServers",
      title = "Only these servers",
      description = "Server ids, one per line. Empty means every server",
      default = "",
      multiline
   )]
   only:    String,
   #[setting(
      key = "notify",
      title = "Say when it acts",
      description = "Show a short note when a mute is lifted or Discord refuses",
      default = true
   )]
   notify:  bool,
}

#[derive(Default)]
struct State {
   tries: Tries,
   _hook: Option<Subscription>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

fn flag(json: &Value, key: &str) -> bool {
   json.get(key).and_then(|inner| inner.boolean()).unwrap_or(false)
}

struct ClearMyServerMute;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway, discord_write],
   enabled: false,
   warning: "This changes your own server mute and deafen on Discord's side. It only works where you may mute members, and moderators can see it.",
   description: "Lifts a server mute or deafen on your own account as soon as it lands, when your rights in that server let you",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for ClearMyServerMute {
   async fn init() -> Result<(), String> {
      let filter = Filter {
         channel: None,
         guild:   None,
         author:  None,
      };
      let hook = subscribe(0, Event::VoiceStateUpdate.name(), filter)
         .map_err(|err| format!("voice states: {}", err.name()))?;
      STATE.with_borrow_mut(|state| state._hook = Some(hook));
      Ok(())
   }

   async fn gateway_event(_tag: u32, payload: &Payload) {
      let json = payload.json();
      let Some(me) = current_user() else {
         return;
      };
      let user = json.get("user_id").and_then(|inner| inner.unsigned());
      let Some(guild) = json.get("guild_id").and_then(|inner| inner.unsigned()) else {
         return;
      };
      if user != Some(me) {
         return;
      }
      let options = Options::load();
      let only = logic::ids(&options.only);
      if logic::ids(&options.skip).contains(&guild) || (!only.is_empty() && !only.contains(&guild)) {
         return;
      }
      // Leaving voice clears the seat, so the next mute is tried afresh.
      let seated = json.get("channel_id").and_then(|inner| inner.unsigned()).is_some();
      let seat = Seat {
         mute: seated && flag(&json, "mute"),
         deaf: seated && flag(&json, "deaf"),
      };
      if !STATE.with_borrow_mut(|state| state.tries.fresh(guild, seat)) {
         return;
      }
      let wants = Wants {
         mute: options.mute,
         deaf: options.deaf,
      };
      let Some(body) = logic::lift(seat, wants) else {
         return;
      };
      let answer = send(Write {
         method: WriteMethod::Patch,
         path:   format!("/guilds/{guild}/members/{me}"),
         body:   Some(body),
      })
      .await;
      if !options.notify {
         return;
      }
      match answer {
         Ok(response) if response.status < 300 => toast("Server mute lifted"),
         Ok(response) if response.status == 403 => {
            toast("Server mute stays: you may not mute members in this server");
         },
         Ok(response) => toast(&format!("Server mute stays (HTTP {})", response.status)),
         Err(err) => toast(&format!("Server mute stays ({})", err.name())),
      }
   }
}
