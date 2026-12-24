//! Turning a chat's messages into a file: HTML, TXT, Markdown, JSON or CSV.

use std::fmt::Write as _;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Format {
   Html,
   Txt,
   Md,
   Json,
   Csv,
}

impl Format {
   #[must_use]
   pub fn parse(text: &str) -> Option<Self> {
      match text.trim().trim_start_matches('.').to_ascii_lowercase().as_str() {
         "html" | "htm" | "web" => Some(Self::Html),
         "txt" | "text" => Some(Self::Txt),
         "md" | "markdown" => Some(Self::Md),
         "json" => Some(Self::Json),
         "csv" | "spreadsheet" => Some(Self::Csv),
         _ => None,
      }
   }

   #[must_use]
   pub const fn extension(self) -> &'static str {
      match self {
         Self::Html => "html",
         Self::Txt => "txt",
         Self::Md => "md",
         Self::Json => "json",
         Self::Csv => "csv",
      }
   }
}

#[derive(Clone, Default, Debug)]
pub struct File {
   pub filename:     String,
   pub url:          String,
   pub size:         u64,
   pub content_type: String,
}

#[derive(Clone, Default, Debug)]
pub struct Embed {
   pub title:       Option<String>,
   pub description: Option<String>,
   pub url:         Option<String>,
   pub image:       Option<String>,
}

#[derive(Clone, Default, Debug)]
pub struct Reply {
   pub id:      String,
   pub author:  String,
   pub content: String,
}

#[derive(Clone, Default, Debug)]
pub struct Msg {
   pub id:          String,
   pub timestamp:   String,
   pub edited:      Option<String>,
   pub author_id:   String,
   pub author:      String,
   pub avatar:      Option<String>,
   pub content:     String,
   pub attachments: Vec<File>,
   pub embeds:      Vec<Embed>,
   pub stickers:    Vec<String>,
   pub reactions:   Vec<(String, u64)>,
   pub reply:       Option<Reply>,
   pub pinned:      bool,
}

/// Which extras go in the file.
#[derive(Clone, Copy, Debug)]
pub struct Include {
   pub media:     bool,
   pub embeds:    bool,
   pub reactions: bool,
}

/// Discord's `2024-01-02T03:04:05.678000+00:00` as `2024-01-02 03:04 UTC`.
#[must_use]
pub fn when(timestamp: &str) -> String {
   if timestamp.len() >= 16 && timestamp.is_char_boundary(16) {
      format!("{} UTC", timestamp[..16].replacen('T', " ", 1))
   } else {
      timestamp.to_owned()
   }
}

#[must_use]
pub fn size(bytes: u64) -> String {
   #[expect(clippy::cast_precision_loss, reason = "a rounded size to show")]
   let value = bytes as f64;
   if bytes < 1024 {
      format!("{bytes} B")
   } else if bytes < 1024 * 1024 {
      format!("{:.1} KB", value / 1024.0)
   } else {
      format!("{:.1} MB", value / (1024.0 * 1024.0))
   }
}

#[derive(PartialEq, Eq, Debug)]
pub enum Media {
   Image,
   Video,
   Audio,
   File,
}

#[must_use]
pub fn media(file: &File) -> Media {
   let kind = file.content_type.to_ascii_lowercase();
   let name = file.filename.to_ascii_lowercase();
   let ends = |list: &[&str]| list.iter().any(|end| name.ends_with(end));
   if kind.starts_with("image/") || ends(&[".jpg", ".jpeg", ".png", ".gif", ".webp", ".avif", ".svg"]) {
      Media::Image
   } else if kind.starts_with("video/") || ends(&[".mp4", ".webm", ".mov", ".avi", ".mkv"]) {
      Media::Video
   } else if kind.starts_with("audio/") || ends(&[".mp3", ".ogg", ".wav", ".flac", ".m4a"]) {
      Media::Audio
   } else {
      Media::File
   }
}

/// A file name for the export: the chat's name with anything Windows refuses taken out.
#[must_use]
pub fn file_name(chat: &str, format: Format) -> String {
   let safe: String = chat.chars().map(|letter| if letter.is_control() || "<>:\"/\\|?*".contains(letter) { '_' } else { letter }).collect();
   let safe = safe.trim().trim_matches('.');
   let safe = if safe.is_empty() { "chat" } else { safe };
   format!("{} export.{}", safe.chars().take(80).collect::<String>().trim_end(), format.extension())
}

