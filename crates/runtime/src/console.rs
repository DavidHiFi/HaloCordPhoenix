//! The last lines phoenix logged, kept for the Console page.

use std::{
   collections::{
      BTreeMap,
      VecDeque,
   },
   fmt::{
      self,
      Write as _,
   },
   sync::{
      Mutex,
      PoisonError,
      atomic::{
         AtomicU32,
         Ordering,
      },
   },
};

use log::{
   Log,
   Metadata,
   Record,
};

const REDACTED: &str = "[redacted]";
const MAX_LINE_BYTES: usize = 16 * 1024;
const OVERSIZED: &str = "[log message exceeded 16 KiB. Log a shorter summary.]";

const CAPACITY: usize = 200;

static LINES: Mutex<VecDeque<Line>> = Mutex::new(VecDeque::new());

/// A kept log line: its level, local time as `HH:MM:SS`, and text.
#[derive(Clone)]
pub struct Line {
   pub level: log::Level,
   pub time:  String,
   pub text:  String,
}

/// Whose secret settings a [`redact`] call replaces.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Owner {
   /// Every JS plugin, whose settings share one registry.
   Js,
   /// One wasm plugin, by name.
   Wasm(String),
}

struct Secrets {
   by_owner:      BTreeMap<Owner, Vec<String>>,
   /// Every owner's values, longest first, so a secret that contains another
   /// is replaced whole rather than leaving its ends around a shorter one.
   longest_first: Vec<String>,
}

static SECRETS: Mutex<Secrets> = Mutex::new(Secrets {
   by_owner:      BTreeMap::new(),
   longest_first: Vec::new(),
});

/// Sets the values `owner` keeps in secret settings, which every later line
/// is scrubbed of, each also in its URL-encoded form, since plugins put
/// tokens in query strings.
pub fn redact(owner: Owner, secrets: impl IntoIterator<Item = String>) {
   let mut all = Vec::new();
   for secret in secrets.into_iter().filter(|secret| !secret.is_empty()) {
      let encoded = url_encoded(&secret);
      if encoded != secret {
         all.push(encoded);
      }
      all.push(secret);
   }
   let mut secrets = SECRETS.lock().unwrap_or_else(PoisonError::into_inner);
   if all.is_empty() {
      secrets.by_owner.remove(&owner);
   } else {
      secrets.by_owner.insert(owner, all);
   }
   let mut longest_first = secrets
      .by_owner
      .values()
      .flatten()
      .cloned()
      .collect::<Vec<_>>();
   longest_first.sort_unstable_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
   longest_first.dedup();
   secrets.longest_first = longest_first;
}

/// `text` as `encodeURIComponent` writes it.
#[must_use]
pub fn url_encoded(text: &str) -> String {
   text
      .bytes()
      .map(|byte| {
         if byte.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&byte) {
            char::from(byte).to_string()
         } else {
            format!("%{byte:02X}")
         }
      })
      .collect()
}

#[derive(Default)]
struct LogText {
   text:      String,
   too_large: bool,
}

impl fmt::Write for LogText {
   fn write_str(&mut self, part: &str) -> fmt::Result {
      if part.len() > MAX_LINE_BYTES - self.text.len() {
         self.too_large = true;
         return Err(fmt::Error);
      }
      self.text.push_str(part);
      Ok(())
   }
}

fn format_line(args: fmt::Arguments<'_>) -> Result<String, &'static str> {
   let mut output = LogText::default();
   let result = output.write_fmt(args);
   // A prefix could contain part of a secret split at the size limit.
   if output.too_large {
      return Err(OVERSIZED);
   }
   result.map_err(|_| "[could not format log message]")?;
   Ok(output.text)
}

fn scrub(line: String, secrets: &[String]) -> Result<String, &'static str> {
   // Find all matches in the original text. Replacing one secret first can
   // break an overlapping match and expose the rest of the other secret.
   // Allocate the match table only when the line contains a secret.
   let mut ends = Vec::new();
   for secret in secrets {
      let mut from = 0;
      while let Some(offset) = line[from..].find(secret) {
         let start = from + offset;
         if ends.is_empty() {
            ends.resize(line.len(), 0);
         }
         ends[start] = ends[start].max(start + secret.len());
         // Advance by one character so this secret can also overlap itself.
         from = line.ceil_char_boundary(start + 1);
      }
   }
   if ends.is_empty() {
      return Ok(line);
   }

   let mut output = LogText::default();
   let mut covered_until = 0;
   for (start, end) in ends.into_iter().enumerate().filter(|&(_, end)| end > 0) {
      if start >= covered_until {
         output
            .write_str(&line[covered_until..start])
            .and_then(|()| output.write_str(REDACTED))
            .map_err(|_| OVERSIZED)?;
      }
      covered_until = covered_until.max(end);
   }
   output
      .write_str(&line[covered_until..])
      .map_err(|_| OVERSIZED)?;
   Ok(output.text)
}

