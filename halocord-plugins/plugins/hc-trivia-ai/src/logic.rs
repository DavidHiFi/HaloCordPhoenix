//! What TriviaAI sends the model, apart from the Sunbird calls.

/// One embed's readable parts, as Discord stores them.
#[derive(Clone, Debug, Default)]
pub struct Embed {
   pub provider:    Option<String>,
   pub author:      Option<String>,
   pub title:       Option<String>,
   pub description: Option<String>,
   pub fields:      Vec<(String, String)>,
   pub footer:      Option<String>,
   /// Image, thumbnail and extra images, proxy link first.
   pub images:      Vec<String>,
}

/// One chat message, cut down to what the model is given.
#[derive(Clone, Debug, Default)]
pub struct Said {
   pub id:          u64,
   pub author:      u64,
   pub username:    String,
   pub content:     String,
   pub embeds:      Vec<Embed>,
   /// Image attachments only, proxy link first.
   pub attachments: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Part {
   Text(String),
   Image(String),
}

/// A plain string when there are no images, else text and image parts, as the
/// original sends.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Content {
   Text(String),
   Parts(Vec<Part>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Turn {
   pub role:    &'static str,
   pub content: Content,
}

/// The switches that shape the payload.
#[derive(Clone, Copy, Debug)]
pub struct Shape {
   pub images:    bool,
   pub names:     bool,
   pub assistant: bool,
}

/// Whether "Answer With AI" is offered for a message.
#[must_use]
pub fn offered(content: &str, embeds: usize, image_attachment: bool, images: bool) -> bool {
   !content.trim().is_empty() || embeds > 0 || (images && image_attachment)
}

fn some(text: Option<&String>) -> Option<&str> {
   text.map(String::as_str).filter(|text| !text.is_empty())
}

/// An embed written out as markdown, the way the original reads it to the
/// model.
#[must_use]
pub fn embed_text(embed: &Embed) -> Option<String> {
   let mut lines: Vec<String> = Vec::new();
   if let Some(name) = some(embed.provider.as_ref()) {
      lines.push(format!("> {name}"));
   }
   if let Some(name) = some(embed.author.as_ref()) {
      lines.push(format!("**{name}**"));
   }
   if let Some(title) = some(embed.title.as_ref()) {
      lines.push(format!("## {title}"));
   }
   if let Some(description) = some(embed.description.as_ref()) {
      lines.push(description.to_owned());
   }
   for (name, value) in &embed.fields {
      if !name.is_empty() && !value.is_empty() {
         lines.push(format!("**{name}**: {value}"));
      }
   }
   if let Some(footer) = some(embed.footer.as_ref()) {
      lines.push(format!("_{footer}_"));
   }
   (!lines.is_empty()).then(|| lines.join("\n"))
}

/// A message's text, embeds and (when asked) images, or `None` when there is
/// nothing to send.
#[must_use]
pub fn content(said: &Said, images: bool) -> Option<Content> {
   let mut texts: Vec<String> = Vec::new();
   if !said.content.trim().is_empty() {
      texts.push(said.content.clone());
   }
   texts.extend(said.embeds.iter().filter_map(embed_text));
   let text = texts.join("\n\n");
   let mut urls: Vec<&str> = Vec::new();
   if images {
      let found = said
         .attachments
         .iter()
         .chain(said.embeds.iter().flat_map(|embed| embed.images.iter()));
      for url in found {
         if !url.is_empty() && !urls.contains(&url.as_str()) {
            urls.push(url);
         }
      }
   }
   if urls.is_empty() {
      return (!text.is_empty()).then_some(Content::Text(text));
   }
   let mut parts = Vec::with_capacity(urls.len() + 1);
   if !text.is_empty() {
      parts.push(Part::Text(text));
   }
   parts.extend(urls.into_iter().map(|url| Part::Image(url.to_owned())));
   Some(Content::Parts(parts))
}

/// Puts `name: ` in front of the first text, or adds it as a text of its own.
#[must_use]
pub fn named(content: Content, name: &str) -> Content {
   let prefix = format!("{name}: ");
   match content {
      Content::Text(text) => Content::Text(prefix + &text),
      Content::Parts(mut parts) => {
         match parts.iter_mut().find_map(|part| {
            match part {
               Part::Text(text) => Some(text),
               Part::Image(_) => None,
            }
         }) {
            Some(text) => text.insert_str(0, &prefix),
            None => parts.insert(0, Part::Text(prefix)),
         }
         Content::Parts(parts)
      },
   }
}

/// The earlier messages, oldest first, then the one asked about.
#[must_use]
pub fn turns(history: &[Said], target: &Said, me: u64, shape: Shape) -> Vec<Turn> {
   let mut turns = Vec::with_capacity(history.len() + 1);
   for said in history.iter().chain(std::iter::once(target)) {
      let Some(mut content) = content(said, shape.images) else {
         continue;
      };
      let own = said.author == me;
      let role = if own && said.id != target.id && shape.assistant {
         "assistant"
      } else {
         "user"
      };
      if !own && shape.names {
         let name = if said.username.is_empty() {
            "Unknown"
         } else {
            &said.username
         };
         content = named(content, name);
      }
      turns.push(Turn { role, content });
   }
   turns
}

/// Fills `{current_user}` and `{current_time}` in the system prompt.
#[must_use]
pub fn system_prompt(template: &str, user: Option<&str>, time: &str) -> String {
   template
      .replace("{current_user}", user.unwrap_or("Unknown User"))
      .replace("{current_time}", time)
}

const WEEKDAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
const MONTHS: [&str; 12] = [
   "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// Days since 1970-01-01 to a calendar date (Howard Hinnant's algorithm).
fn civil(days: i64) -> (i64, usize, i64) {
   let z = days + 719_468;
   let era = z.div_euclid(146_097);
   let doe = z.rem_euclid(146_097);
   let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
   let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
   let mp = (5 * doy + 2) / 153;
   let day = doy - (153 * mp + 2) / 5 + 1;
   let month = if mp < 10 { mp + 3 } else { mp - 9 };
   let year = yoe + era * 400 + i64::from(month <= 2);
   (year, usize::try_from(month - 1).unwrap_or(0), day)
}

/// The time as JavaScript's `Date.toString()` writes it, less the zone's long
/// name, which the host does not give.
#[must_use]
pub fn js_time(ms: i64, offset_secs: i32) -> String {
   let local = ms.div_euclid(1000) + i64::from(offset_secs);
   let days = local.div_euclid(86_400);
   let rest = local.rem_euclid(86_400);
   let (year, month, day) = civil(days);
   let weekday = WEEKDAYS[usize::try_from(days.rem_euclid(7)).unwrap_or(0)];
   let sign = if offset_secs < 0 { '-' } else { '+' };
   let minutes = offset_secs.unsigned_abs() / 60;
   format!(
      "{weekday} {} {day:02} {year:04} {:02}:{:02}:{:02} GMT{sign}{:02}{:02}",
      MONTHS[month],
      rest / 3600,
      rest % 3600 / 60,
      rest % 60,
      minutes / 60,
      minutes % 60
   )
}

/// The number of earlier messages to read, within what one Discord request
/// returns.
#[must_use]
#[expect(
   clippy::cast_possible_truncation,
   clippy::cast_sign_loss,
   reason = "clamped"
)]
pub fn context(setting: f64) -> u32 {
   if setting.is_finite() {
      setting.clamp(0.0, 100.0) as u32
   } else {
      0
   }
}

/// `max_tokens` as a JSON number; Discord's number settings arrive as floats.
#[must_use]
#[expect(
   clippy::cast_possible_truncation,
   clippy::cast_sign_loss,
   reason = "clamped"
)]
pub fn max_tokens(setting: f64) -> u64 {
   if setting.is_finite() {
      setting.clamp(1.0, 1_000_000.0) as u64
   } else {
      500
   }
}

