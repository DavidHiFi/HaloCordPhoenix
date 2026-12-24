//! Makes a backdrop blur replace what is under it.
//!
//! Discord blends a blur over the picture it was made from. Its window is
//! see-through, so the blurred copy is too, and the sharp original shows
//! through it. The renderer can also erase under a blur, but nothing asks it
//! to, so each blur is drawn after an erase of its own shape.

use std::sync::OnceLock;

use phoenix_hook::image::Image;
use phoenix_sigs::locate::blur_draw::{
   BLUR,
   BlurDraw,
   CLEAR,
   COPY,
   COPY_SIZE,
   READY,
};

type Blur = [u8; BLUR];

/// `draw(renderer, &scene, &Batch) -> Option<Box<Error>>`.
type DrawFn = unsafe extern "C" fn(*const u8, *const u8, *const Batch) -> usize;

#[repr(C)]
struct Batch {
   kind:  usize,
   start: usize,
   end:   usize,
}

static ORIG: OnceLock<(DrawFn, BlurDraw)> = OnceLock::new();

pub fn install(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>) {
   let found = match crate::located::BLUR_DRAW.get(ix) {
      Ok(found) => found,
      Err(err) => {
         log::warn!("blur draw: {err}, sharp content shows through blurs");
         return;
      },
   };
   let target = found.draw;
   // SAFETY: the locator names the renderer's own function of this signature,
   // and plugins load before its UI starts.
   let orig = unsafe {
      crate::hook::<DrawFn>(image, target, draw_detour as *const () as usize, "blur draw")
   };
   if let Some(orig) = orig {
      let _ = ORIG.set((orig, found));
      log::info!("blur draw: hooked @ {target:#x}");
   }
}

unsafe extern "C" fn draw_detour(
   renderer: *const u8,
   scene: *const u8,
   batch: *const Batch,
) -> usize {
   let Some((orig, at)) = ORIG.get().copied() else {
      return 0;
   };
   // SAFETY: the renderer passes its live scene and batch.
   let erased = unsafe { with_erases(renderer, scene, &*batch, at) };
   let Some(blurs) = erased else {
      // SAFETY: forwards Discord's own arguments.
      return unsafe { orig(renderer, scene, batch) };
   };
   let scene = scene_with(&blurs, at.blurs);
   let batch = Batch {
      kind:  at.kind,
      start: 0,
      end:   blurs.len(),
   };
   // SAFETY: for blurs the draw reads only the two fields `scene_with` fills,
   // which the locator checks, and `blurs` outlives the call.
   unsafe { orig(renderer, scene.as_ptr().cast(), &raw const batch) }
}

/// A scene with nothing in it but `blurs`, whose pointer and count go at the
/// byte offset `at`.
fn scene_with(blurs: &[Blur], at: usize) -> Vec<usize> {
   let mut scene = vec![0; at / 8];
   scene.push(blurs.as_ptr().expose_provenance());
   scene.push(blurs.len());
   scene
}

/// The batch's blurs with an erase before each one that will be painted, or
/// `None` where the batch holds nothing to erase under.
///
/// # Safety
///
/// `renderer` and `scene` are the live arguments of the draw.
unsafe fn with_erases(
   renderer: *const u8,
   scene: *const u8,
   batch: &Batch,
   at: BlurDraw,
) -> Option<Vec<Blur>> {
   if batch.kind != at.kind || batch.start >= batch.end {
      return None;
   }
   // SAFETY: the locator pins both offsets to the pointer and count the draw
   // itself reads.
   let (blurs, copies) = unsafe {
      (
         table::<Blur>(scene.add(at.blurs))?,
         table::<[u32; COPY_SIZE / 4]>(renderer.add(at.copies))?,
      )
   };
   erase_first(blurs.get(batch.start..batch.end)?, |copy| {
      copies.get(copy).is_some_and(|state| state[0] == READY)
   })
}

/// # Safety
///
/// `at` holds the pointer and count of a live slice of `T`.
unsafe fn table<'a, T>(at: *const u8) -> Option<&'a [T]> {
   // SAFETY: forwarded from the caller.
   let (ptr, len) = unsafe { (at.cast::<*const T>().read(), at.add(8).cast::<usize>().read()) };
   // SAFETY: forwarded from the caller.
   (!ptr.is_null()).then(|| unsafe { std::slice::from_raw_parts(ptr, len) })
}

/// A blur whose copy is not ready paints nothing, so erasing under it would
/// leave a hole.
fn erase_first(blurs: &[Blur], ready: impl Fn(usize) -> bool) -> Option<Vec<Blur>> {
   let mut out = Vec::with_capacity(blurs.len() * 2);
   for blur in blurs {
      let copy = u32::from_ne_bytes([blur[COPY], blur[COPY + 1], blur[COPY + 2], blur[COPY + 3]]);
      if blur[CLEAR] == 0 && ready(copy as usize) {
         let mut erase = *blur;
         erase[CLEAR] = 1;
         out.push(erase);
      }
      out.push(*blur);
   }
   (out.len() > blurs.len()).then_some(out)
}

#[cfg(test)]
mod tests {
   use super::*;

   fn blur(copy: u8, clear: u8) -> Blur {
      let mut blur = [0; BLUR];
      blur[COPY] = copy;
      blur[CLEAR] = clear;
      blur
   }

   #[test]
   fn a_ready_blur_is_erased_under_first() {
      let out = erase_first(&[blur(3, 0)], |copy| copy == 3);
      assert_eq!(out, Some(vec![blur(3, 1), blur(3, 0)]));
   }

   #[test]
   fn nothing_is_erased_under_a_blur_that_will_not_paint() {
      assert_eq!(erase_first(&[blur(3, 0), blur(1, 1)], |copy| copy == 1), None);
   }

   #[test]
   fn the_scene_puts_the_blurs_where_the_draw_reads_them() {
      let blurs = [blur(3, 1), blur(3, 0)];
      let scene = scene_with(&blurs, 0x870);
      assert_eq!(scene[0x870 / 8], blurs.as_ptr().addr());
      assert_eq!(scene[0x878 / 8], blurs.len());
   }
}
