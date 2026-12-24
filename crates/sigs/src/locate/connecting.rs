//! The spinner Discord shows while it starts and connects.

use crate::{
   Found,
   index::Index,
};

/// `app_spinner(sret, holiday, app)`, which returns an `AnyElement`: a one
/// colour picture of Discord's mark in a 200 px box.
///
/// Both it and the email link page's copy name the two spinners and load the
/// picture they are cut from; only the loading screen, which shows the "Did
/// you know" tips, calls this one. The screen may build its spinner and its
/// tips in a function each, both called by the same one.
pub fn app_spinner(ix: &Index<'_>) -> Found<usize> {
   let screens = ix.literal(b"LOADING_DID_YOU_KNOW");
   Ok(ix.literal(b"features_ui/connecting/app_spinner_mask.webp")
      .and(&ix.literal(b"app-spinner:standard"))
      .and(&ix.literal(b"app-spinner:holiday"))
      .filter(|func| {
         func.callers().iter().any(|caller| {
            screens.iter().any(|screen| {
               screen.start == caller.start
                  || screen
                     .callers()
                     .iter()
                     .any(|whole| whole.calls().contains(&caller.start))
            })
         })
      })
      .one("app_spinner")?
      .start)
}
