//! The toolbox menu: which rows show, in which order.

/// One row of the menu.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Row {
   Plugins,
   Themes,
   ThemesFolder,
}

impl Row {
   #[must_use]
   pub const fn label(self) -> &'static str {
      match self {
         Self::Plugins => "Plugins",
         Self::Themes => "Manage Themes",
         Self::ThemesFolder => "Open Themes Folder",
      }
   }

   /// A Mana icon name.
   #[must_use]
   pub const fn icon(self) -> &'static str {
      match self {
         Self::Plugins => "PuzzlePiece",
         Self::Themes => "PaintPalette",
         Self::ThemesFolder => "Folder",
      }
   }
}

#[must_use]
pub fn rows(plugins: bool) -> Vec<Row> {
   let mut rows = vec![Row::Themes, Row::ThemesFolder];
   if plugins {
      rows.insert(0, Row::Plugins);
   }
   rows
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn plugins_come_first() {
      assert_eq!(rows(true), [Row::Plugins, Row::Themes, Row::ThemesFolder]);
   }

   #[test]
   fn plugins_can_be_hidden() {
      assert_eq!(rows(false), [Row::Themes, Row::ThemesFolder]);
   }

   #[test]
   fn every_row_has_its_own_words() {
      let rows = rows(true);
      for (at, row) in rows.iter().enumerate() {
         assert!(!row.label().is_empty() && !row.icon().is_empty());
         assert!(rows.iter().skip(at + 1).all(|other| other.label() != row.label()));
      }
   }
}