#[must_use]
pub fn render(format: Format, chat: &str, exported: &str, messages: &[Msg], include: Include) -> String {
   match format {
      Format::Html => html(chat, exported, messages, include),
      Format::Txt => txt(chat, exported, messages, include),
      Format::Md => md(chat, exported, messages, include),
      Format::Json => json(chat, exported, messages, include),
      Format::Csv => csv(messages, include),
   }
}

fn txt(chat: &str, exported: &str, messages: &[Msg], include: Include) -> String {
   let mut out = format!("=== {chat} ===\nExported {exported}\n{} messages\n\n", messages.len());
   for message in messages {
      if let Some(reply) = &message.reply {
         let _ = writeln!(out, "  > [{}]: {}", reply.author, reply.content);
      }
      let edited = if message.edited.is_some() { " (edited)" } else { "" };
      let _ = writeln!(out, "[{}]{edited} {}: {}", when(&message.timestamp), message.author, message.content);
      if include.media {
         for file in &message.attachments {
            let kind = format!("{:?}", media(file)).to_ascii_uppercase();
            let _ = writeln!(out, "  [{kind}] {} ({}) {}", file.filename, size(file.size), file.url);
         }
      }
      if include.embeds {
         for embed in &message.embeds {
            if let Some(url) = &embed.url {
               let _ = writeln!(out, "  [LINK] {}: {url}", embed.title.as_deref().unwrap_or("Embed"));
            }
         }
      }
      for sticker in &message.stickers {
         let _ = writeln!(out, "  [STICKER] {sticker}");
      }
      if include.reactions && !message.reactions.is_empty() {
         let _ = writeln!(out, "  {}", message.reactions.iter().map(|(emoji, count)| format!("{emoji} x{count}")).collect::<Vec<_>>().join(" "));
      }
   }
   out
}

fn md(chat: &str, exported: &str, messages: &[Msg], include: Include) -> String {
   let mut out = format!("# {chat}\n\n> Exported {exported}, **{} messages**\n\n", messages.len());
   for message in messages {
      if let Some(reply) = &message.reply {
         let _ = writeln!(out, "> **{}**: {}", reply.author, reply.content.replace('\n', " "));
      }
      let edited = if message.edited.is_some() { " (edited)" } else { "" };
      let pinned = if message.pinned { " [pinned]" } else { "" };
      let _ = writeln!(out, "**{}**, *{}*{edited}{pinned}", message.author, when(&message.timestamp));
      if !message.content.is_empty() {
         let _ = writeln!(out, "{}", message.content);
      }
      if include.media {
         for file in &message.attachments {
            let _ = writeln!(out, "[{}]({}) *({})*", file.filename, file.url, size(file.size));
         }
      }
      if include.embeds {
         for embed in &message.embeds {
            if let Some(url) = &embed.url {
               let _ = writeln!(out, "[{}]({url})", embed.title.as_deref().unwrap_or("Link"));
            }
         }
      }
      for sticker in &message.stickers {
         let _ = writeln!(out, "*Sticker: {sticker}*");
      }
      if include.reactions && !message.reactions.is_empty() {
         let _ = writeln!(out, "{}", message.reactions.iter().map(|(emoji, count)| format!("{emoji} `{count}`")).collect::<Vec<_>>().join(" "));
      }
      out.push('\n');
   }
   out
}

#[must_use]
pub fn json_string(text: &str) -> String {
   let mut out = String::with_capacity(text.len() + 2);
   out.push('"');
   for letter in text.chars() {
      match letter {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         letter if (letter as u32) < 0x20 => {
            let _ = write!(out, "\\u{:04x}", letter as u32);
         },
         letter => out.push(letter),
      }
   }
   out.push('"');
   out
}

fn json_option(text: Option<&str>) -> String {
   text.map_or_else(|| "null".to_owned(), json_string)
}

