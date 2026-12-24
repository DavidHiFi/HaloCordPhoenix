//! Formats profile colours for the clipboard. No host calls, so it tests on the host.

/// How the two colours are written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
   /// `Primary-color #aabbcc, Secondary-Color #ddeeff`, as HaloCord wrote it.
   Labelled,
   /// `#aabbcc, #ddeeff`
   Hex,
   /// `rgb(170, 187, 204), rgb(221, 238, 255)`
   Rgb,
}

/// `0xAABBCC` as `#aabbcc`.
#[must_use]
pub fn hex(color: u32) -> String {
   format!("#{:06x}", color & 0x00FF_FFFF)
}

fn rgb(color: u32) -> String {
   format!("rgb({}, {}, {})", (color >> 16) & 0xFF, (color >> 8) & 0xFF, color & 0xFF)
}

/// The clipboard text for a profile's two theme colours.
#[must_use]
pub fn text(primary: u32, secondary: u32, format: Format) -> String {
   match format {
      Format::Labelled => format!("Primary-color {}, Secondary-Color {}", hex(primary), hex(secondary)),
      Format::Hex => format!("{}, {}", hex(primary), hex(secondary)),
      Format::Rgb => format!("{}, {}", rgb(primary), rgb(secondary)),
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn formats() {
      assert_eq!(text(0x00AA_BBCC, 0x0000_0001, Format::Labelled), "Primary-color #aabbcc, Secondary-Color #000001");
      assert_eq!(text(0x00AA_BBCC, 0x0000_0001, Format::Hex), "#aabbcc, #000001");
      assert_eq!(text(0x00AA_BBCC, 0x0000_0001, Format::Rgb), "rgb(170, 187, 204), rgb(0, 0, 1)");
   }
}
