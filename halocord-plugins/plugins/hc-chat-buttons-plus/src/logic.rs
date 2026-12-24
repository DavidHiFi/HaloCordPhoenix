//! ChatButtonsPlus's icon checks and post body, as in TestCord's plugin. Your saved
//! icon drawings are held to the original's rules: no scripts or handlers, and a
//! drawing shape must be in there.

/// Whether a saved icon drawing is allowed, by the original's checks: empty is fine,
/// dangerous tags and handlers are not, and the rest must hold a drawing shape.
#[must_use]
pub fn valid_svg(svg: &str) -> bool {
   let trimmed = svg.trim();
   if trimmed.is_empty() {
      return true;
   }
   let lower = trimmed.to_lowercase();
   const DANGER: &[&str] = &[
      "<script", "javascript:", "<iframe", "<object", "<embed", "<link", "<meta",
   ];
   if DANGER.iter().any(|bad| lower.contains(bad)) {
      return false;
   }
   if has_handler(&lower) {
      return false;
   }
   trimmed.contains('<')
      && ["path", "svg", "circle", "rect", "polygon", "<g"]
         .iter()
         .any(|shape| trimmed.contains(shape))
}

/// Whether the text holds an `on…=` handler like `onclick=`, the original's pattern.
fn has_handler(lower: &str) -> bool {
   let bytes = lower.as_bytes();
   let mut at = 0;
   while at + 1 < bytes.len() {
      if bytes[at] == b'o' && bytes[at + 1] == b'n' {
         let mut end = at + 2;
         while end < bytes.len() && bytes[end].is_ascii_alphabetic() {
            end += 1;
         }
         if end > at + 2 && bytes.get(end) == Some(&b'=') {
            return true;
         }
         at = end.max(at + 1);
      } else {
         at += 1;
      }
   }
   false
}

/// The full icon for a banked drawing, or the plus sign when there is none.
#[must_use]
pub fn icon_svg(inner: &str) -> String {
   let inner = inner.trim();
   if inner.is_empty() {
      return concat!(
         r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" width="20" height="20">"##,
         r##"<path fill="currentColor" d="M19 13h-6v6h-2v-6H5v-2h6V5h2v6h6v2z"/></svg>"##
      )
      .to_owned();
   }
   format!(r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" width="20" height="20">{inner}</svg>"##)
}

fn escaped(text: &str) -> String {
   let mut out = String::with_capacity(text.len());
   for letter in text.chars() {
      match letter {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
         c => out.push(c),
      }
   }
   out
}

/// The JSON body that posts a button's message.
#[must_use]
pub fn body(content: &str) -> String {
   format!("{{\"content\":\"{}\",\"tts\":false,\"flags\":0}}", escaped(content))
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn drawings_are_checked() {
      assert!(valid_svg(""));
      assert!(valid_svg("  "));
      assert!(valid_svg(r#"<path fill="currentColor" d="M4 4h16v16H4z"/>"#));
      assert!(valid_svg("<circle cx=\"12\" cy=\"12\" r=\"6\"/>"));
      assert!(!valid_svg("<script>alert(1)</script>"));
      assert!(!valid_svg("<SCRIPT>x</SCRIPT>"));
      assert!(!valid_svg(r#"<path onclick="evil()"/>"#));
      assert!(!valid_svg("<a href=\"javascript:x\">y</a>"));
      assert!(!valid_svg("<iframe src=\"x\"></iframe>"));
      assert!(!valid_svg("no drawing here"));
      assert!(!valid_svg("<div>hello</div>"));
   }

   #[test]
   fn icons_wrap() {
      assert!(icon_svg("").contains("M19 13h-6v6h-2v-6H5v-2h6V5h2v6h6v2z"));
      assert_eq!(
         icon_svg("<path d=\"M0 0h24v24H0z\"/>"),
         "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" width=\"20\" height=\"20\"><path d=\"M0 0h24v24H0z\"/></svg>"
      );
   }

   #[test]
   fn body_escapes() {
      assert_eq!(body("woof \"woof\""), "{\"content\":\"woof \\\"woof\\\"\",\"tts\":false,\"flags\":0}");
   }
}
