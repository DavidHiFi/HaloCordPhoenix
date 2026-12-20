//! Space for plugin actions ahead of the microphone. The remaining actions
//! use the full-width wrapping row above the account.

#[derive(Clone, Copy)]
pub(super) struct InlineSpace {
   remaining:   f32,
   pitch:       f32,
   native_side: Option<f32>,
}

impl InlineSpace {
   pub(super) const EMPTY: Self = Self {
      remaining:   -1.0,
      pitch:       0.0,
      native_side: None,
   };

   /// The sidebar is measured at 100% zoom. Buttons and gaps use rems so this
   /// decision stays the same at fractional DPI and Discord zoom.
   pub(super) fn new(
      sidebar_px: Option<f32>,
      rail_px: f32,
      button: f32,
      gap: f32,
      native_button: Option<f32>,
      chevrons_hidden: bool,
   ) -> Self {
      // Keep room for the profile pill (avatar and a little text), the panel
      // and sidebar insets, and the gap before the control group.
      const PROFILE_AND_INSETS_PX: f32 = 88.0;
      const PX_PER_REM: f32 = 16.0;
      const STOCK_BUTTON: f32 = 2.25;
      const STOCK_PAIR_GAP: f32 = 0.5;
      const DEVICE_ARROW: f32 = 1.25;
      // Budget for the channel column even on builds that still draw across
      // the rail. Before measurement, keep the account actions above.
      let available = (sidebar_px.unwrap_or(0.0) - rail_px - PROFILE_AND_INSETS_PX) / PX_PER_REM;
      let custom_width = |side| 3.0 * side + 2.0 * gap;
      let native_side =
         native_button.filter(|&side| chevrons_hidden && custom_width(side) <= available);
      let stock_controls = 3.0 * STOCK_BUTTON + 2.0 * STOCK_PAIR_GAP;
      let native = if chevrons_hidden {
         native_side.map_or(stock_controls, custom_width)
      } else {
         stock_controls + 2.0 * DEVICE_ARROW
      };
      Self {
         remaining: available - native,
         pitch: button + gap,
         native_side,
      }
   }

   /// Preserve the stock native boxes if the requested size would overflow.
   pub(super) fn native_side(self) -> Option<f32> {
      self.native_side
   }

   pub(super) fn place(&mut self) -> bool {
      // This includes the gap before the native mic for the last plugin
      // button, just like the inline row's right padding.
      if self.remaining < self.pitch {
         return false;
      }
      self.remaining -= self.pitch;
      true
   }
}

#[cfg(test)]
mod tests {
   use super::InlineSpace;

   #[test]
   fn account_capacity_changes_at_the_second_buttons_exact_boundary() {
      for (sidebar, expected) in [(279.0, 1), (280.0, 2), (281.0, 2), (600.0, 10)] {
         let mut space = InlineSpace::new(Some(sidebar), 0.0, 2.0, 0.5, Some(2.0), true);
         assert_eq!((0..16).filter(|_| space.place()).count(), expected);
      }
   }

   #[test]
   fn narrow_column_leaves_room_for_both_device_menus() {
      let mut menus = InlineSpace::new(Some(352.0), 72.0, 2.0, 0.5, Some(2.0), false);
      let mut no_menus = InlineSpace::new(Some(352.0), 72.0, 2.0, 0.5, Some(2.0), true);
      assert_eq!((0..16).filter(|_| menus.place()).count(), 0);
      assert_eq!((0..16).filter(|_| no_menus.place()).count(), 2);
   }

   #[test]
   fn wider_buttons_and_gaps_consume_more_of_the_inline_row() {
      let mut compact = InlineSpace::new(Some(360.0), 0.0, 2.0, 0.25, Some(2.0), true);
      let mut large = InlineSpace::new(Some(360.0), 0.0, 3.0, 0.75, Some(3.0), true);
      assert_eq!((0..16).filter(|_| compact.place()).count(), 4);
      assert_eq!((0..16).filter(|_| large.place()).count(), 1);
   }

   #[test]
   fn oversized_preferences_keep_native_controls_at_stock_size() {
      let narrow = InlineSpace::new(Some(352.0), 72.0, 6.0, 6.0, Some(6.0), true);
      let wide = InlineSpace::new(Some(680.0), 72.0, 6.0, 6.0, Some(6.0), true);
      assert_eq!(narrow.native_side(), None);
      assert_eq!(wide.native_side(), Some(6.0));
   }

   #[test]
   fn unmeasured_and_tiny_columns_put_every_action_above() {
      for width in [None, Some(160.0)] {
         let mut space = InlineSpace::new(width, 72.0, 2.0, 0.5, Some(2.0), true);
         assert!((0..16).all(|_| !space.place()));
      }
      let mut no_anchor = InlineSpace::EMPTY;
      assert!(!no_anchor.place());
   }
}
