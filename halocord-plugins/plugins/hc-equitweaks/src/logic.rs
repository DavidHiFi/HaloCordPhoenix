//! The text and number rules, with no Sunbird calls, so they test on the host.

/// How Discord rates the account, as its Account Standing page shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
   AllGood,
   Limited,
   VeryLimited,
   AtRisk,
   Suspended,
}

impl Standing {
   /// Discord's own numbers. Anything unknown counts as fine, as in the original.
   #[must_use]
   pub const fn from_state(state: Option<u64>) -> Self {
      match state {
         Some(200) => Self::Limited,
         Some(300) => Self::VeryLimited,
         Some(400) => Self::AtRisk,
         Some(500) => Self::Suspended,
         _ => Self::AllGood,
      }
   }

   #[must_use]
   pub const fn label(self) -> &'static str {
      match self {
         Self::AllGood => "All good!",
         Self::Limited => "Limited",
         Self::VeryLimited => "Very limited",
         Self::AtRisk => "At risk",
         Self::Suspended => "Suspended",
      }
   }
}

/// `text` with every `*`, `+` or `-` list marker escaped, or `None` when it has none.
#[must_use]
pub fn no_bullets(text: &str) -> Option<String> {
   let mut changed = false;
   let lines: Vec<String> = text
      .split('\n')
      .map(|line| {
         let body = line.trim_start();
         let indent = &line[..line.len() - body.len()];
         let Some(mark) = body.chars().next().filter(|mark| "*+-".contains(*mark)) else {
            return line.to_owned();
         };
         let item = body[1..].trim_start();
         if item.len() + 1 == body.len() {
            return line.to_owned();
         }
         changed = true;
         format!("{indent}\\{mark} {item}")
      })
      .collect();
   changed.then(|| lines.join("\n"))
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn list_markers_are_escaped() {
      assert_eq!(no_bullets("- a\n  *   b\n+ c").as_deref(), Some("\\- a\n  \\* b\n\\+ c"));
      for text in ["a - b", "-a", "**bold**", "", "1. a"] {
         assert_eq!(no_bullets(text), None, "{text:?}");
      }
   }

   #[test]
   fn standing_follows_discords_numbers() {
      assert_eq!(Standing::from_state(Some(100)).label(), "All good!");
      assert_eq!(Standing::from_state(Some(300)), Standing::VeryLimited);
      assert_eq!(Standing::from_state(None), Standing::AllGood);
   }
}