static PROBLEMS: AtomicU32 = AtomicU32::new(0);

/// How many warnings and errors have been logged so far, so a caller during
/// startup can tell whether a step it ran reported a problem.
#[must_use]
pub fn problems() -> u32 {
   PROBLEMS.load(Ordering::Relaxed)
}

/// Logs through `L` and keeps a copy of each line.
pub struct Tee<L>(pub L);

impl<L: Log> Log for Tee<L> {
   fn enabled(&self, metadata: &Metadata<'_>) -> bool {
      self.0.enabled(metadata)
   }

   fn log(&self, record: &Record<'_>) {
      if !self.enabled(record.metadata()) {
         return;
      }
      if record.level() <= log::Level::Warn {
         PROBLEMS.fetch_add(1, Ordering::Relaxed);
      }
      let text = format_line(*record.args())
         .and_then(|line| {
            scrub(
               line,
               &SECRETS
                  .lock()
                  .unwrap_or_else(PoisonError::into_inner)
                  .longest_first,
            )
         })
         .unwrap_or_else(str::to_owned);
      self.0.log(
         &Record::builder()
            .args(format_args!("{text}"))
            .metadata(record.metadata().clone())
            .module_path(record.module_path())
            .file(record.file())
            .line(record.line())
            .build(),
      );

      let line = Line {
         level: record.level(),
         time: clock(),
         text,
      };
      {
         let mut lines = LINES.lock().unwrap_or_else(PoisonError::into_inner);
         if lines.len() == CAPACITY {
            lines.pop_front();
         }
         lines.push_back(line);
      }
      if let Some(platform) = crate::platform() {
         platform.logged(record.target());
      }
   }

   fn flush(&self) {
      self.0.flush();
   }
}

/// The local time of day.
#[cfg_attr(not(any(unix, windows)), allow(clippy::missing_const_for_fn))]
fn clock() -> String {
   #[cfg(unix)]
   {
      // SAFETY: `time` accepts null, and `localtime_r` only writes `tm`.
      let tm = unsafe {
         let now = libc::time(std::ptr::null_mut());
         let mut tm = std::mem::zeroed::<libc::tm>();
         libc::localtime_r(&raw const now, &raw mut tm);
         tm
      };
      format!("{:02}:{:02}:{:02}", tm.tm_hour, tm.tm_min, tm.tm_sec)
   }
   #[cfg(windows)]
   {
      #[repr(C)]
      struct SystemTime {
         year:         u16,
         month:        u16,
         day_of_week:  u16,
         day:          u16,
         hour:         u16,
         minute:       u16,
         second:       u16,
         milliseconds: u16,
      }

      #[link(name = "kernel32")]
      unsafe extern "system" {
         fn GetLocalTime(out: *mut SystemTime);
      }

      let mut st = SystemTime {
         year:         0,
         month:        0,
         day_of_week:  0,
         day:          0,
         hour:         0,
         minute:       0,
         second:       0,
         milliseconds: 0,
      };
      // SAFETY: `GetLocalTime` fills the `SYSTEMTIME` struct.
      unsafe { GetLocalTime(&raw mut st) };
      format!("{:02}:{:02}:{:02}", st.hour, st.minute, st.second)
   }
   #[cfg(not(any(unix, windows)))]
   String::new()
}

/// Every kept line, newest first.
pub fn lines() -> Vec<Line> {
   LINES
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .iter()
      .rev()
      .cloned()
      .collect()
}

#[cfg(test)]
mod tests {
   use std::sync::Mutex;

