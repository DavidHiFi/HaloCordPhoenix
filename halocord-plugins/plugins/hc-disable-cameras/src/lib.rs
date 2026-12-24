mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::gateway_send_handler::Verdict;
use sunbird::plugin::gateway_send::{
   SendHook,
   intercept,
};
use sunbird_sdk::SendOp;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "offOnJoin",
      title = "Camera off when joining voice",
      description = "Turn your camera off whenever you join or move to a voice channel. Turning it on yourself afterwards still works",
      default = true
   )]
   off_on_join: bool,
}

const SEND: u32 = 0;

#[derive(Default)]
struct State {
   hook: Option<SendHook>,
   /// The channel your last voice frame named, so only a join or move forces
   /// the camera off, never a switch you flip inside the same channel.
   channel: Option<String>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

struct DisableCameras;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway_send],
   description: "Starts every voice join with your camera off",
   version: "0.1.0",
   author: "DavidHiFi (from Equicord's DisableCameras)",
   enabled: false,
)]
impl Plugin for DisableCameras {
   async fn init() -> Result<(), String> {
      let hook = intercept(SEND, SendOp::VoiceStateUpdate.op()).map_err(|err| format!("{err:?}"))?;
      STATE.with_borrow_mut(|state| state.hook = Some(hook));
      Ok(())
   }

   fn gateway_send(_tag: u32, op: u32, d: String) -> Verdict {
      if op != SendOp::VoiceStateUpdate.op() {
         return Verdict::Keep;
      }
      let joining = STATE.with_borrow_mut(|state| {
         let joining = logic::joining(state.channel.as_deref(), &d);
         if let Some(channel) = logic::channel_of(&d) {
            state.channel = channel;
         }
         joining
      });
      if joining && Options::load().off_on_join {
         return logic::camera_off(&d).map_or(Verdict::Keep, Verdict::Replace);
      }
      Verdict::Keep
   }
}
