//! Lets plugins reword Discord's desktop notifications. Discord writes each
//! one as toast XML, and [`phoenix_ui_desktop::rewrite_toasts`] hands that
//! over before Windows reads it. Only the title and the body change; buttons,
//! pictures and what a click opens stay Discord's.

use std::{
   ops::Range,
   time::Duration,
};

use phoenix_runtime::NotificationText;

/// How long a notification waits for the plugins before it shows with
/// Discord's text.
const WAIT: Duration = Duration::from_millis(150);

pub fn install() {
   phoenix_ui_desktop::rewrite_toasts(rewrite);
}

fn rewrite(xml: &str) -> Option<String> {
   if !phoenix_runtime::wasm_hooks_notifications() {
      return None;
   }
   let toast = Toast::read(xml)?;
   let text = phoenix_runtime::wasm_notification(&toast.text, &ids(xml), WAIT)?;
   (text != toast.text).then(|| toast.with(xml, &text))
}

/// The text of a toast, and where its XML holds it.
#[derive(Debug, PartialEq, Eq)]
struct Toast {
   text:  NotificationText,
   title: Range<usize>,
   body:  Range<usize>,
}

impl Toast {
   /// Reads the first two `<text>` elements of the `ToastGeneric` binding.
   /// `None` for a toast of another shape, which stays as it is.
   fn read(xml: &str) -> Option<Self> {
      let start = xml.find(r#"template="ToastGeneric""#)?;
      let end = start + xml[start..].find("</binding>")?;
      let title = element(xml, start, end)?;
      let body = element(xml, title.end, end)?;
      Some(Self {
         text: NotificationText {
            title: unescape(&xml[title.clone()]),
            body:  unescape(&xml[body.clone()]),
         },
         title,
         body,
      })
   }

   fn with(&self, xml: &str, text: &NotificationText) -> String {
      [
         &xml[..self.title.start],
         &escape(&text.title),
         &xml[self.title.end..self.body.start],
         &escape(&text.body),
         &xml[self.body.end..],
      ]
      .concat()
   }
}

/// What the first `<text>` element in `from..to` holds.
fn element(xml: &str, from: usize, to: usize) -> Option<Range<usize>> {
   const OPEN: &str = "<text>";
   let start = from + xml.get(from..to)?.find(OPEN)? + OPEN.len();
   let end = start + xml[start..to].find("</text>")?;
   // A tag inside is no text this can put back.
   (!xml[start..end].contains('<')).then_some(start..end)
}

/// The Discord ids in the toast's attributes, in order and without repeats.
/// Digits in the text are what somebody wrote, so only tags count.
fn ids(xml: &str) -> Vec<u64> {
   let mut ids = Vec::new();
   for tag in xml.split('<').filter_map(|part| part.split('>').next()) {
      for value in tag.split('"').skip(1).step_by(2) {
         for digits in value.split(|c: char| !c.is_ascii_digit()) {
            if (17..=20).contains(&digits.len())
               && let Ok(id) = digits.parse()
               && !ids.contains(&id)
            {
               ids.push(id);
            }
         }
      }
   }
   ids
}

fn escape(text: &str) -> String {
   let mut out = String::with_capacity(text.len());
   for c in text.chars() {
      match c {
         '&' => out.push_str("&amp;"),
         '<' => out.push_str("&lt;"),
         '>' => out.push_str("&gt;"),
         '"' => out.push_str("&quot;"),
         '\'' => out.push_str("&apos;"),
         // XML 1.0 has no way to write these, and one refuses the document.
         '\u{FFFE}' | '\u{FFFF}' => {},
         c if c.is_control() && !matches!(c, '\n' | '\t') => {},
         c => out.push(c),
      }
   }
   out
}

/// `text` with XML's five named entities and its numbered ones read. Anything
/// else after an `&` stays as written.
fn unescape(text: &str) -> String {
   let mut out = String::with_capacity(text.len());
   let mut rest = text;
   while let Some(at) = rest.find('&') {
      out.push_str(&rest[..at]);
      rest = &rest[at..];
      let read = rest.find(';').and_then(|end| {
         let c = match &rest[1..end] {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            entity => {
               let digits = entity.strip_prefix('#')?;
               let code = digits
                  .strip_prefix(['x', 'X'])
                  .map_or_else(|| digits.parse(), |hex| u32::from_str_radix(hex, 16));
               char::from_u32(code.ok()?)?
            },
         };
         Some((c, end + 1))
      });
      let (c, len) = read.unwrap_or(('&', 1));
      out.push(c);
      rest = &rest[len..];
   }
   out.push_str(rest);
   out
}

#[cfg(test)]
mod tests {
   use super::*;

   const TOAST: &str = concat!(
      r#"<toast launch="open:123456789012345678:223456789012345678">"#,
      r#"<header id="323456789012345678" title="R&amp;D" arguments="123456789012345678"/>"#,
      r#"<visual><binding template="ToastGeneric"><image placement="appLogoOverride" src="a"/>"#,
      "<text>Ann &amp; Bob</text><text>1 &lt; 2 &#128075; 999999999999999999</text></binding></visual>",
      r#"<actions><action content="Reply" arguments="reply:123456789012345678"/></actions></toast>"#
   );

   fn text(title: &str, body: &str) -> NotificationText {
      NotificationText {
         title: title.to_owned(),
         body:  body.to_owned(),
      }
   }

   #[test]
   fn reads_the_title_and_body() {
      let toast = Toast::read(TOAST).unwrap();
      assert_eq!(toast.text, text("Ann & Bob", "1 < 2 \u{1F44B} 999999999999999999"));
   }

   #[test]
   fn only_the_text_changes() {
      let toast = Toast::read(TOAST).unwrap();
      let changed = toast.with(TOAST, &text("Ann\n(#a<b>, \"R&D\")", "hi\u{1}"));
      assert_eq!(
         changed,
         TOAST
            .replace(
               "Ann &amp; Bob",
               "Ann\n(#a&lt;b&gt;, &quot;R&amp;D&quot;)"
            )
            .replace("1 &lt; 2 &#128075; 999999999999999999", "hi")
      );
      assert_eq!(Toast::read(&changed).unwrap().text.title, "Ann\n(#a<b>, \"R&D\")");
   }

   #[test]
   fn other_shapes_are_left_alone() {
      for xml in [
         "",
         "<toast/>",
         r#"<toast><visual><binding template="ToastText01"><text>a</text><text>b</text></binding></visual></toast>"#,
         r#"<toast><visual><binding template="ToastGeneric"><text>a</text></binding></visual></toast>"#,
         r#"<toast><visual><binding template="ToastGeneric"><text>a</text><text><b/></text></binding></visual></toast>"#,
      ] {
         assert_eq!(Toast::read(xml), None, "{xml}");
      }
   }

   #[test]
   fn ids_come_from_the_attributes() {
      assert_eq!(ids(TOAST), [
         123_456_789_012_345_678,
         223_456_789_012_345_678,
         323_456_789_012_345_678
      ]);
   }

   #[test]
   fn a_stray_ampersand_stays() {
      assert_eq!(unescape("a & b &nope; &#xD800; &#x41;"), "a & b &nope; &#xD800; A");
   }
}