   use log::{
      Level,
      Log,
      Metadata,
      Record,
   };

   use super::{
      MAX_LINE_BYTES,
      OVERSIZED,
      Owner,
      SECRETS,
      Tee,
      format_line,
      lines,
      redact,
      scrub,
      url_encoded,
   };

   #[test]
   fn format_keeps_multiline_utf8_at_the_byte_limit() {
      let text = format!("init\n{}", "é".repeat((MAX_LINE_BYTES - 6) / 2));
      let line = format_line(format_args!("{text}!")).unwrap();
      assert_eq!(line.len(), MAX_LINE_BYTES);
      assert_eq!(line, format!("{text}!"));
   }

   #[test]
   fn format_omits_the_whole_message_when_a_secret_crosses_the_limit() {
      let prefix = "x".repeat(MAX_LINE_BYTES - 3);
      let first = "abc";
      let rest = "def";
      assert_eq!(
         format_line(format_args!("{prefix}{first}{rest}")),
         Err(OVERSIZED)
      );
   }

   #[test]
   fn scrub_removes_raw_and_url_encoded_secret_values() {
      let secret = "é/a?b".to_owned();
      let encoded = url_encoded(&secret);
      let line = format!("plugin: {secret}\nrequest: ?token={encoded}");
      assert_eq!(
         scrub(line, &[secret, encoded]).unwrap(),
         "plugin: [redacted]\nrequest: ?token=[redacted]"
      );
   }

   #[test]
   fn scrub_covers_overlapping_secrets_in_either_order() {
      for secrets in [["private-α", "α-suffix"], ["α-suffix", "private-α"]] {
         assert_eq!(
            scrub(
               "before private-α-suffix after".to_owned(),
               &secrets.map(str::to_owned)
            )
            .unwrap(),
            "before [redacted] after"
         );
      }
   }

   #[test]
   fn scrub_covers_a_secret_that_overlaps_itself() {
      assert_eq!(
         scrub("before ééé after".to_owned(), &["éé".to_owned()]).unwrap(),
         "before [redacted] after"
      );
   }

   #[test]
   fn scrub_bounds_expansion_from_redaction_markers() {
      let line = "a ".repeat(MAX_LINE_BYTES / 2);
      assert_eq!(scrub(line, &["a".to_owned()]), Err(OVERSIZED));
   }

   #[test]
   fn tee_sends_only_the_oversize_notice_to_the_sink_and_console() {
      #[derive(Default)]
      struct Sink {
         text: Mutex<String>,
      }

      impl Log for Sink {
         fn enabled(&self, _: &Metadata<'_>) -> bool {
            true
         }

         fn log(&self, record: &Record<'_>) {
            *self.text.lock().unwrap() = record.args().to_string();
         }

         fn flush(&self) {}
      }

      let logger = Tee(Sink::default());
      let payload = "x".repeat(MAX_LINE_BYTES);
      logger.log(
         &Record::builder()
            .level(Level::Info)
            .args(format_args!("private fixture {payload}"))
            .build(),
      );
      assert_eq!(logger.0.text.into_inner().unwrap(), OVERSIZED);
      assert!(lines().iter().any(|line| line.text == OVERSIZED));
   }

   // One test with wasm owners only, since the secrets are process-wide and
   // the JS settings tests clear `Owner::Js` in parallel.
   #[test]
   fn scrubs_every_owners_secrets() {
      let scrub_all = |line: &str| {
         scrub(line.to_owned(), &SECRETS.lock().unwrap().longest_first).unwrap()
      };
      redact(Owner::Wasm("first".to_owned()), ["js-key".to_owned()]);
      redact(Owner::Wasm("translate".to_owned()), ["wasm key".to_owned()]);
      assert_eq!(
         scrub_all("js-key, wasm key, wasm%20key"),
         "[redacted], [redacted], [redacted]",
      );

      redact(Owner::Wasm("first".to_owned()), ["abc".to_owned()]);
      redact(Owner::Wasm("translate".to_owned()), ["xabcx".to_owned()]);
      assert_eq!(scrub_all("xabcx"), "[redacted]");

      redact(Owner::Wasm("translate".to_owned()), []);
      assert_eq!(scrub_all("xabcx wasm key"), "x[redacted]x wasm key");
   }
}