pub fn base64(bytes: &[u8]) -> String {
   const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
   let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
   for chunk in bytes.chunks(3) {
      let b = [
         chunk[0],
         *chunk.get(1).unwrap_or(&0),
         *chunk.get(2).unwrap_or(&0),
      ];
      let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
      for i in 0..4 {
         if i <= chunk.len() {
            out.push(char::from(TABLE[((n >> (18 - 6 * i)) & 63) as usize]));
         } else {
            out.push('=');
         }
      }
   }
   out
}

#[cfg(test)]
mod tests {
   use super::*;

   const SHAPE: Shape = Shape {
      images:    true,
      names:     true,
      assistant: false,
   };

   fn said(id: u64, author: u64, name: &str, text: &str) -> Said {
      Said {
         id,
         author,
         username: name.to_owned(),
         content: text.to_owned(),
         ..Said::default()
      }
   }

   #[test]
   fn offered_like_the_original() {
      assert!(offered("hi", 0, false, true));
      assert!(!offered("  ", 0, false, true));
      assert!(offered("", 1, false, false));
      assert!(offered("", 0, true, true));
      assert!(!offered("", 0, true, false));
   }

   #[test]
   fn embed_markdown() {
      let embed = Embed {
         provider:    Some("Wiki".into()),
         author:      Some("Ann".into()),
         title:       Some("Q".into()),
         description: Some("Body".into()),
         fields:      vec![("A".into(), "1".into()), ("".into(), "skip".into())],
         footer:      Some("end".into()),
         images:      Vec::new(),
      };
      assert_eq!(
         embed_text(&embed).unwrap(),
         "> Wiki\n**Ann**\n## Q\nBody\n**A**: 1\n_end_"
      );
      assert_eq!(embed_text(&Embed::default()), None);
   }

