//! `set_video_source {id, kind}` for plugins (hc-deck's screen keys).
//!
//! The client command that starts a stream (`start_stream`) takes no
//! source, so a screen key has to choose one first. Discord's own Go Live
//! start function (located as [`phoenix_sigs::locate::stream::go_live_start`]
//! by its "go live: preset allowed" log line) takes the source id to
//! capture as its third argument, a `String`, and later stores what it
//! shared back into the client state's pick. This module intercepts the
//! plugin command instead of handing Discord a name it does not know,
//! remembers the asked source, and the detour on that start function puts
//! the asked id into that argument just before the original runs. The next
//! stream start then captures the asked screen; a start with nothing asked
//! shares what Discord chose, as before.
//!
//! Hooking the earlier pick copy (2026-12-15) did not work: the start
//! function derives its source from its argument and overwrites the pick
//! afterwards, so every share kept capturing the main screen (checked
//! 2026-12-18 in Discord's own "capture plan source=" log lines).

use std::{
   sync::{
      Mutex,
      OnceLock,
      PoisonError,
      atomic::{
         AtomicBool,
         Ordering,
      },
   },
   time::{
      Duration,
      Instant,
   },
};

use phoenix_hook::image::Image;
use serde::Deserialize;

use crate::client_commands::Error;

/// A request to choose what a stream shares: one screen from Discord's own
/// source list, by the id that list gave it.
#[derive(Debug, PartialEq, Eq)]
pub struct Request {
   pub id:   String,
   pub kind: String,
}

/// The longest source id a screen list entry carries, in chars. Longer than
/// that is not a source id any list hands out.
const MAX_ID: usize = 256;
/// The longest kind name (`screen`, `window`, ..), in chars.
const MAX_KIND: usize = 64;

