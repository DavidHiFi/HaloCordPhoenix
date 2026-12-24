//! Better Gif Picker (Vencord's BetterGifPicker): the GIF picker opens on your favourites
//! instead of the trending page. Uses Sunbird's `gif-favorites-first` tweak.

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

const TWEAK: &str = "gif-favorites-first";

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

struct BetterGifPicker;

#[sunbird_sdk::plugin(
   platform: "desktop",
   grants: [],
   enabled: false,
   description: "Makes the gif picker open the favorite category by default",
   version: "0.1.0",
   author: "HaloCord (from Vencord's BetterGifPicker by Samwich)",
)]
impl Plugin for BetterGifPicker {
   async fn init() -> Result<(), String> {
      match take(TWEAK) {
         Ok(held) => HELD.set(Some(held)),
         Err(err) => write(Level::Warn, &format!("hc-better-gif-picker: the picker still opens on trending: {}", why(err))),
      }
      Ok(())
   }
}
