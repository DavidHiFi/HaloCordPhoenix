//! Where Compose Mode's button sits, as in TestCord's plugin: beside the message box
//! only when "Show the button" is on, in the header when that is picked, else nowhere.

/// Where the toggle button goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
   /// Beside the message box (`chatbar` in the original).
   Composer,
   /// In the channel header (`headerbar` or `channeltoolbar`; Sunbird has one header bar).
   Header,
   /// No button.
   Hidden,
}

/// The button's spot for a location setting and the show-button switch, like the original:
/// the message-box button needs the switch, the header buttons do not look at it.
#[must_use]
pub fn spot(location: &str, show_button: bool) -> Spot {
   match location {
      "chatbar" if show_button => Spot::Composer,
      "headerbar" | "channeltoolbar" => Spot::Header,
      _ => Spot::Hidden,
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn spots_follow_the_original() {
      assert_eq!(spot("chatbar", true), Spot::Composer);
      assert_eq!(spot("chatbar", false), Spot::Hidden);
      assert_eq!(spot("headerbar", false), Spot::Header);
      assert_eq!(spot("channeltoolbar", true), Spot::Header);
      assert_eq!(spot("disabled", true), Spot::Hidden);
      assert_eq!(spot("elsewhere", true), Spot::Hidden);
   }
}