#[derive(Deserialize)]
#[serde(tag = "type")]
enum Command {
   #[serde(rename = "set_video_source")]
   SetVideoSource { id: Id, kind: Option<String> },
   #[serde(rename = "set_stream_source")]
   SetStreamSource { id: Id, kind: Option<String> },
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Id {
   Text(String),
   Number(serde_json::Number),
}

impl Id {
   fn into_string(self) -> String {
      match self {
         Id::Text(text) => text,
         Id::Number(number) => number.to_string(),
      }
   }
}

/// Parses `request` as a video source ask. `None` when the request is not
/// one (every other command runs as before); `Some(Err(_))` when it is one
/// but malformed, which refuses like a not-yet-landed hook instead of
/// handing Discord a name it does not know.
#[must_use]
pub fn parse(request: &str) -> Option<Result<Request, Error>> {
   #[derive(Deserialize)]
   struct Kind {
      #[serde(rename = "type")]
      kind: String,
   }
   let kind = serde_json::from_str::<Kind>(request).ok()?.kind;
   if kind != "set_video_source" && kind != "set_stream_source" {
      return None;
   }
   let asked = match serde_json::from_str::<Command>(request) {
      Ok(Command::SetVideoSource { id, kind } | Command::SetStreamSource { id, kind }) => {
         Request {
            id:   id.into_string(),
            kind: kind.unwrap_or_else(|| "screen".to_owned()),
         }
      },
      Err(_) => return Some(Err(Error::Unavailable)),
   };
   Some(validate(asked))
}

fn validate(asked: Request) -> Result<Request, Error> {
   let clean = |value: &str, max: usize| {
      !value.is_empty()
         && value.chars().count() <= max
         && value.chars().all(|c| !c.is_control())
   };
   let kind_clean = clean(&asked.kind, MAX_KIND)
      && asked
         .kind
         .chars()
         .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
   if clean(&asked.id, MAX_ID) && kind_clean {
      Ok(asked)
   } else {
      Err(Error::Unavailable)
   }
}

/// How long an ask waits for its stream start. A key press starts the
/// stream right after asking, so an older ask belongs to a start that never
/// came and must not steer a share picked by hand later.
const ASK_LIFE: Duration = Duration::from_secs(10);

/// The largest capacity a real source id string holds; anything above it
/// means the argument is not the `String` this build passes.
const MAX_CAP: u64 = 4096;

/// An asked source waiting for the next stream start.
struct Pending {
   id: String,
   at: Instant,
}

impl Pending {
   fn fresh(&self, now: Instant) -> bool {
      now.saturating_duration_since(self.at) <= ASK_LIFE
   }
}

static PENDING: Mutex<Option<Pending>> = Mutex::new(None);
static INSTALLED: AtomicBool = AtomicBool::new(false);

/// The Go Live start function: the return slot, the client state, the
/// source `String`, then flags in `r9` and four stack slots. Every slot is
/// forwarded untouched as a full word; the two spare slots only copy words
/// of the caller's frame that the original never reads.
type StartFn = unsafe extern "C" fn(
   usize,
   usize,
   *mut u64,
   usize,
   usize,
   usize,
   usize,
   usize,
   usize,
   usize,
) -> usize;

static ORIG_START: OnceLock<StartFn> = OnceLock::new();

/// Hooks the Go Live start function so an asked source becomes the source
/// it captures. Without the hook (no locator match) asks refuse, and
/// callers fall back to sharing what Discord picks.
pub fn install(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>) {
   match crate::located::VIDEO_PICK.get(ix) {
      Ok(addr) => {
         // SAFETY: the located start function, whose register and stack
         // arguments `StartFn` forwards word for word.
         if let Some(orig) = unsafe {
            crate::hook::<StartFn>(
               image,
               addr,
               start_detour as *const () as usize,
               "video_source: go live start hook failed",
            )
         } {
            let _ = ORIG_START.set(orig);
            INSTALLED.store(true, Ordering::Release);
            log::info!("video_source: go live start @ {addr:#x}");
         }
      },
      Err(err) => log::warn!("video_source: {err}"),
   }
}

/// Sets the video source to `asked` for the next stream start and answers
/// as a command reply would. Refuses until the start hook is installed:
/// the caller then starts the stream with no source set, as it always did.
pub fn set(asked: &Request) -> Result<String, Error> {
   if !INSTALLED.load(Ordering::Acquire) {
      return Err(Error::Unavailable);
   }
   let mut pending = PENDING.lock().unwrap_or_else(PoisonError::into_inner);
   *pending = Some(Pending {
      id: asked.id.clone(),
      at: Instant::now(),
   });
   Ok(r#"{"ok":null}"#.to_owned())
}

/// Runs in place of the Go Live start function: puts a fresh asked source
/// into its source argument, then runs the original.
#[allow(clippy::too_many_arguments)]
unsafe extern "C" fn start_detour(
   out: usize,
   state: usize,
   source: *mut u64,
   a3: usize,
   a4: usize,
   a5: usize,
   a6: usize,
   a7: usize,
   a8: usize,
   a9: usize,
) -> usize {
   let orig = *ORIG_START
      .get()
      .expect("the detour only runs once ORIG_START is set");
   let asked = PENDING
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .take()
      .filter(|asked| asked.fresh(Instant::now()));
   if let Some(asked) = asked {
      // SAFETY: `source` is the start function's own `String` argument,
      // owned by its caller for the length of this call.
      let before = unsafe { write_source(source, &asked.id) };
      match before {
         Some(before) => log::info!("video_source: go live source {before} -> {}", asked.id),
         None => log::warn!(
            "video_source: go live source has an unknown shape, not writing {}",
            asked.id
         ),
      }
   }
   // SAFETY: forwards every argument word as received.
   unsafe { orig(out, state, source, a3, a4, a5, a6, a7, a8, a9) }
}

/// Puts `id` in the `String` (capacity, pointer, length) at `source` and
/// returns the text it held. Text that fits goes into the buffer Discord
/// already owns. Longer text is leaked and stored with capacity 0: Discord
/// frees its strings with an allocator of its own, and a `String` of
/// capacity 0 frees nothing, so memory of ours never reaches it (Discord's
/// old buffer is left behind, a few bytes per share). `None`, and nothing
/// written, when the words do not look like a `String`.
///
/// # Safety
///
/// `source` is null or points at three readable, writable words.
unsafe fn write_source(source: *mut u64, id: &str) -> Option<String> {
   if source.is_null() {
      return None;
   }
   // SAFETY: the caller's contract.
   unsafe {
      let cap = source;
      let ptr = source.add(1).cast::<*mut u8>();
      let len = source.add(2);
      let (held_cap, held_ptr, held_len) = (*cap, *ptr, *len);
      if held_cap > MAX_CAP || held_len > MAX_CAP || held_ptr.is_null() {
         return None;
      }
      if held_cap != 0 && held_len > held_cap {
         return None;
      }
      let before = String::from_utf8_lossy(std::slice::from_raw_parts(
         held_ptr,
         held_len as usize,
      ))
      .into_owned();
      let new_len = id.len() as u64;
      if held_cap != 0 && new_len <= held_cap {
         std::ptr::copy_nonoverlapping(id.as_ptr(), held_ptr, id.len());
      } else {
         *ptr = Box::leak(id.to_owned().into_boxed_str()).as_mut_ptr();
         *cap = 0;
      }
      *len = new_len;
      Some(before)
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   fn ask(id: &str) -> Pending {
      Pending {
         id: id.to_owned(),
         at: Instant::now(),
      }
   }

   fn text(words: &[u64; 3]) -> &str {
      // SAFETY: the test wrote both words from live strings.
      unsafe {
         std::str::from_utf8_unchecked(std::slice::from_raw_parts(
            words[1] as *const u8,
            words[2] as usize,
         ))
      }
   }

   #[test]
   fn a_source_that_fits_reuses_discords_buffer() {
      let mut held = b"screen-handle:65669".to_vec();
      let mut arg = [19, held.as_mut_ptr() as u64, 19];
      let before = unsafe { write_source(arg.as_mut_ptr(), "screen-handle:65673") };
      assert_eq!(before.as_deref(), Some("screen-handle:65669"));
      assert_eq!(text(&arg), "screen-handle:65673");
      assert_eq!(arg[1], held.as_ptr() as u64);
      assert_eq!(arg[0], 19, "capacity stays Discord's");
   }

   #[test]
   fn a_longer_source_is_stored_so_discord_never_frees_it() {
      let mut held = b"s-1".to_vec();
      let mut arg = [3, held.as_mut_ptr() as u64, 3];
      unsafe { write_source(arg.as_mut_ptr(), "screen-handle:131073") };
      assert_eq!(text(&arg), "screen-handle:131073");
      assert_eq!(arg[0], 0);
      assert_eq!(held, b"s-1");
   }

   #[test]
   fn an_argument_of_another_shape_is_left_alone() {
      let mut held = b"screen-1111".to_vec();
      let ptr = held.as_mut_ptr() as u64;
      for mut arg in [[u64::MAX, ptr, 11], [11, 0, 11], [4, ptr, 11], [11, ptr, u64::MAX]] {
         let before = arg;
         assert!(unsafe { write_source(arg.as_mut_ptr(), "screen-22") }.is_none());
         assert_eq!(arg, before);
      }
      assert!(unsafe { write_source(std::ptr::null_mut(), "screen-22") }.is_none());
      assert_eq!(held, b"screen-1111");
   }

   #[test]
   fn an_old_ask_does_not_steer_a_later_share() {
      let asked = ask("screen-22");
      assert!(asked.fresh(asked.at + Duration::from_secs(1)));
      assert!(!asked.fresh(asked.at + ASK_LIFE + Duration::from_secs(1)));
   }

   fn asked(request: &str) -> Option<Result<Request, Error>> {
      parse(request)
   }

   fn ok(request: &str) -> Request {
      asked(request)
         .expect("the request is a video source ask")
         .expect("the ask is well formed")
   }

   #[test]
   fn parses_set_video_source_with_a_screen_kind() {
      assert_eq!(
         ok(r#"{"type":"set_video_source","id":"screen:left","kind":"screen"}"#),
         Request {
            id:   "screen:left".to_owned(),
            kind: "screen".to_owned(),
         }
      );
   }

   #[test]
   fn parses_the_older_name_and_defaults_the_kind_to_screen() {
      assert_eq!(
         ok(r#"{"type":"set_stream_source","id":"screen:main"}"#),
         Request {
            id:   "screen:main".to_owned(),
            kind: "screen".to_owned(),
         }
      );
   }

   #[test]
   fn a_numeric_id_becomes_its_text() {
      assert_eq!(
         ok(r#"{"type":"set_video_source","id":7,"kind":"window"}"#),
         Request {
            id:   "7".to_owned(),
            kind: "window".to_owned(),
         }
      );
   }

   #[test]
   fn other_commands_are_not_ours() {
      assert!(asked(r#"{"type":"start_stream"}"#).is_none());
      assert!(asked(r#"{"type":"voice_screens"}"#).is_none());
      assert!(asked("not json").is_none());
   }

   #[test]
   fn a_malformed_ask_refuses_instead_of_reaching_discord() {
      for request in [
         r#"{"type":"set_video_source"}"#,
         r#"{"type":"set_video_source","id":""}"#,
         r#"{"type":"set_video_source","id":true}"#,
         r#"{"type":"set_video_source","id":"screen:left","kind":"scr een"}"#,
         r#"{"type":"set_video_source","id":"screen:left","kind":3}"#,
      ] {
         assert!(
            matches!(asked(request), Some(Err(Error::Unavailable))),
            "{request}"
         );
      }
      let long_id = format!(r#"{{"type":"set_video_source","id":"{}"}}"#, "x".repeat(MAX_ID + 1));
      assert!(matches!(asked(&long_id), Some(Err(Error::Unavailable))));
   }

   #[test]
   fn setting_a_source_refuses_until_the_start_hook_is_installed() {
      let asked = Request {
         id:   "screen:left".to_owned(),
         kind: "screen".to_owned(),
      };
      assert!(matches!(set(&asked), Err(Error::Unavailable)));
   }
}
