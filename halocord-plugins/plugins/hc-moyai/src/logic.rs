//! Counting moyai in messages, as Equicord's Moyai does: the moai emoji
//! itself plus custom emojis whose name holds moyai or moai, at most 10.

/// The most booms one message can set off.
pub const MOST: usize = 10;
/// Milliseconds between booms from one message.
pub const SPACING_MS: u32 = 300;

/// The loader state that says whether Discord's window is in front.
pub const FOCUS_STATE: &str = "window-focused";

/// Whether to skip a boom: only when booms in the background are off and the loader says the
/// window is not in front. An unknown answer still booms.
#[must_use]
pub fn stays_quiet(trigger_when_unfocused: bool, focused: Option<&str>) -> bool {
   !trigger_when_unfocused && focused == Some("false")
}

/// Whether an emoji name asks for a boom: the moai emoji, or a name holding
/// moyai or moai, any case.
#[must_use]
pub fn is_moyai_name(name: &str) -> bool {
   let lower = name.to_lowercase();
   lower == "🗿" || lower.contains("moyai") || lower.contains("moai")
}

/// How many moyai a message holds, capped at `MOST`.
#[must_use]
pub fn count_moyai(content: &str) -> usize {
   let plain = content.matches('🗿').count();
   (plain + custom_moyai(content)).min(MOST)
}

/// Custom moyai emojis written as `<:name:id>` or `<a:name:id>` with a
/// 17 to 20 digit id and moyai or moai in the name.
fn custom_moyai(content: &str) -> usize {
   let bytes = content.as_bytes();
   let mut found = 0;
   let mut at = 0;
   while at < bytes.len() {
      if bytes[at] == b'<' && let Some(end) = custom_at(&content[at..]) {
         found += 1;
         at += end;
         continue;
      }
      at += 1;
   }
   found
}

/// The length of the custom moyai emoji at the start of `text`, if any.
fn custom_at(text: &str) -> Option<usize> {
   let mut rest = text.strip_prefix('<')?;
   if let Some(tail) = rest.strip_prefix("a:") {
      rest = tail;
   } else if let Some(tail) = rest.strip_prefix(':') {
      rest = tail;
   }
   let name_len = rest
      .bytes()
      .take_while(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
      .count();
   if name_len == 0 || !is_moyai_name(&rest[..name_len]) {
      return None;
   }
   let after = rest[name_len..].strip_prefix(':')?;
   let digits = after.bytes().take_while(|byte| byte.is_ascii_digit()).count();
   if !(17..=20).contains(&digits) || after.as_bytes().get(digits) != Some(&b'>') {
      return None;
   }
   Some(text.len() - rest.len() + name_len + 1 + digits + 1)
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn booms_in_the_background_unless_turned_off() {
      assert!(!stays_quiet(true, Some("false")));
      assert!(stays_quiet(false, Some("false")));
      assert!(!stays_quiet(false, Some("true")));
      assert!(!stays_quiet(false, None));
   }

   #[test]
   fn names() {
      assert!(is_moyai_name("🗿"));
      assert!(is_moyai_name("MOYAI"));
      assert!(is_moyai_name("party_moai_thing"));
      assert!(!is_moyai_name("stone"));
   }

   #[test]
   fn counts() {
      assert_eq!(count_moyai("plain text"), 0);
      assert_eq!(count_moyai("🗿🗿 boom"), 2);
      assert_eq!(count_moyai("<:moyai:123456789012345678>"), 1);
      assert_eq!(count_moyai("<a:MOAI:12345678901234567>"), 1);
      assert_eq!(count_moyai("<:other:123456789012345678>"), 0);
      assert_eq!(count_moyai("<:moyai:123>"), 0);
      assert_eq!(count_moyai("🗿".repeat(20).as_str()), MOST);
   }
}
