//! The spinner Discord shows while it starts and connects.

use crate::{
   Found,
   index::Index,
};

/// `app_spinner(sret, holiday, app)`, which returns an `AnyElement`: a one
/// colour picture of Discord's mark in a 200 px box.
///
/// It is the one function that names both spinners and loads the picture they
/// are cut from. Another view names them for a test id only.
pub fn app_spinner(ix: &Index<'_>) -> Found<usize> {
   Ok(ix.literal(b"features_ui/connecting/app_spinner_mask.webp")
      .and(&ix.literal(b"app-spinner:standard"))
      .and(&ix.literal(b"app-spinner:holiday"))
      .one("app_spinner")?
      .start)
}
