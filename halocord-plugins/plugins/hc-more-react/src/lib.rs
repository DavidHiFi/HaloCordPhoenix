//! More React (TestCord's MoreReact): more quick reactions in the message hover
//! bar than Discord's three.
//!
//! It holds Sunbird's `quick-reactions-N` switch while it runs, which puts `N`
//! reactions in the hover bar in place of 3. A Sunbird without that switch answers
//! `not-found-in-this-build`, and the plugin says it needs the newer Sunbird build
//! instead of failing.

mod logic;

use std::cell::RefCell;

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

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "maxReactions",
      title = "Max reactions",
      description = "How many quick reactions the message hover bar shows (1 to 20)",
      default = 5.0
   )]
   max: f64,
}

thread_local! {
   static HELD: RefCell<Option<Held>> = const { RefCell::new(None) };
}

fn hold(count: u8) {
   HELD.set(None);
   match take(&sunbird_sdk::quick_reactions(count)) {
      Ok(held) => HELD.set(Some(held)),
      Err(err) => {
         let why = match err {
            UiError::NotFoundInThisBuild => "needs the newer HaloCord build".to_owned(),
            UiError::NotOnThisPlatform => "only works on desktop".to_owned(),
            _ => format!("HaloCord refused it ({})", err.name()),
         };
         write(Level::Warn, &format!("more-react: quick reactions stay at 3: {why}"));
      },
   }
}

struct MoreReact;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [],
   enabled: false,
   description: "More React: more quick reactions in the message hover bar than Discord's three",
   version: "0.1.0",
   author: "HaloCord (from TestCord's MoreReact by x2b)",
)]
impl Plugin for MoreReact {
   async fn init() -> Result<(), String> {
      hold(logic::reactions(Options::load().max));
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, options: Options) {
      hold(logic::reactions(options.max));
   }
}
