//! Gives the server list the whole height of the rail while the user panel is
//! laid out beside it.
//!
//! Discord lays the user panel across the rail and the channel column, so the
//! workspace takes the panel's height off the server list, unless a predicate
//! says the view has no panel. [`crate::user_panel`] moves the panel into the
//! channel column, which would leave that height empty under the list. The
//! predicate's call in the rail's height answers true for as long as the panel
//! is off the rail. Every layout asks again, so the list follows the window,
//! the sidebar's width and the panel without a reload.

use std::{
   ffi::c_void,
   sync::{
      Once,
      OnceLock,
   },
};

use phoenix_hook::image::Image;

/// `bool no_panel(&Workspace, &App)`.
type NoPanelFn = unsafe extern "C" fn(*const c_void, *const c_void) -> bool;

static NO_PANEL: OnceLock<NoPanelFn> = OnceLock::new();
static TOLD: Once = Once::new();

/// Hooks the predicate's call from [`crate::prepare`]. Where it isn't found,
/// the server list keeps Discord's height.
pub fn install(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>) {
   let site = match crate::located::RAIL_RESERVE.get(ix) {
      Ok(site) => site,
      Err(err) => {
         log::warn!("server list height: {err}, it stays Discord's");
         return;
      },
   };
   // SAFETY: runs from `prepare` before Discord's threads; the detour takes the
   // predicate's exact arguments and calls it through `NO_PANEL`.
   match unsafe { image.hook_call(site, &[], detour as *const () as usize) } {
      Ok(original) => {
         // SAFETY: the call's original target is the predicate, of `NoPanelFn`'s
         // signature.
         let _ = NO_PANEL.set(unsafe { std::mem::transmute::<usize, NoPanelFn>(original) });
         log::info!("server list height: hooked the user panel check @ {site:#x}");
      },
      Err(err) => log::warn!("server list height: user panel check @ {site:#x}: {err}"),
   }
}

unsafe extern "C" fn detour(workspace: *const c_void, cx: *const c_void) -> bool {
   if crate::user_panel::off_rail() {
      TOLD.call_once(|| log::info!("server list height: full, the user panel is beside it"));
      return true;
   }
   let no_panel = *NO_PANEL.wait();
   // SAFETY: forwards the predicate's own arguments.
   unsafe { no_panel(workspace, cx) }
}
