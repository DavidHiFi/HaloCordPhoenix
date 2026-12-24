//! What `/tempmail` was asked to do, throwaway names, and how the inbox reads.

/// Longest mail body shown in one reply, leaving room under Discord's 2000 characters.
pub const MAX_BODY: usize = 1700;

#[derive(Debug, PartialEq, Eq)]
pub enum Action {
   New,
   Inbox,
   Read(usize),
   Copy,
   Forget,
   Help,
}

/// `new`, `inbox`, `read 2` (or just `2`), `copy`, `forget`. Nothing typed opens the inbox.
pub fn action(typed: &str) -> Action {
   let mut words = typed.split_whitespace().map(str::to_lowercase);
   let first = words.next();
   let number = |word: Option<String>| word.and_then(|word| word.parse::<usize>().ok());
   match first.as_deref() {
      None | Some("inbox" | "check" | "list") => Action::Inbox,
      Some("new" | "make" | "create") => Action::New,
      Some("read" | "open" | "show") => Action::Read(number(words.next()).unwrap_or(1)),
      Some("copy" | "address") => Action::Copy,
      Some("forget" | "delete" | "remove") => Action::Forget,
      Some(word) => number(Some(word.to_owned())).map_or(Action::Help, Action::Read),
   }
}

pub const HELP: &str = "Try `/tempmail new`, `/tempmail inbox`, `/tempmail read 2`, \
                        `/tempmail copy` or `/tempmail forget`.";

/// A small xorshift stream, seeded from the clock, for throwaway names and passwords.
pub struct Letters(u64);

impl Letters {
   pub fn new(seed: u64) -> Self {
      Self((seed ^ 0x9E37_79B9_7F4A_7C15) | 1)
   }

   fn next(&mut self) -> u64 {
      let mut x = self.0;
      x ^= x << 13;
      x ^= x >> 7;
      x ^= x << 17;
      self.0 = x;
      x
   }

   pub fn word(&mut self, len: usize) -> String {
      const ABC: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
      (0..len)
         .map(|_| {
            #[expect(clippy::cast_possible_truncation, reason = "below 36")]
            let at = (self.next() % ABC.len() as u64) as usize;
            char::from(ABC[at])
         })
         .collect()
   }
}

pub struct Mail {
   pub id:      String,
   pub from:    String,
   pub subject: String,
   pub intro:   String,
   pub seen:    bool,
}

fn clip(text: &str, most: usize) -> String {
   let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
   if text.chars().count() <= most {
      return text;
   }
   let cut: String = text.chars().take(most.saturating_sub(3)).collect();
   format!("{}...", cut.trim_end())
}

/// The inbox reply: one numbered line per mail, newest first as the service lists them.
pub fn inbox(address: &str, mails: &[Mail]) -> String {
   if mails.is_empty() {
      return format!("`{address}` has no mail yet.");
   }
   let mut lines = vec![format!("`{address}`, {} mail:", mails.len())];
   for (at, mail) in mails.iter().enumerate() {
      let mark = if mail.seen { "" } else { " (new)" };
      let subject = if mail.subject.trim().is_empty() { "(no subject)" } else { &mail.subject };
      lines.push(format!(
         "{}. **{}** from {}{mark}\n   {}",
         at + 1,
         clip(subject, 80),
         clip(&mail.from, 60),
         clip(&mail.intro, 120)
      ));
   }
   lines.push("Read one with `/tempmail read 1`.".to_owned());
   lines.join("\n")
}

/// One mail in full, cut to fit a reply.
pub fn letter(from: &str, subject: &str, body: &str) -> String {
   let body = body.trim();
   let body = if body.chars().count() > MAX_BODY {
      let cut: String = body.chars().take(MAX_BODY).collect();
      format!("{}\n...(cut short)", cut.trim_end())
   } else if body.is_empty() {
      "(no text)".to_owned()
   } else {
      body.to_owned()
   };
   let subject = if subject.trim().is_empty() { "(no subject)" } else { subject };
   format!("**{}**\nFrom {}\n\n{body}", clip(subject, 120), clip(from, 80))
}

/// Ids in `now` that `before` did not have.
pub fn arrived<'a>(before: &[String], now: &'a [Mail]) -> Vec<&'a Mail> {
   now.iter().filter(|mail| !before.contains(&mail.id)).collect()
}

#[cfg(test)]
mod tests {
   use super::*;

   fn mail(id: &str, subject: &str, seen: bool) -> Mail {
      Mail {
         id: id.to_owned(),
         from: "sender@example.com".to_owned(),
         subject: subject.to_owned(),
         intro: "Hello   there\nfriend".to_owned(),
         seen,
      }
   }

   #[test]
   fn actions() {
      assert_eq!(action(""), Action::Inbox);
      assert_eq!(action("NEW"), Action::New);
      assert_eq!(action("read"), Action::Read(1));
      assert_eq!(action("read 3"), Action::Read(3));
      assert_eq!(action("2"), Action::Read(2));
      assert_eq!(action("forget"), Action::Forget);
      assert_eq!(action("banana"), Action::Help);
   }

   #[test]
   fn letters_are_lowercase_and_vary() {
      let mut letters = Letters::new(42);
      let one = letters.word(10);
      let two = letters.word(10);
      assert_eq!(one.len(), 10);
      assert_ne!(one, two);
      assert!(one.chars().all(|letter| letter.is_ascii_lowercase() || letter.is_ascii_digit()));
   }

   #[test]
   fn inbox_lines() {
      assert_eq!(inbox("a@b.c", &[]), "`a@b.c` has no mail yet.");
      let text = inbox("a@b.c", &[mail("1", "Code", false), mail("2", " ", true)]);
      assert_eq!(
         text,
         "`a@b.c`, 2 mail:\n1. **Code** from sender@example.com (new)\n   Hello there friend\n\
          2. **(no subject)** from sender@example.com\n   Hello there friend\n\
          Read one with `/tempmail read 1`."
      );
   }

   #[test]
   fn long_letters_are_cut_and_new_mail_found() {
      let body = "x".repeat(MAX_BODY + 5);
      assert!(letter("a", "b", &body).ends_with("...(cut short)"));
      let before = vec!["1".to_owned()];
      let now = [mail("1", "a", true), mail("2", "b", false)];
      let fresh: Vec<&str> = arrived(&before, &now).iter().map(|mail| mail.id.as_str()).collect();
      assert_eq!(fresh, vec!["2"]);
   }
}
