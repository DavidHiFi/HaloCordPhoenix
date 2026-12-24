//! Super Reaction Tweaks (Vencord's SuperReactionTweaks idea), the half
//! Phoenix can hold today: every reaction you add is a super reaction,
//! through Sunbird's `super-reactions` switch.
//!
//! The original's other half, capping how many super reactions play at once,
//! needs a new fork hook in Discord's burst-effect code and is not in here.
mod logic;

use std::cell::RefCell;

use logic::Turn;
use sunbird::plugin::{
   log::{
      Level,
      write,
   },
   tweaks::{
      Held,
      take,
   },
   ui::UiError,
};

/// Sunbird's switch name, spelled out so this builds against an SDK that
/// does not list it yet.
const TWEAK: &str = "super-reactions";

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "superReactByDefault",
      title = "Super react by default",
      description = "Every reaction you add is a super reaction",
      default = true
   )]
   super_by_default: bool,
}

#[derive(Default)]
struct State {
   held:    Option<Held>,
   refused: bool,
   told:    bool,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn apply() {
   let want = Options::load().super_by_default;
   let (holding, refused) = STATE.with_borrow(|state| (state.held.is_some(), state.refused));
   match logic::turn(want, holding, refused) {
      Turn::Stay => {},
      Turn::On => match take(TWEAK) {
         Ok(held) => {
            STATE.with_borrow_mut(|state| state.held = Some(held));
            write(Level::Info, "super-reaction-tweaks: reactions are super by default");
         },
         Err(err) => {
            let first = STATE.with_borrow_mut(|state| {
               state.refused = true;
               !std::mem::replace(&mut state.told, true)
            });
            if first {
               let why = if matches!(err, UiError::NotFoundInThisBuild) {
                  "needs the newer HaloCord build (this one has no super-reactions switch for plugins)"
               } else {
                  "was refused by HaloCord"
               };
               write(Level::Warn, &format!("super-reaction-tweaks: super reactions {why}"));
            }
         },
      },
      Turn::Off => {
         STATE.with_borrow_mut(|state| state.held = None);
      },
   }
}

struct SuperReactionTweaks;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [],
   enabled: false,
   description: "Super Reactions: every reaction you add is a super reaction",
   version: "0.1.0",
   author: "Halo (from Vencord's SuperReactionTweaks)",
)]
impl Plugin for SuperReactionTweaks {
   async fn init() -> Result<(), String> {
      apply();
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, _options: Options) {
      apply();
   }
}
