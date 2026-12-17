//! Loads chat images at the size they were uploaded at for the
//! `original-images` and `full-images` tweaks
//! ([`phoenix_sigs::locate::image_size`]).
//!
//! The media proxy query builder leaves `width` and `height` out when the
//! fit function answers the image's own size. While on, the fit function's
//! shim answers that size to the builder's call, so the proxy sends the
//! image unscaled. `full-images` scales a size past [`AREA_MOST`] down to that
//! area, so a huge upload stays light. Layout's call and images of unknown size still go to the
//! fit function. Off, the shim jumps to it untouched.

use std::sync::atomic::{
   AtomicBool,
   AtomicUsize,
   Ordering,
};

use phoenix_hook::image::Image;
use phoenix_sigs::locate::image_size;

/// The fit function's trampoline, which the shim jumps to otherwise.
static FIT: AtomicUsize = AtomicUsize::new(0);
/// Where the query builder's call to the fit function returns to.
static QUERY_RETURN: AtomicUsize = AtomicUsize::new(0);
/// Read by the shim as bytes.
static ON: AtomicBool = AtomicBool::new(false);
static CAPPED: AtomicBool = AtomicBool::new(false);
/// The most pixels a capped image loads, a 2000 by 1200 picture's.
static AREA_MOST: f64 = 2_400_000.0;
static READY: AtomicBool = AtomicBool::new(false);

pub fn install(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>) {
   let found = match crate::located::get("image_size::image_size", || image_size::image_size(ix)) {
      Ok(found) => found,
      Err(err) => {
         log::warn!("image size: {err}");
         return;
      },
   };
   QUERY_RETURN.store(found.query_return, Ordering::Release);
   // SAFETY: runs before Discord's threads, and the shim keeps the fit
   // function's ABI.
   let fit = unsafe {
      crate::hook::<usize>(image, found.fit, fit_shim as *const () as usize, "image fit")
   };
   let Some(fit) = fit else {
      return;
   };
   FIT.store(fit, Ordering::Release);
   READY.store(true, Ordering::Release);
   log::info!("image size: hooked @ {:#x}", found.fit);
}

pub fn ready() -> bool {
   READY.load(Ordering::Acquire)
}

/// Loads images at their own size while `original`, or at that size within
/// [`AREA_MOST`] while only `capped`.
pub fn enable(original: bool, capped: bool) {
   CAPPED.store(capped && !original, Ordering::Release);
   ON.store(original || capped, Ordering::Release);
}

/// `fit(size: rcx, bounds: rdx, scale: xmm2) -> (xmm0, xmm1)`. While on, a
/// call returning to the query builder with a known size (a nonzero tag
/// byte) gets that size back as two `f64`s, both scaled by the square root of
/// how far the area is past the cap when that is on.
#[unsafe(naked)]
extern "C" fn fit_shim() {
   core::arch::naked_asm!(
      "cmp byte ptr [rip + {on}], 0",
      "je 2f",
      "mov rax, qword ptr [rsp]",
      "cmp rax, qword ptr [rip + {query_return}]",
      "jne 2f",
      "cmp byte ptr [rcx], 0",
      "je 2f",
      "mov eax, dword ptr [rcx + 4]",
      "cvtsi2sd xmm0, rax",
      "mov eax, dword ptr [rcx + 8]",
      "cvtsi2sd xmm1, rax",
      "cmp byte ptr [rip + {capped}], 0",
      "je 3f",
      "movapd xmm2, xmm0",
      "mulsd xmm2, xmm1",
      "movsd xmm3, qword ptr [rip + {area_most}]",
      "ucomisd xmm2, xmm3",
      "jbe 3f",
      "divsd xmm3, xmm2",
      "sqrtsd xmm3, xmm3",
      "mulsd xmm0, xmm3",
      "mulsd xmm1, xmm3",
      "3:",
      "ret",
      "2:",
      "jmp qword ptr [rip + {original}]",
      on = sym ON,
      capped = sym CAPPED,
      area_most = sym AREA_MOST,
      query_return = sym QUERY_RETURN,
      original = sym FIT,
   );
}