fn json(chat: &str, exported: &str, messages: &[Msg], include: Include) -> String {
   let mut out = format!(
      "{{\n  \"channel\": {},\n  \"exported\": {},\n  \"count\": {},\n  \"messages\": [",
      json_string(chat),
      json_string(exported),
      messages.len()
   );
   for (index, message) in messages.iter().enumerate() {
      let files: Vec<String> = if include.media {
         message
            .attachments
            .iter()
            .map(|file| {
               format!(
                  "{{\"filename\":{},\"url\":{},\"size\":{},\"contentType\":{}}}",
                  json_string(&file.filename),
                  json_string(&file.url),
                  file.size,
                  json_string(&file.content_type)
               )
            })
            .collect()
      } else {
         Vec::new()
      };
      let embeds: Vec<String> = if include.embeds {
         message
            .embeds
            .iter()
            .map(|embed| {
               format!(
                  "{{\"title\":{},\"description\":{},\"url\":{},\"image\":{}}}",
                  json_option(embed.title.as_deref()),
                  json_option(embed.description.as_deref()),
                  json_option(embed.url.as_deref()),
                  json_option(embed.image.as_deref())
               )
            })
            .collect()
      } else {
         Vec::new()
      };
      let reactions: Vec<String> = if include.reactions {
         message.reactions.iter().map(|(emoji, count)| format!("{{\"emoji\":{},\"count\":{count}}}", json_string(emoji))).collect()
      } else {
         Vec::new()
      };
      let stickers: Vec<String> = message.stickers.iter().map(|sticker| json_string(sticker)).collect();
      let reply = message.reply.as_ref().map_or_else(
         || "null".to_owned(),
         |reply| format!("{{\"id\":{},\"author\":{},\"content\":{}}}", json_string(&reply.id), json_string(&reply.author), json_string(&reply.content)),
      );
      let _ = write!(
         out,
         "{}\n    {{\"id\":{},\"timestamp\":{},\"editedAt\":{},\"authorId\":{},\"authorName\":{},\"content\":{},\"attachments\":[{}],\"embeds\":[{}],\"stickers\":[{}],\"reactions\":[{}],\"replyTo\":{reply},\"pinned\":{}}}",
         if index == 0 { "" } else { "," },
         json_string(&message.id),
         json_string(&message.timestamp),
         json_option(message.edited.as_deref()),
         json_string(&message.author_id),
         json_string(&message.author),
         json_string(&message.content),
         files.join(","),
         embeds.join(","),
         stickers.join(","),
         reactions.join(","),
         message.pinned
      );
   }
   out.push_str("\n  ]\n}\n");
   out
}

fn csv_cell(text: &str) -> String {
   format!("\"{}\"", text.replace('"', "\"\""))
}

fn csv(messages: &[Msg], include: Include) -> String {
   let mut out = String::from("ID,Timestamp,EditedAt,AuthorID,AuthorName,Content,Attachments,Embeds,Stickers,Reactions,ReplyTo,Pinned\n");
   for message in messages {
      let files = if include.media { message.attachments.iter().map(|file| file.url.as_str()).collect::<Vec<_>>().join("|") } else { String::new() };
      let embeds = if include.embeds {
         message.embeds.iter().map(|embed| embed.url.as_deref().or(embed.title.as_deref()).unwrap_or_default()).collect::<Vec<_>>().join("|")
      } else {
         String::new()
      };
      let reactions = if include.reactions {
         message.reactions.iter().map(|(emoji, count)| format!("{emoji}:{count}")).collect::<Vec<_>>().join("|")
      } else {
         String::new()
      };
      let cells = [
         message.id.as_str(),
         &message.timestamp,
         message.edited.as_deref().unwrap_or_default(),
         &message.author_id,
         &message.author,
         &message.content,
         &files,
         &embeds,
         &message.stickers.join("|"),
         &reactions,
         message.reply.as_ref().map_or("", |reply| reply.id.as_str()),
         if message.pinned { "yes" } else { "no" },
      ];
      out.push_str(&cells.iter().map(|cell| csv_cell(cell)).collect::<Vec<_>>().join(","));
      out.push('\n');
   }
   out
}

#[must_use]
pub fn escape(text: &str) -> String {
   let mut out = String::with_capacity(text.len());
   for letter in text.chars() {
      match letter {
         '&' => out.push_str("&amp;"),
         '<' => out.push_str("&lt;"),
         '>' => out.push_str("&gt;"),
         '"' => out.push_str("&quot;"),
         '\'' => out.push_str("&#39;"),
         letter => out.push(letter),
      }
   }
   out
}

/// Only `http` and `https` links go into the page, so a file can't run script when opened.
fn link(url: &str) -> String {
   let lower = url.trim().to_ascii_lowercase();
   if lower.starts_with("https://") || lower.starts_with("http://") { escape(url.trim()) } else { String::from("#") }
}

