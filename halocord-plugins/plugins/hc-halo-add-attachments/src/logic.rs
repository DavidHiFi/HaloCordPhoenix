//! Adding files to a sent message, with no Discord calls.

/// How many files one message carries.
pub const MAX_FILES: usize = 10;

/// Which message to add to: its channel (none means the open one) and id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
   pub channel: Option<u64>,
   pub message: u64,
}

/// A message link (`https://discord.com/channels/<server or @me>/<channel>/<message>`, also
/// Canary and PTB) or a bare message id.
#[must_use]
pub fn target(text: &str) -> Option<Target> {
   let text = text.trim().trim_start_matches('<').trim_end_matches('>');
   if let Ok(message) = text.parse::<u64>() {
      return Some(Target {
         channel: None,
         message,
      });
   }
   let rest = text.split("://").nth(1)?;
   let mut parts = rest.split(['?', '#']).next()?.split('/');
   let host = parts.next()?.to_ascii_lowercase();
   let host_ok = matches!(
      host.as_str(),
      "discord.com"
         | "www.discord.com"
         | "canary.discord.com"
         | "ptb.discord.com"
         | "discordapp.com"
         | "canary.discordapp.com"
         | "ptb.discordapp.com"
   );
   if !host_ok || parts.next()? != "channels" {
      return None;
   }
   let _server = parts.next()?;
   let channel = parts.next()?.parse().ok()?;
   let message = parts.next()?.parse().ok()?;
   if parts.next().is_some_and(|extra| !extra.is_empty()) {
      return None;
   }
   Some(Target {
      channel: Some(channel),
      message,
   })
}

/// A message as far as this plugin needs it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sent {
   pub id:          u64,
   pub author:      u64,
   pub content:     String,
   pub attachments: Vec<u64>,
}

/// The message menu row's words, the original's button label.
pub const ROW_LABEL: &str = "Add Attachments";

/// What the row says when no file came back: a cancel, or a loader with no picker here.
pub const NOTHING_PICKED: &str = "No files picked. If no file picker opened, use /addfiles.";

/// Whether the row shows on a message by `author` for `me`: hidden only on a message known to
/// be someone else's.
#[must_use]
pub fn row_shows(author: Option<u64>, me: Option<u64>) -> bool {
   match (author, me) {
      (Some(author), Some(me)) => author == me,
      _ => true,
   }
}

/// The newest of `messages` (Discord lists newest first) that `me` wrote.
#[must_use]
pub fn last_own(messages: &[Sent], me: u64) -> Option<&Sent> {
   messages.iter().find(|message| message.author == me)
}

/// Why `adding` files can't go on `message` by `me`, if they can't.
#[must_use]
pub fn refusal(message: &Sent, me: u64, adding: usize) -> Option<String> {
   if message.author != me {
      return Some("you can only add files to your own messages".to_owned());
   }
   if adding == 0 {
      return Some("pick at least one file".to_owned());
   }
   let room = MAX_FILES.saturating_sub(message.attachments.len());
   // The original's words, as full sentences the reply shows as they are.
   if room == 0 {
      return Some("You cannot add more attachments to this message.".to_owned());
   }
   if adding > room {
      let ending = if room == 1 { "" } else { "s" };
      return Some(format!("You can only add {room} more attachment{ending} to this message."));
   }
   None
}

/// `text` as a JSON string.
#[must_use]
pub fn json_string(text: &str) -> String {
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

/// A file picked for the message: its name and size in bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picked {
   pub filename: String,
   pub size:     usize,
}

/// The `POST /channels/{id}/attachments` body that asks where to upload `files`, each with its
/// place as its id, as a send asks.
#[must_use]
pub fn upload_request(files: &[Picked]) -> String {
   let entries: Vec<String> = files
      .iter()
      .enumerate()
      .map(|(index, file)| {
         format!(
            "{{\"id\":\"{index}\",\"filename\":{},\"file_size\":{}}}",
            json_string(&file.filename),
            file.size
         )
      })
      .collect();
   format!("{{\"files\":[{}]}}", entries.join(","))
}

/// One uploaded file, as Discord's upload answer names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Uploaded {
   pub filename:          String,
   pub uploaded_filename: String,
}

/// The `PATCH /channels/{id}/messages/{id}` body that keeps the files `kept` (their ids) and adds
/// `added` after them, numbered by place as a new message numbers its files.
#[must_use]
pub fn edit_body(kept: &[u64], added: &[Uploaded]) -> String {
   let mut entries: Vec<String> =
      kept.iter().map(|id| format!("{{\"id\":\"{id}\"}}")).collect();
   entries.extend(added.iter().enumerate().map(|(index, file)| {
      format!(
         "{{\"id\":\"{index}\",\"filename\":{},\"uploaded_filename\":{}}}",
         json_string(&file.filename),
         json_string(&file.uploaded_filename)
      )
   }));
   format!("{{\"attachments\":[{}]}}", entries.join(","))
}

/// The API path that throws away an upload no message took, each part of its stored name
/// percent-encoded.
#[must_use]
pub fn discard_path(uploaded_filename: &str) -> String {
   let parts: Vec<String> = uploaded_filename.split('/').map(encode).collect();
   format!("/attachments/{}", parts.join("/"))
}

fn encode(part: &str) -> String {
   let mut out = String::with_capacity(part.len());
   for byte in part.bytes() {
      if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
         out.push(char::from(byte));
      } else {
         out.push_str(&format!("%{byte:02X}"));
      }
   }
   out
}

