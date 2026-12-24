//! The size Discord asks its media proxy to scale an image to, which the
//! `original-images` tweak drops.
//!
//! One function builds a media proxy image's query: `format=webp`,
//! `quality=lossless`, `width=W&height=H` and `animated=true`. It gets the
//! image's own size as `Option<(u32, u32)>` and asks a fit function
//! `fit(size: &Option<(u32, u32)>, bounds: &Bounds, scale: f32) -> (f64, f64)`
//! what size to draw it at. When the answer is the image's own size it leaves
//! `width` and `height` out, and the proxy sends the image as uploaded.
//!
//! The fit function can have one other caller, a small wrapper that sizes an
//! image in layout. Only the builder's call is answered, by its return
//! address.

use phoenix_hook::pattern::Pattern;

use crate::{
   Found,
   index::{
      Index,
      Isa,
   },
};

/// x86-64 `call rel32`.
const CALL_REL32: u8 = 0xE8;
const CALL_REL32_LEN: usize = 5;

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct ImageSize {
   /// `fit(size: rcx, bounds: rdx, scale: xmm2) -> (xmm0, xmm1)`, where
   /// `size` is `Option<(u32, u32)>` with its tag in the first byte and the
   /// width and height at offsets 4 and 8.
   pub fit:          usize,
   /// Where the query builder's call to `fit` returns to.
   pub query_return: usize,
}

pub fn image_size(ix: &Index<'_>) -> Found<ImageSize> {
   if ix.isa != (Isa::X86_64 { win64: true }) {
      return Err("Windows x86-64 only".to_owned());
   }
   // cmp byte ptr [rcx], 0; cmovne edx, [rcx+8]; cmovne eax, [rcx+4]
   const OWN_SIZE: Pattern = Pattern::new("80 39 00 0F 45 51 08 0F 45 41 04");
   let queries = ix.literal(b"&height=");
   let mut fits = Vec::new();
   for fit in ix.funcs(ix.image.scan(OWN_SIZE)).iter() {
      for query in queries.iter() {
         fits.extend(
            query
               .calls_at()
               .into_iter()
               .filter(|&(_, callee)| callee == fit.start),
         );
      }
   }
   fits.sort_unstable();
   fits.dedup();
   let (site, fit) = crate::one("image fit", &fits)?;
   if ix.image.read(site, 1) != Some(&[CALL_REL32][..]) {
      return Err(format!("{site:#x} is no near call"));
   }
   Ok(ImageSize {
      fit,
      query_return: site + CALL_REL32_LEN,
   })
}
