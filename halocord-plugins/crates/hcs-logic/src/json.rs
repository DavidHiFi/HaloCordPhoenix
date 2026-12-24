//! Building small JSON bodies by hand, since plugins carry no serde.

use std::fmt::Write as _;

/// `text` as a quoted JSON string.
#[must_use]
pub fn string(text: &str) -> String {
   let mut out = String::with_capacity(text.len() + 2);
   out.push('"');
   for ch in text.chars() {
      match ch {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         ch if u32::from(ch) < 0x20 => {
            let _ = write!(out, "\\u{:04x}", u32::from(ch));
         },
         ch => out.push(ch),
      }
   }
   out.push('"');
   out
}

/// An object from `(key, raw JSON)` pairs, in order.
#[must_use]
pub fn object<'a, I>(fields: I) -> String
where
   I: IntoIterator<Item = (&'a str, String)>,
{
   let body = fields
      .into_iter()
      .map(|(key, value)| format!("{}:{value}", string(key)))
      .collect::<Vec<_>>()
      .join(",");
   format!("{{{body}}}")
}

/// An array of raw JSON values.
#[must_use]
pub fn array<I>(items: I) -> String
where
   I: IntoIterator<Item = String>,
{
   format!("[{}]", items.into_iter().collect::<Vec<_>>().join(","))
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn escapes() {
      assert_eq!(string("a\"b\\c\nd\u{1}"), r#""a\"b\\c\nd\u0001""#);
      assert_eq!(string("héllo"), "\"héllo\"");
   }

   #[test]
   fn builds() {
      let body = object([("a", string("x")), ("b", "1".to_owned())]);
      assert_eq!(body, r#"{"a":"x","b":1}"#);
      assert_eq!(array(["1".to_owned(), "2".to_owned()]), "[1,2]");
      assert_eq!(object(std::iter::empty()), "{}");
   }
}
