//! Puts the pop-ups Discord shows for "Copied", a saved change or an error on
//! the same glass as our notices.

use std::{
   ffi::c_void,
   sync::OnceLock,
};

use phoenix_hook::image::Image;
use phoenix_sigs::locate::toast_card::ToastCard;

use crate::gpui;

/// A shared element a builder hands from setter to setter.
type Element = *mut c_void;
/// `border_color(element, &hsla) -> element`, and `bg` alike.
type ColorFn = unsafe extern "C" fn(Element, *const [f32; 4]) -> Element;
/// `backdrop_blur(element, radius bits) -> element`.
type BlurFn = unsafe extern "C" fn(Element, u32) -> Element;

/// The counts a shared box starts with.
const COUNTS: usize = 0x10;

struct Card {
   border: ColorFn,
   fill:   ColorFn,
   blur:   BlurFn,
   /// Where an element keeps its boxed style.
   style:  usize,
}

static CARD: OnceLock<Card> = OnceLock::new();

pub fn install(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>) {
   let found: ToastCard = match crate::located::TOAST_CARD.get(ix) {
      Ok(found) => found,
      Err(err) => {
         log::warn!("pop-ups: {err}, they stay solid");
         return;
      },
   };
   let Some(layout) = gpui::layout() else {
      return;
   };
   if found.backdrop != layout.style.background + COUNTS {
      log::warn!("pop-ups: the boxed style moved, they stay solid");
      return;
   }
   // SAFETY: the locator names calls of this signature in Discord's own card
   // builder, and plugins load before its UI starts. The two fills pass
   // through until `CARD` is set.
   let hooked = unsafe {
      let fill = crate::hook_call::<ColorFn>(
         image,
         found.fill,
         fill_detour as *const () as usize,
         "pop-up fill",
      );
      let row = crate::hook_call::<ColorFn>(
         image,
         found.row,
         fill_detour as *const () as usize,
         "pop-up row",
      );
      if let Some(orig) = fill.or(row) {
         let _ = FILL.set(orig);
      }
      fill.zip(row)
   };
   let Some((fill, _)) = hooked else {
      return;
   };
   // SAFETY: as above.
   let border = unsafe {
      crate::hook_call::<ColorFn>(
         image,
         found.border,
         border_detour as *const () as usize,
         "pop-up border",
      )
   };
   if let Some(border) = border {
      let _ = CARD.set(Card {
         border,
         fill,
         // SAFETY: the locator names Discord's own function of this signature.
         blur: unsafe { std::mem::transmute::<usize, BlurFn>(found.blur) },
         style: found.style,
      });
      log::info!("pop-ups: hooked @ {:#x}", found.border);
   }
}

static FILL: OnceLock<ColorFn> = OnceLock::new();

/// Gives the card our edge, fill, corners and blur in place of its thin
/// border.
unsafe extern "C" fn border_detour(element: Element, color: *const [f32; 4]) -> Element {
   let Some(card) = CARD.get() else {
      // Discord's threads start after `install` returns, so this is never met.
      return element;
   };
   let Ok(look) = std::panic::catch_unwind(crate::notices::sheet_look) else {
      // SAFETY: forwards Discord's own arguments.
      return unsafe { (card.border)(element, color) };
   };
   // SAFETY: each setter takes the element over and hands it on. Setting the
   // border leaves the element and its boxed style with one owner, so the
   // style can be written in place.
   unsafe {
      let mut element = (card.fill)(element, &raw const look.fill);
      if let Some(blur) = look.blur {
         element = (card.blur)(element, blur.to_bits());
      }
      let element = (card.border)(element, &raw const look.border);
      let boxed = element.cast::<u8>().add(card.style).cast::<*mut u8>().read();
      if !boxed.is_null() {
         gpui::style_at(boxed.add(COUNTS), |s| {
            s.lengths(&s.at.border_widths, gpui::gpui_px(look.edge));
            s.lengths(&s.at.corner_radii, gpui::gpui_px(look.radius));
         });
      }
      element
   }
}

/// Leaves out the fills Discord lays over the card once it is ours.
unsafe extern "C" fn fill_detour(element: Element, color: *const [f32; 4]) -> Element {
   match FILL.get() {
      // SAFETY: forwards Discord's own arguments.
      Some(fill) if CARD.get().is_none() => unsafe { fill(element, color) },
      _ => element,
   }
}
