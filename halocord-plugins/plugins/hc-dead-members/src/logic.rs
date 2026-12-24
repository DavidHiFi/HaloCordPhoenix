//! What to draw beside someone who left the server. No host calls, so it tests on the host.

/// Whether the cache says a message's author is still in its server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
   /// Still a member, or there is no server (DMs, webhooks).
   Stays,
   /// Not in the server's member list.
   Left,
   /// Not read yet.
   Unknown,
}

/// The red cross the original draws after the name of someone who left.
#[must_use]
pub fn mark(standing: Standing) -> Option<String> {
   (standing == Standing::Left).then(|| "✕".to_owned())
}

/// `name` with a line through every letter.
#[must_use]
pub fn struck(name: &str) -> String {
   name.chars().flat_map(|letter| [letter, '\u{0336}']).collect()
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn strikes_every_letter() {
      assert_eq!(struck("Al"), "A\u{0336}l\u{0336}");
      assert_eq!(struck(""), "");
   }

   #[test]
   fn marks() {
      assert_eq!(mark(Standing::Stays), None);
      assert_eq!(mark(Standing::Unknown), None);
      assert_eq!(mark(Standing::Left).unwrap(), "✕");
   }
}