/// The confirm box's text for adding `files` to `message`.
#[must_use]
pub fn summary(message: &Sent, files: &[Picked]) -> String {
   let names: Vec<&str> = files.iter().map(|file| file.filename.as_str()).collect();
   let one_line = message.content.replace(['\n', '\r'], " ");
   let mut quoted: String = one_line.chars().take(80).collect();
   if one_line.chars().count() > 80 {
      quoted.push('\u{2026}');
   }
   let what = if quoted.trim().is_empty() {
      "your message (it has no text)".to_owned()
   } else {
      format!("your message \"{quoted}\"")
   };
   let count = files.len();
   let plural = if count == 1 { "" } else { "s" };
   format!(
      "Adds {count} file{plural} to {what}: {}.\nEveryone who can see the message sees them, and \
       it shows as edited.",
      names.join(", ")
   )
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn row_hides_only_on_someone_elses_message() {
      assert!(row_shows(Some(7), Some(7)));
      assert!(!row_shows(Some(8), Some(7)));
      assert!(row_shows(None, Some(7)));
      assert!(row_shows(Some(8), None));
   }

   const ME: u64 = 42;

   fn sent(id: u64, author: u64, files: usize) -> Sent {
      Sent {
         id,
         author,
         content: "hello".to_owned(),
         attachments: (100..100 + files as u64).collect(),
      }
   }

   #[test]
   fn reads_links_and_ids() {
      assert_eq!(
         target("https://discord.com/channels/1/2/3"),
         Some(Target {
            channel: Some(2),
            message: 3,
         })
      );
      assert_eq!(
         target("<https://canary.discord.com/channels/@me/2/3>"),
         Some(Target {
            channel: Some(2),
            message: 3,
         })
      );
      assert_eq!(
         target(" 123 "),
         Some(Target {
            channel: None,
            message: 123,
         })
      );
      assert_eq!(target("https://evil.example/channels/1/2/3"), None);
      assert_eq!(target("https://discord.com/channels/1/2"), None);
      assert_eq!(target("https://discord.com/channels/1/2/3/4"), None);
      assert_eq!(target("https://discord.com/invite/abc"), None);
      assert_eq!(target("hello"), None);
      assert_eq!(
         target("https://discord.com/channels/1/2/3?x=1"),
         Some(Target {
            channel: Some(2),
            message: 3,
         })
      );
   }

   #[test]
   fn last_own_is_the_newest_by_me() {
      let list = [sent(9, 7, 0), sent(8, ME, 0), sent(7, ME, 0)];
      assert_eq!(last_own(&list, ME).map(|message| message.id), Some(8));
      assert_eq!(last_own(&list, 1), None);
   }

   #[test]
   fn refuses_others_messages_and_too_many_files() {
      assert!(refusal(&sent(1, 7, 0), ME, 1).is_some());
      assert!(refusal(&sent(1, ME, 0), ME, 0).is_some());
      assert_eq!(refusal(&sent(1, ME, 9), ME, 1), None);
      let full = refusal(&sent(1, ME, 9), ME, 2).expect("refused");
      assert_eq!(full, "You can only add 1 more attachment to this message.");
      assert_eq!(
         refusal(&sent(1, ME, 10), ME, 1).as_deref(),
         Some("You cannot add more attachments to this message.")
      );
      assert_eq!(refusal(&sent(1, ME, 0), ME, 10), None);
   }

   #[test]
   fn upload_request_numbers_files() {
      let files = [
         Picked {
            filename: "a \"b\".png".to_owned(),
            size:     12,
         },
         Picked {
            filename: "c.txt".to_owned(),
            size:     0,
         },
      ];
      assert_eq!(
         upload_request(&files),
         "{\"files\":[{\"id\":\"0\",\"filename\":\"a \\\"b\\\".png\",\"file_size\":12},\
          {\"id\":\"1\",\"filename\":\"c.txt\",\"file_size\":0}]}"
      );
   }

   #[test]
   fn edit_keeps_old_files_first() {
      let added = [Uploaded {
         filename:          "new.png".to_owned(),
         uploaded_filename: "abc/new.png".to_owned(),
      }];
      assert_eq!(
         edit_body(&[5, 6], &added),
         "{\"attachments\":[{\"id\":\"5\"},{\"id\":\"6\"},\
          {\"id\":\"0\",\"filename\":\"new.png\",\"uploaded_filename\":\"abc/new.png\"}]}"
      );
      assert_eq!(edit_body(&[], &[]), "{\"attachments\":[]}");
   }

   #[test]
   fn discard_path_encodes_each_part() {
      assert_eq!(discard_path("abc-1/my file?.png"), "/attachments/abc-1/my%20file%3F.png");
      assert_eq!(discard_path("x/../y"), "/attachments/x/../y");
   }

   #[test]
   fn summary_names_files_and_message() {
      let files = [Picked {
         filename: "a.png".to_owned(),
         size:     1,
      }];
      let text = summary(&sent(1, ME, 0), &files);
      assert!(text.starts_with("Adds 1 file to your message \"hello\": a.png."), "{text}");
      let empty = Sent {
         content: String::new(),
         ..sent(1, ME, 0)
      };
      assert!(summary(&empty, &files).contains("(it has no text)"));
   }
}
