mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler::Event;
use sunbird::plugin::{
   log::{
      Level,
      write,
   },
   types::Place,
   ui::{
      Mounted,
      Shortcut,
      UiError,
      add_shortcut,
      toast,
   },
   voice::{
      self,
      VoiceError,
   },
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "keyBind",
      title = "Toggle key",
      description = "The key that toggles your camera when pressed, like KeyX or ctrl+shift+x. \
                     Only the key name is used; Ctrl, Shift and Alt come from the switches below",
      default = "KeyX"
   )]
   key_bind: String,
   #[setting(
      key = "reqCtrl",
      title = "Require Ctrl",
      description = "The toggle key only works while Ctrl is held",
      default = true
   )]
   req_ctrl: bool,
   #[setting(
      key = "reqShift",
      title = "Require Shift",
      description = "The toggle key only works while Shift is held",
      default = true
   )]
   req_shift: bool,
   #[setting(
      key = "reqAlt",
      title = "Require Alt",
      description = "The toggle key only works while Alt is held",
      default = false
   )]
   req_alt:  bool,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Toggle,
}

thread_local! {
   static HELD: RefCell<Option<Mounted>> = const { RefCell::new(None) };
}

fn sync_keys(options: &Options) {
   // The old key goes first, or a key kept across a settings change would be refused as taken.
   HELD.with_borrow_mut(|held| *held = None);
   let Some(key) = logic::parse_key(&options.key_bind) else {
      if !options.key_bind.trim().is_empty() {
         toast("Toggle Video Bind: no key in those settings");
      }
      return;
   };
   let shortcut = Shortcut {
      key,
      ctrl: options.req_ctrl,
      shift: options.req_shift,
      alt: options.req_alt,
   };
   match add_shortcut(Hook::Toggle.into(), &shortcut) {
      Ok(mounted) => HELD.with_borrow_mut(|held| *held = Some(mounted)),
      Err(err) => {
         write(Level::Info, &format!("hc-toggle-video-bind: no key: {}", err.name()));
         toast(match err {
            UiError::Failed => "Toggle Video Bind: that key is taken",
            UiError::Invalid | UiError::NotFoundInThisBuild => {
               "Toggle Video Bind: HaloCord needs Ctrl or Alt held with that key"
            },
            UiError::NotOnThisPlatform | UiError::Refused | UiError::WrongKind => {
               "Toggle Video Bind: keys don't work on this Discord"
            },
         });
      },
   }
}

/// Turns the camera the other way, and says what happened.
async fn run() -> Result<&'static str, VoiceError> {
   let state = voice::state().await?;
   if !state.connected {
      return Err(VoiceError::NotConnected);
   }
   voice::set_camera(!state.self_video).await?;
   Ok(if state.self_video {
      "Camera off"
   } else {
      "Camera on"
   })
}

struct ToggleVideoBind;

#[sunbird_sdk::plugin(
   platform: "desktop",
   tags: Hook,
   settings: Options,
   grants: [voice],
   description: "A key that toggles your camera while you are in a call",
   version: "0.1.1",
   author: "DavidHiFi",
)]
impl Plugin for ToggleVideoBind {
   async fn init() -> Result<(), String> {
      sync_keys(&Options::load());
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, options: Options) {
      sync_keys(&options);
   }

   async fn ui_event(_tag: Hook, event: Event, _place: Place) {
      if !matches!(event, Event::Press) {
         return;
      }
      match run().await {
         Ok(note) => write(Level::Info, &format!("hc-toggle-video-bind: {note}")),
         Err(err) => write(Level::Info, &format!("hc-toggle-video-bind: {}", err.name())),
      }
   }
}
