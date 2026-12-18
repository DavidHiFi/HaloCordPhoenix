//! Fits the channel and DM lists and the account row around the user panel stack,
//! from the ids Discord names their elements with.
//!
//! The stack floats one gutter above the sidebar's foot while Discord keeps
//! only the stack's height free under the channel list, so the list's last
//! row ran under the stack's top. The list gets that gutter back as bottom
//! padding, which GPUI counts in how far it scrolls.
//!
//! With the device menu arrows hidden, the mic, headset and gear sit in
//! boxes of their own sizes. They get TestCord's Panel Layout boxes and gaps
//! instead. The gaps are right padding in the mic and headset wrappers,
//! which draw nothing, so each button's own background stays one box.

use std::sync::Once;

use crate::{
   gpui::{
      self,
      RawDiv,
      zoomed,
   },
   panel_tune::Tune,
};

/// `AlignItems::Center` and `JustifyContent::Center`.
const CENTER: u8 = 4;
/// The server channel list's box and the DM list's, whose bottoms meet the
/// stack.
const LISTS: [&[u8]; 2] = [b"channel-list-box", b"dm-list-box"];
/// The mic and headset, each a button and its hidden arrow.
const PAIRS: [&[u8]; 2] = [b"account-input-pair", b"account-output-pair"];
/// The mic and headset buttons inside their pairs.
const BUTTONS: [&[u8]; 2] = [b"user-panel-mute", b"user-panel-deafen"];
/// The gear's wrapper and its button.
const GEAR: &[u8] = b"user-panel-settings";
const GEAR_BUTTON: &[u8] = b"settings-button";

/// What a named element becomes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fit {
   List,
   Pair,
   Button,
   Gear,
}

/// Which fit `id` takes. `account` is whether the account row's arrows are
/// hidden and the user panel is rendering.
pub fn fit_for(id: &[u8], account: bool) -> Option<Fit> {
   if LISTS.contains(&id) {
      return Some(Fit::List);
   }
   if !account {
      return None;
   }
   if PAIRS.contains(&id) {
      Some(Fit::Pair)
   } else if BUTTONS.contains(&id) || id == GEAR_BUTTON {
      Some(Fit::Button)
   } else if id == GEAR {
      Some(Fit::Gear)
   } else {
      None
   }
}

/// Whether `Div::id` named an element in the account row while its arrows
/// are hidden.
pub fn account_row() -> bool {
   crate::user_panel::inside() && crate::composer::buttons::chevrons_hidden()
}

/// Fits the element `Div::id` just named `id`, when it is one of ours.
pub fn named(id: &[u8], div: *mut RawDiv, account: bool) {
   if let Some(fit) = fit_for(id, account) {
      apply(fit, div);
   }
}

/// Gives the div `Div::id` just returned its `fit`.
pub fn apply(fit: Fit, div: *mut RawDiv) {
   if div.is_null() {
      return;
   }
   let tune = crate::panel_tune::get();
   // SAFETY: `div` is the live div `Div::id` just returned.
   let div = unsafe { &mut *div };
   match fit {
      Fit::List => list(div, &tune),
      Fit::Pair => pair(div, &tune),
      Fit::Gear => square(div, &tune, true),
      Fit::Button => square(div, &tune, false),
   }
}

/// The room a mic or headset wrapper adds on its right.
fn lead(tune: &Tune) -> f32 {
   (tune.account_gap - tune.account_own_gap).max(0.0)
}

/// Pads the bottom of the channel list by the stack's gutter, so its last
/// row clears the stack.
fn list(div: &mut RawDiv, tune: &Tune) {
   static TOLD: Once = Once::new();
   if !crate::user_panel::hooked() || crate::sidebar::collapsed() {
      return;
   }
   let room = crate::user_panel::gutter() + tune.list_gap;
   gpui::style_div(div, |s| {
      let was = s.px(s.at.padding[2]);
      s.length(s.at.padding[2], zoomed(room));
      TOLD.call_once(|| {
         log::info!(
            "lists: {room} px of bottom padding clear the user panel (Discord had {was:?})"
         );
      });
   });
}

/// A mic or headset wrapper: at least a box wide, then the gap on its
/// right. It grows when the account buttons join the mic's.
fn pair(div: &mut RawDiv, tune: &Tune) {
   let side = tune.account_box;
   if side <= 0.0 {
      return;
   }
   let right = lead(tune);
   gpui::style_div(div, |s| {
      s.length(s.at.min_size[0], zoomed(side + right));
      s.length(s.at.min_size[1], zoomed(side));
      s.length(s.at.padding[1], zoomed(right));
      s.set(s.at.align_items, CENTER);
      s.float(s.at.flex_shrink, 0.0);
      shift(s, tune);
   });
}

/// A button, or the gear's wrapper, exactly a box in size with its icon
/// centred.
fn square(div: &mut RawDiv, tune: &Tune, moved: bool) {
   static TOLD: Once = Once::new();
   let side = tune.account_box;
   if side <= 0.0 {
      return;
   }
   gpui::style_div(div, |s| {
      s.lengths(&s.at.size, zoomed(side));
      s.lengths(&s.at.min_size, zoomed(side));
      s.lengths(&s.at.max_size, zoomed(side));
      s.set(s.at.justify_content, CENTER);
      s.set(s.at.align_items, CENTER);
      s.float(s.at.flex_shrink, 0.0);
      if moved {
         shift(s, tune);
      }
   });
   TOLD.call_once(|| {
      log::info!(
         "user panel: mic, headset and gear in {side} px boxes {} px apart",
         lead(tune) + tune.account_own_gap
      );
   });
}

/// Moves the three boxes right without changing the row's layout.
fn shift(s: &gpui::Style, tune: &Tune) {
   if tune.account_shift > 0.0 {
      s.length(s.at.inset[3], zoomed(tune.account_shift));
   }
}

#[cfg(test)]
mod tests {
   use super::{
      Fit,
      fit_for,
      lead,
   };
   use crate::panel_tune::Tune;

   #[test]
   fn the_channel_and_dm_lists_fit_whatever_renders() {
      assert_eq!(fit_for(b"channel-list-box", false), Some(Fit::List));
      assert_eq!(fit_for(b"channel-list-box", true), Some(Fit::List));
      assert_eq!(fit_for(b"dm-list-box", false), Some(Fit::List));
   }

   #[test]
   fn account_boxes_fit_only_in_the_account_row() {
      assert_eq!(fit_for(b"account-input-pair", false), None);
      assert_eq!(fit_for(b"account-output-pair", true), Some(Fit::Pair));
      assert_eq!(fit_for(b"user-panel-deafen", true), Some(Fit::Button));
      assert_eq!(fit_for(b"settings-button", true), Some(Fit::Button));
      assert_eq!(fit_for(b"user-panel-settings", true), Some(Fit::Gear));
      assert_eq!(fit_for(b"user-panel-mute-chevron", true), None);
   }

   #[test]
   fn the_wrappers_pad_only_what_discord_does_not_already_leave() {
      let tune = Tune::parse("account_gap=6\naccount_own_gap=2");
      assert!((lead(&tune) - 4.0).abs() < f32::EPSILON);
      let tune = Tune::parse("account_gap=1\naccount_own_gap=3");
      assert!(lead(&tune).abs() < f32::EPSILON);
   }
}
