//! EmbedBuilder's JSON, laid out like `JSON.stringify(value, null, 2)`.

/// A JSON value, with object keys kept in the order they were added.
#[derive(Clone, Debug, PartialEq)]
pub enum Json {
   Text(String),
   Number(u64),
   Bool(bool),
   List(Vec<Self>),
   Object(Vec<(String, Self)>),
}

fn quote(text: &str, out: &mut String) {
   out.push('"');
   for letter in text.chars() {
      match letter {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         control if u32::from(control) < 0x20 => {
            out.push_str(&format!("\\u{:04x}", u32::from(control)));
         },
         other => out.push(other),
      }
   }
   out.push('"');
}

impl Json {
   fn write(&self, depth: usize, out: &mut String) {
      let pad = "  ".repeat(depth + 1);
      let end = "  ".repeat(depth);
      match self {
         Self::Text(text) => quote(text, out),
         Self::Number(number) => out.push_str(&number.to_string()),
         Self::Bool(flag) => out.push_str(if *flag { "true" } else { "false" }),
         Self::List(items) if items.is_empty() => out.push_str("[]"),
         Self::Object(fields) if fields.is_empty() => out.push_str("{}"),
         Self::List(items) => {
            out.push_str("[\n");
            for (index, item) in items.iter().enumerate() {
               out.push_str(&pad);
               item.write(depth + 1, out);
               out.push_str(if index + 1 < items.len() { ",\n" } else { "\n" });
            }
            out.push_str(&end);
            out.push(']');
         },
         Self::Object(fields) => {
            out.push_str("{\n");
            for (index, (key, value)) in fields.iter().enumerate() {
               out.push_str(&pad);
               quote(key, out);
               out.push_str(": ");
               value.write(depth + 1, out);
               out.push_str(if index + 1 < fields.len() { ",\n" } else { "\n" });
            }
            out.push_str(&end);
            out.push('}');
         },
      }
   }

   #[must_use]
   pub fn pretty(&self) -> String {
      let mut out = String::new();
      self.write(0, &mut out);
      out
   }
}

/// `#5865F2` or `5865F2` as Discord's decimal colour.
#[must_use]
pub fn hex_color(hex: &str) -> Option<u64> {
   let digits = hex.trim().trim_start_matches('#');
   if digits.is_empty() || digits.len() > 6 {
      return None;
   }
   u64::from_str_radix(digits, 16).ok()
}

/// Milliseconds since 1970 as `2026-12-11T09:30:00.000Z`, like `Date.toISOString`.
#[must_use]
pub fn iso_time(ms: u64) -> String {
   let secs = ms / 1000;
   let days = secs / 86_400;
   let rest = secs % 86_400;
   #[expect(clippy::cast_possible_wrap, reason = "days since 1970 fit easily")]
   let z = days as i64 + 719_468;
   let era = z.div_euclid(146_097);
   let doe = z.rem_euclid(146_097);
   let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
   let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
   let mp = (5 * doy + 2) / 153;
   let day = doy - (153 * mp + 2) / 5 + 1;
   let month = if mp < 10 { mp + 3 } else { mp - 9 };
   let year = yoe + era * 400 + i64::from(month <= 2);
   format!(
      "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
      rest / 3600,
      rest % 3600 / 60,
      rest % 60,
      ms % 1000
   )
}

/// What `/embedbuild` was given.
pub struct Embed<'a> {
   pub title:       &'a str,
   pub description: &'a str,
   pub color:       &'a str,
   pub image:       &'a str,
   pub thumbnail:   &'a str,
   pub footer:      &'a str,
   pub time:        u64,
}

fn color_value(color: &str) -> Json {
   hex_color(color).map_or_else(|| Json::Text(color.to_owned()), Json::Number)
}

fn wrap(embed: Vec<(String, Json)>) -> String {
   Json::Object(vec![("embeds".to_owned(), Json::List(vec![Json::Object(embed)]))]).pretty()
}

#[must_use]
pub fn build(embed: &Embed<'_>) -> String {
   let mut fields = vec![
      ("title".to_owned(), Json::Text(embed.title.to_owned())),
      ("description".to_owned(), Json::Text(embed.description.to_owned())),
      ("color".to_owned(), color_value(embed.color)),
      ("timestamp".to_owned(), Json::Text(iso_time(embed.time))),
   ];
   let url = |url: &str| Json::Object(vec![("url".to_owned(), Json::Text(url.to_owned()))]);
   if !embed.image.is_empty() {
      fields.push(("image".to_owned(), url(embed.image)));
   }
   if !embed.thumbnail.is_empty() {
      fields.push(("thumbnail".to_owned(), url(embed.thumbnail)));
   }
   if !embed.footer.is_empty() {
      fields.push((
         "footer".to_owned(),
         Json::Object(vec![("text".to_owned(), Json::Text(embed.footer.to_owned()))]),
      ));
   }
   wrap(fields)
}

/// `/embedfield`: fields written `Name1:Value1|Name2:Value2`. A missing name or value
/// becomes `Field` or `Value`. A value keeps any later colons, so links survive.
#[must_use]
pub fn build_fields(title: &str, fields: &str, color: &str, time: u64) -> String {
   let list = fields
      .split('|')
      .map(|field| {
         let (name, value) = field.split_once(':').unwrap_or((field, ""));
         let name = if name.trim().is_empty() { "Field" } else { name.trim() };
         let value = if value.trim().is_empty() { "Value" } else { value.trim() };
         Json::Object(vec![
            ("name".to_owned(), Json::Text(name.to_owned())),
            ("value".to_owned(), Json::Text(value.to_owned())),
            ("inline".to_owned(), Json::Bool(false)),
         ])
      })
      .collect();
   wrap(vec![
      ("title".to_owned(), Json::Text(title.to_owned())),
      ("fields".to_owned(), Json::List(list)),
      ("color".to_owned(), color_value(color)),
      ("timestamp".to_owned(), Json::Text(iso_time(time))),
   ])
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn colors() {
      assert_eq!(hex_color("#5865F2"), Some(0x58_65F2));
      assert_eq!(hex_color("ff0000"), Some(16_711_680));
      assert_eq!(hex_color("nope"), None);
   }

   #[test]
   fn iso() {
      assert_eq!(iso_time(0), "1970-01-01T00:00:00.000Z");
      assert_eq!(iso_time(1_796_000_000_123), "2026-11-30T00:53:20.123Z");
   }

   #[test]
   fn embed_json() {
      let out = build(&Embed {
         title:       "Hi \"you\"",
         description: "line\nnext",
         color:       "#000010",
         image:       "",
         thumbnail:   "",
         footer:      "f",
         time:        0,
      });
      assert_eq!(
         out,
         "{\n  \"embeds\": [\n    {\n      \"title\": \"Hi \\\"you\\\"\",\n      \"description\": \
          \"line\\nnext\",\n      \"color\": 16,\n      \"timestamp\": \
          \"1970-01-01T00:00:00.000Z\",\n      \"footer\": {\n        \"text\": \"f\"\n      }\n    \
          }\n  ]\n}"
      );
   }

   #[test]
   fn field_defaults() {
      let out = build_fields("T", "A:1|:|link:https://x.y", "#fff", 0);
      assert!(out.contains("\"name\": \"A\""));
      assert!(out.contains("\"name\": \"Field\""));
      assert!(out.contains("\"value\": \"Value\""));
      assert!(out.contains("\"value\": \"https://x.y\""));
   }
}
