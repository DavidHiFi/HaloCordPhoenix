//! Which part of the message box is a user id, and the mention it becomes.

/// The selected text, trimmed, when it reads as a user id: 15 to 21 digits.
#[must_use]
pub fn picked_id(text: &str, start: u32, end: u32) -> Option<&str> {
   let (from, to) = (start.min(end) as usize, start.max(end) as usize);
   let picked = text.get(from..to)?.trim();
   let digits = (15..=21).contains(&picked.len()) && picked.bytes().all(|byte| byte.is_ascii_digit());
   digits.then_some(picked)
}

/// What the button types over the id.
#[must_use]
pub fn mention(id: &str, trailing_space: bool) -> String {
   let space = if trailing_space { " " } else { "" };
   format!("<@{id}>{space}")
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn takes_a_selected_id() {
      let text = "hey 123456789012345678 look";
      assert_eq!(picked_id(text, 4, 22), Some("123456789012345678"));
      assert_eq!(picked_id(text, 22, 4), Some("123456789012345678"));
   }

   #[test]
   fn trims_the_double_click_space() {
      assert_eq!(picked_id("123456789012345678 ", 0, 19), Some("123456789012345678"));
   }

   #[test]
   fn ignores_other_text() {
      assert_eq!(picked_id("12345", 0, 5), None);
      assert_eq!(picked_id("hello there friend", 0, 18), None);
      assert_eq!(picked_id("1234567890123456789012", 0, 22), None);
      assert_eq!(picked_id("abc", 1, 1), None);
      assert_eq!(picked_id("é", 0, 1), None);
   }

   #[test]
   fn builds_the_mention() {
      assert_eq!(mention("42", true), "<@42> ");
      assert_eq!(mention("42", false), "<@42>");
   }
}