   #[test]
   fn content_with_and_without_images() {
      let mut message = said(1, 2, "bob", "What is 2+2?");
      message.embeds.push(Embed {
         title: Some("T".into()),
         images: vec!["https://e/1.png".into()],
         ..Embed::default()
      });
      message.attachments = vec!["https://a/1.png".into(), "https://e/1.png".into()];
      assert_eq!(
         content(&message, false),
         Some(Content::Text("What is 2+2?\n\n## T".into()))
      );
      assert_eq!(
         content(&message, true),
         Some(Content::Parts(vec![
            Part::Text("What is 2+2?\n\n## T".into()),
            Part::Image("https://a/1.png".into()),
            Part::Image("https://e/1.png".into()),
         ]))
      );
      assert_eq!(content(&said(1, 2, "bob", " "), true), None);
   }

   #[test]
   fn names_and_roles() {
      let me = 9;
      let history = [
         said(1, me, "me", "earlier"),
         said(2, 3, "", "hello"),
         said(3, 4, "x", ""),
      ];
      let target = said(4, me, "me", "question");
      let plain = turns(&history, &target, me, SHAPE);
      assert_eq!(plain.len(), 3);
      assert_eq!(plain[0], Turn {
         role:    "user",
         content: Content::Text("earlier".into()),
      });
      assert_eq!(plain[1].content, Content::Text("Unknown: hello".into()));
      let shape = Shape {
         assistant: true,
         ..SHAPE
      };
      let roles: Vec<_> = turns(&history, &target, me, shape)
         .iter()
         .map(|t| t.role)
         .collect();
      assert_eq!(roles, ["assistant", "user", "user"]);
      let image_only = Content::Parts(vec![Part::Image("u".into())]);
      assert_eq!(
         named(image_only, "ann"),
         Content::Parts(vec![Part::Text("ann: ".into()), Part::Image("u".into())])
      );
   }

   #[test]
   fn prompt_and_time() {
      let prompt = system_prompt(
         "U {current_user} T {current_time} {current_user}",
         None,
         "now",
      );
      assert_eq!(prompt, "U Unknown User T now Unknown User");
      // 2026-12-11 00:30 UTC is 10:30 on a Friday in Brisbane.
      assert_eq!(
         js_time(1_796_949_000_000, 36_000),
         "Fri Dec 11 2026 10:30:00 GMT+1000"
      );
      assert_eq!(js_time(0, -12_600), "Wed Dec 31 1969 20:30:00 GMT-0330");
      assert_eq!(context(250.0), 100);
      assert_eq!(context(-1.0), 0);
      assert_eq!(max_tokens(500.0), 500);
      assert_eq!(base64(b"hi!?"), "aGkhPw==");
   }
}