fn avatar(message: &Msg) -> String {
   message.avatar.as_ref().map_or_else(
      || {
         let index = message.author_id.parse::<u64>().map_or(0, |id| (id >> 22) % 6);
         format!("https://cdn.discordapp.com/embed/avatars/{index}.png")
      },
      |hash| format!("https://cdn.discordapp.com/avatars/{}/{}.webp?size=64", escape(&message.author_id), escape(hash)),
   )
}

const STYLE: &str = "*{box-sizing:border-box;margin:0;padding:0}body{background:#1e1f22;color:#dbdee1;font-family:system-ui,sans-serif;padding:20px;max-width:900px;margin:0 auto}h1{color:#f2f3f5;margin-bottom:4px}.meta{color:#949ba4;font-size:13px;margin-bottom:24px}.msg{padding:10px 12px;border-radius:6px;margin-bottom:2px}.msg:hover{background:rgba(255,255,255,.04)}.head{display:flex;align-items:center;gap:8px;margin-bottom:4px}.avatar{width:32px;height:32px;border-radius:50%}.author{font-weight:700;color:#f2f3f5;font-size:14px}.ts,.tag{font-size:11px;color:#949ba4}.reply{font-size:12px;color:#949ba4;padding:4px 8px;border-left:3px solid #4f545c;margin-bottom:6px}.content{font-size:14px;line-height:1.5;white-space:pre-wrap;word-break:break-word;margin-bottom:4px}.media{margin:6px 0}.media img,.media video{max-width:400px;max-height:300px;border-radius:8px;display:block}.name{font-size:11px;color:#949ba4;margin-top:2px}.file{padding:6px 10px;background:rgba(0,0,0,.2);border-radius:6px;margin:4px 0;display:inline-block}a{color:#00aff4;text-decoration:none}.embed{border-left:4px solid #5865f2;background:rgba(255,255,255,.04);border-radius:0 6px 6px 0;padding:8px 12px;margin:6px 0}.embed b{color:#00aff4;display:block;margin-bottom:4px}.embed img{max-width:300px;border-radius:6px;margin-top:6px;display:block}.sticker{font-size:12px;color:#b5bac1;background:rgba(255,255,255,.06);border-radius:6px;padding:2px 6px;margin:2px;display:inline-block}.reactions{display:flex;flex-wrap:wrap;gap:4px;margin-top:4px}.reaction{background:rgba(255,255,255,.08);border-radius:8px;padding:2px 8px;font-size:12px}audio{width:300px;margin-top:4px}";

fn html(chat: &str, exported: &str, messages: &[Msg], include: Include) -> String {
   let chat_html = escape(chat);
   let mut out = format!(
      "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width\"><title>{chat_html}</title><style>{STYLE}</style></head><body><h1>{chat_html}</h1><p class=\"meta\">Exported {} · {} messages</p>",
      escape(exported),
      messages.len()
   );
   for message in messages {
      out.push_str("<div class=\"msg\">");
      if let Some(reply) = &message.reply {
         let _ = write!(out, "<div class=\"reply\"><b>{}</b>: {}</div>", escape(&reply.author), escape(&reply.content));
      }
      let _ = write!(
         out,
         "<div class=\"head\"><img class=\"avatar\" src=\"{}\" alt=\"\"><span class=\"author\">{}</span><span class=\"ts\">{}</span>{}{}</div>",
         avatar(message),
         escape(&message.author),
         escape(&when(&message.timestamp)),
         if message.edited.is_some() { "<span class=\"tag\">(edited)</span>" } else { "" },
         if message.pinned { "<span class=\"tag\">[pinned]</span>" } else { "" }
      );
      if !message.content.is_empty() {
         let _ = write!(out, "<div class=\"content\">{}</div>", escape(&message.content));
      }
      if include.media {
         for file in &message.attachments {
            let (url, name) = (link(&file.url), escape(&file.filename));
            let _ = match media(file) {
               Media::Image => write!(out, "<div class=\"media\"><img src=\"{url}\" alt=\"{name}\" loading=\"lazy\"><div class=\"name\">{name} ({})</div></div>", size(file.size)),
               Media::Video => write!(out, "<div class=\"media\"><video src=\"{url}\" controls preload=\"none\"></video><div class=\"name\">{name}</div></div>"),
               Media::Audio => write!(out, "<div class=\"media\"><audio src=\"{url}\" controls></audio><div class=\"name\">{name}</div></div>"),
               Media::File => write!(out, "<div class=\"file\"><a href=\"{url}\">{name}</a> <span class=\"ts\">{}</span></div>", size(file.size)),
            };
         }
      }
      if include.embeds {
         for embed in &message.embeds {
            out.push_str("<div class=\"embed\">");
            if let Some(title) = &embed.title {
               let _ = write!(out, "<b>{}</b>", escape(title));
            }
            if let Some(description) = &embed.description {
               let _ = write!(out, "<div>{}</div>", escape(&description.chars().take(300).collect::<String>()));
            }
            if let Some(image) = &embed.image {
               let _ = write!(out, "<img src=\"{}\" alt=\"\" loading=\"lazy\">", link(image));
            }
            if let Some(url) = &embed.url {
               let _ = write!(out, "<a href=\"{0}\">{0}</a>", link(url));
            }
            out.push_str("</div>");
         }
      }
      for sticker in &message.stickers {
         let _ = write!(out, "<span class=\"sticker\">{}</span>", escape(sticker));
      }
      if include.reactions && !message.reactions.is_empty() {
         out.push_str("<div class=\"reactions\">");
         for (emoji, count) in &message.reactions {
            let _ = write!(out, "<span class=\"reaction\">{} {count}</span>", escape(emoji));
         }
         out.push_str("</div>");
      }
      out.push_str("</div>");
   }
   out.push_str("</body></html>\n");
   out
}

