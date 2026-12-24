//! Vencord's NoMosaic: a message's pictures one under the other, each at its own shape.
//!
//! Needs a Sunbird build with the `no-mosaic` tweak; an older one keeps the grid and says so
//! in the log.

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

const TWEAK: &str = "no-mosaic";

thread_local! {
   static HELD: RefCell<Option<Held>> = const { RefCell::new(None) };
}

struct NoMosaic;

#[sunbird_sdk::plugin(
   platform: "desktop",
   description: "Removes Discord image mosaic",
   version: "0.1.0",
   author: "HaloCord (from Vencord's NoMosaic by AutumnVN)",
   enabled: false,
)]
impl Plugin for NoMosaic {
   async fn init() -> Result<(), String> {
      match take(TWEAK) {
         Ok(held) => HELD.set(Some(held)),
         Err(UiError::NotFoundInThisBuild) => {
            write(Level::Warn, "no-mosaic: pictures stay in a grid: needs the newer HaloCord build");
         },
         Err(err) => write(Level::Warn, &format!("no-mosaic: pictures stay in a grid ({})", err.name())),
      }
      Ok(())
   }
}
