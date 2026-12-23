//! The app icon spinner Discord shows while it starts and connects, in place
//! of its own.

use std::{
   ffi::c_void,
   sync::OnceLock,
};

use phoenix_hook::image::Image;

use crate::{
   gpui::{
      self,
      RawAnyElement,
   },
   window::{
      self,
      Choice as _,
      Spinner,
   },
};

/// `app_spinner(sret, holiday, app)`.
type SpinnerFn = unsafe extern "C" fn(*mut RawAnyElement, bool, *mut c_void) -> *mut RawAnyElement;

static ORIG: OnceLock<SpinnerFn> = OnceLock::new();

/// The side of the box Discord's own spinner fills.
const SIDE: f32 = 200.0;
/// Pixels wide the picture draws inside that box, so its ring clears the
/// "Did you know" line under it.
const PICTURE: f32 = 156.0;
const RING: &[u8] = include_bytes!("spinner/ring.webp");
const PULSE: &[u8] = include_bytes!("spinner/pulse.webp");
/// Each picture at rest, which decodes at once.
const RING_STILL: &[u8] = include_bytes!("spinner/ring-still.webp");
const PULSE_STILL: &[u8] = include_bytes!("spinner/pulse-still.webp");
/// `Position::Relative`.
const POSITION_RELATIVE: u8 = 0;

pub fn install(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>) {
   let target = match crate::located::APP_SPINNER.get(ix) {
      Ok(target) => target,
      Err(err) => {
         log::warn!("spinner: {err}, Discord's own stays");
         return;
      },
   };
   // SAFETY: the locator names Discord's own function of this signature, and
   // plugins load before its UI starts.
   let orig = unsafe {
      crate::hook_sret::<SpinnerFn>(
         image,
         target,
         spinner_detour as *const () as usize,
         "startup spinner",
      )
   };
   if let Some(orig) = orig {
      let _ = ORIG.set(orig);
      log::info!("spinner: hooked @ {target:#x}");
   }
}

unsafe extern "C" fn spinner_detour(
   sret: *mut RawAnyElement,
   holiday: bool,
   app: *mut c_void,
) -> *mut RawAnyElement {
   let ours = std::panic::catch_unwind(|| gpui::with_app(app, build)).unwrap_or_default();
   if let Some(ours) = ours {
      // SAFETY: `sret` is the caller's result slot.
      unsafe { sret.write(ours) };
      return sret;
   }
   let Some(orig) = ORIG.get().copied() else {
      return sret;
   };
   // SAFETY: forwards Discord's own arguments.
   unsafe { orig(sret, holiday, app) }
}

fn build() -> Option<RawAnyElement> {
   let config = window::load();
   let (picture, still) = match config.spinner {
      Spinner::Ring => (RING, RING_STILL),
      Spinner::Pulse => (PULSE, PULSE_STILL),
      Spinner::Discord => return None,
   };
   let speed = config.spinner_speed;
   let name = format!("spinner-{}-{speed}.webp", config.spinner.name());
   let path = crate::icons::register_picture(&name, || paced(picture, speed))?;
   let moving = gpui::moving_image(path, "sunbird-startup-spinner", PICTURE, PICTURE)?;
   // The loading screen can be over before every frame is decoded, so the
   // still shows until then, under the moving picture.
   let name = format!("spinner-{}-still.webp", config.spinner.name());
   let still = crate::icons::register_picture(&name, || still.to_vec())?;
   let mut still = gpui::image_any(still, PICTURE, PICTURE, 0.0)?;
   let centred = || {
      let mut layer = gpui::raw_div()?;
      gpui::style_div(&mut layer, |s| {
         s.set(s.at.position, gpui::POSITION_ABSOLUTE);
         s.lengths(&s.at.inset, gpui::gpui_px((SIDE - PICTURE) / 2.0));
      });
      Some(layer)
   };
   let mut under = centred()?;
   let over = gpui::push_div(centred()?, moving);
   let mut stack = gpui::raw_div()?;
   gpui::style_div(&mut stack, |s| {
      s.set(s.at.position, POSITION_RELATIVE);
      s.lengths(&s.at.size, gpui::gpui_px(SIDE));
      s.float(s.at.flex_shrink, 0.0);
   });
   if !gpui::push_any(&mut under, &mut still) {
      return None;
   }
   gpui::div_any(gpui::push_div(gpui::push_div(stack, under), over))
}

/// The animated WebP `picture` with each frame's time set for `speed` percent.
fn paced(picture: &[u8], speed: u8) -> Vec<u8> {
   /// `RIFF`, its size and `WEBP`.
   const HEAD: usize = 12;
   /// Where a frame chunk's payload keeps its 24-bit time in milliseconds.
   const TIME: usize = 12;
   let mut out = picture.to_vec();
   let mut at = HEAD;
   while let Some(&[a, b, c, d]) = out.get(at + 4..at + 8) {
      let len = u32::from_le_bytes([a, b, c, d]) as usize;
      let time = at + 8 + TIME;
      if out[at..at + 4] == *b"ANMF"
         && let Some(&[x, y, z]) = out.get(time..time + 3)
      {
         let ms = u32::from_le_bytes([x, y, z, 0]) * 100 / u32::from(speed.max(1));
         out[time..time + 3].copy_from_slice(&ms.clamp(1, 0xFF_FFFF).to_le_bytes()[..3]);
      }
      at += 8 + len + len % 2;
   }
   out
}

#[cfg(test)]
mod tests {
   use super::{
      PULSE,
      RING,
      paced,
   };

   /// Every frame's time in `picture`.
   fn times(picture: &[u8]) -> Vec<u32> {
      let mut times = Vec::new();
      let mut at = 12;
      while at + 8 <= picture.len() {
         let len = u32::from_le_bytes(picture[at + 4..at + 8].try_into().unwrap()) as usize;
         if &picture[at..at + 4] == b"ANMF" {
            let time = &picture[at + 20..at + 23];
            times.push(u32::from_le_bytes([time[0], time[1], time[2], 0]));
         }
         at += 8 + len + len % 2;
      }
      assert_eq!(at, picture.len());
      times
   }

   #[test]
   fn speed_scales_every_frame() {
      for picture in [RING, PULSE] {
         let stock = times(picture);
         assert!(stock.len() > 30);
         assert_eq!(paced(picture, 100), picture);
         let slow: Vec<u32> = stock.iter().map(|ms| ms * 2).collect();
         assert_eq!(times(&paced(picture, 50)), slow);
      }
   }
}
