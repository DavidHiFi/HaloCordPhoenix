/// Discord's message length limit without Nitro.
pub const LIMIT: usize = 2000;

/// The message with the signature line added, or `None` when there is nothing to sign, the
/// signature is empty, it is already there, or the result would be too long to send.
pub fn sign(text: &str, header: &str, name: &str, limit: usize) -> Option<String> {
   let name = name.trim();
   if text.trim().is_empty() || name.is_empty() {
      return None;
   }
   let header = header.trim();
   let line = if header.is_empty() {
      name.to_owned()
   } else {
      format!("{header} {name}")
   };
   if text.trim_end().ends_with(&line) {
      return None;
   }
   let signed = format!("{text}\n{line}");
   (signed.chars().count() <= limit).then_some(signed)
}

#[cfg(test)]
mod tests {
   use super::{
      LIMIT,
      sign,
   };

   #[test]
   fn adds_line() {
      assert_eq!(sign("hi", ">", "a chronic discord user", LIMIT).as_deref(), Some("hi\n> a chronic discord user"));
   }

   #[test]
   fn empty_header() {
      assert_eq!(sign("hi", "", "me", LIMIT).as_deref(), Some("hi\nme"));
   }

   #[test]
   fn skips_empty_and_repeat() {
      assert_eq!(sign("  ", ">", "me", LIMIT), None);
      assert_eq!(sign("hi", ">", "  ", LIMIT), None);
      assert_eq!(sign("hi\n> me", ">", "me", LIMIT), None);
   }

   #[test]
   fn too_long() {
      assert_eq!(sign(&"x".repeat(1999), ">", "me", LIMIT), None);
   }
}
