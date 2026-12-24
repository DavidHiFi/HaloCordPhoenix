//! Pure helpers for User Flags, kept apart so they can be tested without the host.

/// How a label looks.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
   Danger,
   Warning,
   Info,
   Positive,
}

impl Kind {
   pub const ALL: [Kind; 4] = [Kind::Danger, Kind::Warning, Kind::Info, Kind::Positive];

   pub fn name(self) -> &'static str {
      match self {
         Kind::Danger => "danger",
         Kind::Warning => "warning",
         Kind::Info => "info",
         Kind::Positive => "positive",
      }
   }

   /// The name shown in the command's list of kinds.
   pub fn title(self) -> &'static str {
      match self {
         Kind::Danger => "Danger",
         Kind::Warning => "Warning",
         Kind::Info => "Info",
         Kind::Positive => "Positive",
      }
   }

   pub fn parse(text: &str) -> Option<Kind> {
      let text = text.trim().to_lowercase();
      if text.is_empty() {
         return None;
      }
      Kind::ALL.into_iter().find(|kind| kind.name().starts_with(&text))
   }

   pub fn emoji(self) -> &'static str {
      match self {
         Kind::Danger => "\u{1F6D1}",
         Kind::Warning => "\u{26A0}\u{FE0F}",
         Kind::Info => "\u{2139}\u{FE0F}",
         Kind::Positive => "\u{2705}",
      }
   }

   /// 0xAARRGGBB, as upstream draws it.
   pub fn color(self) -> u32 {
      match self {
         Kind::Danger => 0xFFFF7473,
         Kind::Warning => 0xFFFFB02E,
         Kind::Info => 0xFF62A8FF,
         Kind::Positive => 0xFF62FF74,
      }
   }
}

/// A JSON string literal for `text`.
pub fn quote(text: &str) -> String {
   let mut out = String::with_capacity(text.len() + 2);
   out.push('"');
   for c in text.chars() {
      match c {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         c if u32::from(c) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(c))),
         c => out.push(c),
      }
   }
   out.push('"');
   out
}

/// The saved form: `{"<user id>": {"type": "<kind>", "text": "<label>"}}`, sorted by id.
pub fn encode(flags: &[(u64, Kind, String)]) -> String {
   let mut sorted: Vec<&(u64, Kind, String)> = flags.iter().collect();
   sorted.sort_by_key(|(id, _, _)| *id);
   let rows: Vec<String> = sorted
      .iter()
      .map(|(id, kind, text)| {
         format!("\"{id}\":{{\"type\":{},\"text\":{}}}", quote(kind.name()), quote(text))
      })
      .collect();
   format!("{{{}}}", rows.join(","))
}

/// The line drawn under a flagged person's messages.
pub fn label(kind: Kind, text: &str) -> String {
   format!("{} {text}", kind.emoji())
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn parses_kinds() {
      assert_eq!(Kind::parse("Danger"), Some(Kind::Danger));
      assert_eq!(Kind::parse("warn"), Some(Kind::Warning));
      assert_eq!(Kind::parse(""), None);
      assert_eq!(Kind::parse("nope"), None);
   }

   #[test]
   fn encodes() {
      let flags = [(2, Kind::Info, "say \"hi\"".to_owned()), (1, Kind::Danger, "x".to_owned())];
      assert_eq!(
         encode(&flags),
         r#"{"1":{"type":"danger","text":"x"},"2":{"type":"info","text":"say \"hi\""}}"#
      );
      assert_eq!(encode(&[]), "{}");
   }

   #[test]
   fn labels() {
      assert_eq!(label(Kind::Positive, "helpful"), "\u{2705} helpful");
   }
}
