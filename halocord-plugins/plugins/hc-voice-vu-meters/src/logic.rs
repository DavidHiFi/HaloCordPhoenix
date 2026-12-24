//! How the meters are asked for: Sunbird measures and draws them itself, and a piece of text tells
//! it how they look.

/// Whose meters show a peak number, as Sunbird reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Who {
   Nobody,
   All,
   Me,
   Others,
}

/// What the settings say about a meter.
#[derive(Clone, Copy, Debug)]
pub struct Look {
   pub floor:    f64,
   pub peak:     bool,
   pub me:       bool,
   pub deafened: bool,
   pub avatar:   bool,
   /// One of the nine spots on a tile, like `top-left` or `center`.
   pub spot:     &'static str,
   pub height:   f64,
   pub number:   Who,
   pub fps:      u32,
}

/// The text Sunbird draws a meter in place of.
pub fn spec(look: Look) -> String {
   let place = if look.avatar { "avatar" } else { "background" };
   // Builds from before the nine spots only know the two sides.
   let side = if look.spot.ends_with("left") { "left" } else { "right" };
   let floor = whole(look.floor, -80.0, -20.0, -60.0);
   let height = whole(look.height, 25.0, 100.0, 50.0);
   let (peak, me) = (u8::from(look.peak), u8::from(look.me));
   let deaf = u8::from(look.deafened);
   let number = match look.number {
      Who::Nobody => "none",
      Who::All => "all",
      Who::Me => "self",
      Who::Others => "others",
   };
   let (spot, fps) = (look.spot, look.fps);
   format!(
      "sunbird:voice-meter?side={side}&at={spot}&place={place}&height={height}&floor={floor}\
       &peak={peak}&number={number}&self={me}&deaf={deaf}&fps={fps}"
   )
}

/// `value` as a whole number between `low` and `high`, `fallback` when it is no number.
fn whole(value: f64, low: f64, high: f64, fallback: f64) -> f64 {
   if value.is_finite() { value.clamp(low, high).round() } else { fallback }
}

#[cfg(test)]
mod tests {
   use super::*;

   const PLAIN: Look = Look {
      floor:    -60.0,
      peak:     true,
      me:       true,
      deafened: false,
      avatar:   false,
      spot:     "right",
      height:   50.0,
      number:   Who::All,
      fps:      30,
   };

   #[test]
   fn the_defaults_match_the_original() {
      assert_eq!(
         spec(PLAIN),
         "sunbird:voice-meter?side=right&at=right&place=background&height=50&floor=-60&peak=1\
          &number=all&self=1&deaf=0&fps=30"
      );
   }

   #[test]
   fn every_setting_reaches_the_text() {
      let look = Look {
         floor:    -40.0,
         peak:     false,
         me:       false,
         deafened: true,
         avatar:   true,
         spot:     "top-left",
         height:   75.0,
         number:   Who::Others,
         fps:      15,
      };
      assert_eq!(
         spec(look),
         "sunbird:voice-meter?side=left&at=top-left&place=avatar&height=75&floor=-40&peak=0\
          &number=others&self=0&deaf=1&fps=15"
      );
   }

   #[test]
   fn odd_numbers_stay_in_range() {
      let text = spec(Look { floor: f64::NAN, height: 900.0, ..PLAIN });
      assert!(text.contains("&height=100&floor=-60&"));
      assert!(spec(Look { floor: -5.0, ..PLAIN }).contains("&floor=-20&"));
   }
}
