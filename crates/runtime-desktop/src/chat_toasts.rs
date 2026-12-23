//! Puts the pop-ups Discord shows over a chat, a call and its apps on the same
//! glass as our notices.

use std::{
   ffi::c_void,
   sync::OnceLock,
};

use phoenix_hook::image::Image;

use crate::gpui::RawDiv;

/// `pill_outline(sret, *mut Div, Rc<outlines>)`.
type OutlineFn = unsafe extern "C" fn(*mut RawDiv, *mut RawDiv, *mut c_void) -> *mut RawDiv;

static ORIG: OnceLock<OutlineFn> = OnceLock::new();

pub fn install(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>) {
   let target = match crate::located::CHAT_TOAST_OUTLINE.get(ix) {
      Ok(target) => target,
      Err(err) => {
         log::warn!("chat pop-ups: {err}, they stay solid");
         return;
      },
   };
   // SAFETY: the locator names Discord's own function of this signature, and
   // plugins load before its UI starts.
   let orig = unsafe {
      crate::hook_sret::<OutlineFn>(
         image,
         target,
         outline_detour as *const () as usize,
         "chat pop-up outline",
      )
   };
   if let Some(orig) = orig {
      let _ = ORIG.set(orig);
      log::info!("chat pop-ups: hooked @ {target:#x}");
   }
}

/// Lays our glass in the pill and leaves its outline out of the list, so
/// Discord paints no solid shape behind it.
unsafe extern "C" fn outline_detour(
   sret: *mut RawDiv,
   pill: *mut RawDiv,
   outlines: *mut c_void,
) -> *mut RawDiv {
   let strong = outlines.cast::<usize>();
   // SAFETY: `outlines` is a live `Rc`, whose strong count comes first. The
   // stack and the row hold it too, so giving this one back never frees it.
   let shared = unsafe { strong.read() } > 1;
   let glass = shared
      .then(|| std::panic::catch_unwind(crate::notices::glass_sheet).unwrap_or_default())
      .flatten();
   if let Some(glass) = glass {
      // SAFETY: the caller hands over the pill and one count of `outlines`,
      // and `sret` is its result slot.
      unsafe {
         strong.write(strong.read() - 1);
         sret.write(crate::gpui::push_div(pill.read(), glass));
      }
      return sret;
   }
   let Some(orig) = ORIG.get().copied() else {
      return sret;
   };
   // SAFETY: forwards Discord's own arguments.
   unsafe { orig(sret, pill, outlines) }
}
