//! Block Krisp (Equicord's BlockKrisp): stops Discord loading Krisp, its noise suppression
//! module. Hook point found by Equicord 2: Sunbird's `block-krisp` tweak refuses the module when
//! Discord loads it, so a change takes effect the next time Discord starts.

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

const TWEAK: &str = "block-krisp";

thread_local! {
   static HELD: RefCell<Option<Held>> = const { RefCell::new(None) };
}

/// What a refused switch means for the person reading the log.
fn why(err: UiError) -> String {
   match err {
      UiError::NotFoundInThisBuild => "needs the newer HaloCord build".to_owned(),
      UiError::NotOnThisPlatform => "only works on Windows for now".to_owned(),
      _ => format!("HaloCord refused it ({})", err.name()),
   }
}

struct BlockKrisp;

#[sunbird_sdk::plugin(
   platform: "desktop",
   grants: [],
   enabled: false,
   description: "Prevent Krisp from loading. Takes effect the next time Discord starts.",
   version: "0.1.0",
   author: "HaloCord (from Equicord's BlockKrisp by D3SOX)",
)]
impl Plugin for BlockKrisp {
   async fn init() -> Result<(), String> {
      match take(TWEAK) {
         Ok(held) => HELD.set(Some(held)),
         Err(err) => write(Level::Warn, &format!("hc-block-krisp: Krisp still loads: {}", why(err))),
      }
      Ok(())
   }
}