/// The milliseconds Discord asked to wait in a 429 answer, or a second when it said nothing.
#[must_use]
pub fn retry_after_ms(body: &str) -> u32 {
   let Some(start) = body.find("\"retry_after\"") else {
      return 1000;
   };
   let tail = body[start + 13..].trim_start_matches([' ', ':']);
   let number: String = tail.chars().take_while(|letter| letter.is_ascii_digit() || *letter == '.').collect();
   number.parse::<f64>().ok().filter(|secs| secs.is_finite() && *secs >= 0.0).map_or(1000, |secs| {
      #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped first")]
      let ms = (secs * 1000.0).clamp(0.0, 60_000.0) as u32;
      ms
   })
}

/// Milliseconds since 1970 as `2024-01-02 03:04 UTC`.
#[must_use]
pub fn date(ms: u64) -> String {
   let minutes = ms / 60_000;
   let (hour, minute) = ((minutes / 60) % 24, minutes % 60);
   let days = minutes / (60 * 24);
   // Howard Hinnant's days-to-civil, for dates after 1970.
   let shifted = days + 719_468;
   let era = shifted / 146_097;
   let day_of_era = shifted % 146_097;
   let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
   let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
   let month_index = (5 * day_of_year + 2) / 153;
   let day = day_of_year - (153 * month_index + 2) / 5 + 1;
   let month = if month_index < 10 { month_index + 3 } else { month_index - 9 };
   let year = year_of_era + era * 400 + u64::from(month <= 2);
   format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02} UTC")
}

