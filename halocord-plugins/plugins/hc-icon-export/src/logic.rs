//! Formats a server's emojis and stickers as a Markdown table, JSON or a link list.

const CDN: &str = "https://cdn.discordapp.com";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
   Emoji,
   Sticker,
}

impl Kind {
   #[must_use]
   pub const fn name(self) -> &'static str {
      match self {
         Self::Emoji => "emoji",
         Self::Sticker => "sticker",
      }
   }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Icon {
   pub kind: Kind,
   pub id:   String,
   pub name: String,
   pub url:  String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
   Markdown,
   Json,
   Urls,
}

impl Format {
   #[must_use]
   pub fn parse(text: &str) -> Option<Self> {
      match text.trim().to_ascii_lowercase().as_str() {
         "markdown" | "md" | "table" => Some(Self::Markdown),
         "json" => Some(Self::Json),
         "urls" | "url" | "links" | "list" => Some(Self::Urls),
         _ => None,
      }
   }

   #[must_use]
   pub const fn name(self) -> &'static str {
      match self {
         Self::Markdown => "markdown",
         Self::Json => "json",
         Self::Urls => "urls",
      }
   }
}

#[must_use]
pub fn emoji(id: &str, name: &str, animated: bool) -> Icon {
   Icon {
      kind: Kind::Emoji,
      id:   id.to_owned(),
      name: name.to_owned(),
      url:  format!("{CDN}/emojis/{id}.{}", if animated { "gif" } else { "png" }),
   }
}

/// Discord's sticker `format_type`: 1 PNG, 2 APNG, 3 Lottie, 4 GIF.
#[must_use]
pub fn sticker(id: &str, name: &str, format_type: u64) -> Icon {
   let ext = match format_type {
      3 => "json",
      4 => "gif",
      _ => "png",
   };
   Icon {
      kind: Kind::Sticker,
      id:   id.to_owned(),
      name: name.to_owned(),
      url:  format!("{CDN}/stickers/{id}.{ext}"),
   }
}

fn json_text(text: &str) -> String {
   let mut out = String::with_capacity(text.len() + 2);
   out.push('"');
   for c in text.chars() {
      match c {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
         c => out.push(c),
      }
   }
   out.push('"');
   out
}

/// The text to copy, laid out as `JSON.stringify(items, null, 2)` for JSON.
#[must_use]
pub fn format(items: &[Icon], format: Format) -> String {
   match format {
      Format::Urls => items.iter().map(|icon| icon.url.as_str()).collect::<Vec<_>>().join("\n"),
      Format::Json => {
         if items.is_empty() {
            return "[]".to_owned();
         }
         let rows = items
            .iter()
            .map(|icon| {
               format!(
                  "  {{\n    \"kind\": {},\n    \"id\": {},\n    \"name\": {},\n    \"url\": {}\n  }}",
                  json_text(icon.kind.name()),
                  json_text(&icon.id),
                  json_text(&icon.name),
                  json_text(&icon.url)
               )
            })
            .collect::<Vec<_>>();
         format!("[\n{}\n]", rows.join(",\n"))
      },
      Format::Markdown => {
         let mut lines = vec!["| Preview | Type | Name | ID | URL |".to_owned(), "|---|---|---|---|---|".to_owned()];
         for icon in items {
            let preview = if icon.url.ends_with(".json") { String::new() } else { format!("![]({}?size=48)", icon.url) };
            lines.push(format!(
               "| {preview} | {} | {} | {} | {} |",
               icon.kind.name(),
               icon.name.replace('|', "\\|"),
               icon.id,
               icon.url
            ));
         }
         lines.join("\n")
      },
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   fn items() -> Vec<Icon> {
      vec![emoji("1", "wave", false), emoji("2", "a|b", true), sticker("3", "cat", 3)]
   }

   #[test]
   fn links() {
      let items = items();
      assert_eq!(items[0].url, "https://cdn.discordapp.com/emojis/1.png");
      assert_eq!(items[1].url, "https://cdn.discordapp.com/emojis/2.gif");
      assert_eq!(items[2].url, "https://cdn.discordapp.com/stickers/3.json");
      assert_eq!(sticker("4", "x", 4).url, "https://cdn.discordapp.com/stickers/4.gif");
      assert_eq!(sticker("5", "x", 1).url, "https://cdn.discordapp.com/stickers/5.png");
   }

   #[test]
   fn markdown_table() {
      let text = format(&items(), Format::Markdown);
      let lines: Vec<&str> = text.lines().collect();
      assert_eq!(lines.len(), 5);
      assert_eq!(lines[2], "| ![](https://cdn.discordapp.com/emojis/1.png?size=48) | emoji | wave | 1 | https://cdn.discordapp.com/emojis/1.png |");
      assert!(lines[3].contains("| a\\|b |"));
      assert!(lines[4].starts_with("|  | sticker | cat |"));
   }

   #[test]
   fn json_and_urls() {
      let one = vec![emoji("1", "say \"hi\"", false)];
      assert_eq!(
         format(&one, Format::Json),
         "[\n  {\n    \"kind\": \"emoji\",\n    \"id\": \"1\",\n    \"name\": \"say \\\"hi\\\"\",\n    \"url\": \"https://cdn.discordapp.com/emojis/1.png\"\n  }\n]"
      );
      assert_eq!(format(&[], Format::Json), "[]");
      assert_eq!(format(&items(), Format::Urls).lines().count(), 3);
   }

   #[test]
   fn format_names() {
      assert_eq!(Format::parse(" JSON "), Some(Format::Json));
      assert_eq!(Format::parse("links"), Some(Format::Urls));
      assert_eq!(Format::parse("nope"), None);
   }
}