/// How many messages to stop at: 0 or less means all of them.
#[must_use]
pub fn most(setting: f64) -> usize {
   if setting.is_finite() && setting >= 1.0 {
      #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped first")]
      let most = setting.min(1_000_000.0) as usize;
      most
   } else {
      usize::MAX
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   const ALL: Include = Include { media: true, embeds: true, reactions: true };

   fn sample() -> Vec<Msg> {
      vec![
         Msg {
            id: "1".to_owned(),
            timestamp: "2024-01-02T03:04:05.678000+00:00".to_owned(),
            author_id: "100".to_owned(),
            author: "Sam".to_owned(),
            content: "hi <b>there</b> \"you\"".to_owned(),
            attachments: vec![File { filename: "cat.png".to_owned(), url: "https://cdn.example/cat.png".to_owned(), size: 2048, content_type: String::new() }],
            reactions: vec![("👍".to_owned(), 2)],
            ..Msg::default()
         },
         Msg {
            id: "2".to_owned(),
            timestamp: "2024-01-02T03:05:00+00:00".to_owned(),
            edited: Some("2024-01-02T03:06:00+00:00".to_owned()),
            author_id: "200".to_owned(),
            author: "Alex".to_owned(),
            content: "line one\nline two, with \"quotes\"".to_owned(),
            embeds: vec![Embed { title: Some("Site".to_owned()), url: Some("javascript:alert(1)".to_owned()), ..Embed::default() }],
            stickers: vec!["wave".to_owned()],
            reply: Some(Reply { id: "1".to_owned(), author: "Sam".to_owned(), content: "hi".to_owned() }),
            pinned: true,
            ..Msg::default()
         },
      ]
   }

   #[test]
   fn formats() {
      assert_eq!(Format::parse(" .HTML "), Some(Format::Html));
      assert_eq!(Format::parse("markdown"), Some(Format::Md));
      assert_eq!(Format::parse("pdf"), None);
      assert_eq!([Format::Html, Format::Txt, Format::Md, Format::Json, Format::Csv].map(Format::extension), ["html", "txt", "md", "json", "csv"]);
      assert_eq!(retry_after_ms(r#"{"retry_after": 1.5}"#), 1500);
      assert_eq!(retry_after_ms("{}"), 1000);
   }

   #[test]
   fn small_helpers() {
      assert_eq!(when("2024-01-02T03:04:05.678000+00:00"), "2024-01-02 03:04 UTC");
      assert_eq!(when("short"), "short");
      assert_eq!(size(10), "10 B");
      assert_eq!(size(2048), "2.0 KB");
      assert_eq!(size(3 * 1024 * 1024), "3.0 MB");
      assert_eq!(file_name("a/b: c?", Format::Txt), "a_b_ c_ export.txt");
      assert_eq!(file_name("  ", Format::Csv), "chat export.csv");
      assert_eq!(most(0.0), usize::MAX);
      assert_eq!(most(250.0), 250);
      assert_eq!(date(0), "1970-01-01 00:00 UTC");
      assert_eq!(date(1_704_164_645_000), "2024-01-02 03:04 UTC");
      assert_eq!(date(1_709_208_000_000), "2024-02-29 12:00 UTC");
   }

   #[test]
   fn media_kinds() {
      let file = |name: &str, kind: &str| File { filename: name.to_owned(), content_type: kind.to_owned(), ..File::default() };
      assert_eq!(media(&file("a.PNG", "")), Media::Image);
      assert_eq!(media(&file("a", "video/mp4")), Media::Video);
      assert_eq!(media(&file("a.flac", "")), Media::Audio);
      assert_eq!(media(&file("a.zip", "application/zip")), Media::File);
   }

   #[test]
   fn text_export() {
      let out = render(Format::Txt, "Sam", "now", &sample(), ALL);
      assert!(out.contains("2 messages"));
      assert!(out.contains("[2024-01-02 03:04 UTC] Sam: hi <b>there</b>"));
      assert!(out.contains("[IMAGE] cat.png (2.0 KB)"));
      assert!(out.contains("  > [Sam]: hi"));
      assert!(out.contains("(edited) Alex"));
      assert!(out.contains("[STICKER] wave"));
      assert!(out.contains("👍 x2"));
      let bare = render(Format::Txt, "Sam", "now", &sample(), Include { media: false, embeds: false, reactions: false });
      assert!(!bare.contains("cat.png") && !bare.contains("x2") && !bare.contains("[LINK]"));
   }

   #[test]
   fn markdown_export() {
      let out = render(Format::Md, "Sam", "now", &sample(), ALL);
      assert!(out.starts_with("# Sam"));
      assert!(out.contains("[cat.png](https://cdn.example/cat.png)"));
      assert!(out.contains("[pinned]"));
   }

   #[test]
   fn json_export_escapes() {
      let out = render(Format::Json, "S\"am", "now", &sample(), ALL);
      assert!(out.contains(r#""channel": "S\"am""#));
      assert!(out.contains(r#""content":"line one\nline two, with \"quotes\"""#));
      assert!(out.contains(r#""editedAt":null"#));
      assert!(out.contains(r#""replyTo":{"id":"1""#));
      assert!(out.contains(r#""pinned":true"#));
      assert_eq!(json_string("a\u{1}"), "\"a\\u0001\"");
   }

   #[test]
   fn csv_export() {
      let out = render(Format::Csv, "Sam", "now", &sample(), ALL);
      let lines: Vec<&str> = out.lines().collect();
      assert!(lines[0].starts_with("ID,Timestamp"));
      assert!(out.contains("\"line one\nline two, with \"\"quotes\"\"\""));
      assert!(out.contains("\"yes\""));
   }

   #[test]
   fn html_export_is_safe() {
      let out = render(Format::Html, "<Sam>", "now", &sample(), ALL);
      assert!(out.contains("<title>&lt;Sam&gt;</title>"));
      assert!(out.contains("hi &lt;b&gt;there&lt;/b&gt; &quot;you&quot;"));
      assert!(!out.contains("javascript:"));
      assert!(out.contains("<img src=\"https://cdn.example/cat.png\""));
      assert!(out.contains("embed/avatars/"));
   }
}
