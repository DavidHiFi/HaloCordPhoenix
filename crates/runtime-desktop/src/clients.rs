//! Each libdiscord client `Client::new` builds, one per signed-in account,
//! kept so a plugin's request goes out with the session of the account in
//! front and never another's.

use std::{
   ffi::c_void,
   sync::{
      Mutex,
      OnceLock,
      PoisonError,
      atomic::{
         AtomicUsize,
         Ordering,
      },
   },
};

use phoenix_hook::image::Image;
use phoenix_sigs::locate::http;

/// `Client::new`'s future poll, Rust ABI.
type ClientPollFn = unsafe fn(*mut u8, *mut c_void) -> ClientPoll;

/// `Poll<Result<Client, E>>` in two registers: the variant, then the
/// client's `Arc` or the error.
#[repr(C)]
#[derive(Clone, Copy)]
struct ClientPoll {
   variant: usize,
   value:   usize,
}

const CLIENT_OK: usize = 0;

static ORIG_CLIENT_POLL: OnceLock<ClientPollFn> = OnceLock::new();
/// Every client seen, oldest first, each holding one strong count. A login
/// signed out stays here (nothing is ever freed), so who is signed in is read
/// from [`held_by_discord`] and the newest login of an account wins.
static KEPT: Mutex<Vec<usize>> = Mutex::new(Vec::new());

pub fn install(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>) {
   match crate::located::get("http::client_new", || http::client_new(ix)) {
      // SAFETY: runs from `prepare` before Discord builds a client, and
      // `client_poll_detour` has the poll's Rust-ABI signature.
      Ok(poll) => {
         if let Some(orig) = unsafe {
            crate::hook::<ClientPollFn>(
               image,
               poll,
               client_poll_detour as *const () as usize,
               "clients: Client::new hook failed",
            )
         } {
            let _ = ORIG_CLIENT_POLL.set(orig);
         }
      },
      Err(err) => log::warn!("clients: {err}"),
   }
}

unsafe fn client_poll_detour(future: *mut u8, cx: *mut c_void) -> ClientPoll {
   let orig = *ORIG_CLIENT_POLL
      .get()
      .expect("the detour only runs once ORIG_CLIENT_POLL is set");
   // SAFETY: forwards the poll's arguments.
   let polled = unsafe { orig(future, cx) };
   if polled.variant == CLIENT_OK && polled.value != 0 {
      keep(polled.value);
      log::info!("clients: a client is ready");
   }
   polled
}

/// Keeps `arc` alive with one strong count, the first time it is seen.
fn keep(arc: usize) {
   let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
   if !kept.contains(&arc) {
      // ponytail: each client keeps one strong count for the app's life, one
      // per account login, so it never adds up.
      // SAFETY: `arc` is a live client `Arc`, whose strong count is its first
      // word.
      unsafe { (*(arc as *const AtomicUsize)).fetch_add(1, Ordering::Relaxed) };
      kept.push(arc);
   }
}

/// Whether Discord's clients are kept as they come up, so their own memory
/// can say which credential each account signs in with.
pub fn kept() -> bool {
   ORIG_CLIENT_POLL.get().is_some()
}

/// How far into a client's `ArcInner` its session is looked for. 2.0.100825
/// keeps it at 0x338 on Linux.
const SESSION_SPAN: usize = 0x800;
/// A longer string is no credential, which keeps a stray match from reading
/// far.
const MAX_CREDENTIAL: usize = 0x400;

/// The credentials Discord's clients signed in as `user` hold right now, read
/// from each client's own memory to be compared and dropped, never logged or
/// kept.
///
/// A client keeps its credential as an `Arc<String>` directly followed by the
/// user id it signs in as, so a slot counts only when that user id sits right
/// after it. Nothing assumes where the pair sits, and a build that splits it
/// pairs no credential, so plugin requests get no session rather than another
/// account's.
///
/// Only the account's current login counts: its newest client Discord still
/// holds, else (for the account in front, whose requests must keep working
/// if Discord's own count can't be told) its newest client. A login signed
/// out and replaced never lends its credential.
pub fn credentials_of(user: &str) -> Vec<Vec<u8>> {
   let Ok(user) = user.parse::<u64>() else {
      return Vec::new();
   };
   let kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner).clone();
   newest_of(&kept, held_by_discord, |arc| credentials_in(arc, user))
      .or_else(|| newest_of(&kept, |_| true, |arc| credentials_in(arc, user)))
      .unwrap_or_default()
}

/// The credentials of `user`'s login that Discord still holds, and none when
/// that account has none signed in: for acting as a chosen account, where a
/// login signed out must never be used.
pub fn signed_in_credentials_of(user: &str) -> Vec<Vec<u8>> {
   let Ok(user) = user.parse::<u64>() else {
      return Vec::new();
   };
   let kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner).clone();
   newest_of(&kept, held_by_discord, |arc| credentials_in(arc, user)).unwrap_or_default()
}

/// Whether Discord itself still holds the client `arc`: its strong count is
/// above the one [`keep`] added. A login signed out is dropped by Discord, and
/// only that count is left.
fn held_by_discord(arc: usize) -> bool {
   // SAFETY: `arc` is in `KEPT`, whose strong count keeps its `ArcInner`
   // alive; the strong count is its first word.
   let strong = unsafe { (*(arc as *const AtomicUsize)).load(Ordering::Acquire) };
   held_beyond_ours(strong)
}

const fn held_beyond_ours(strong: usize) -> bool {
   strong > 1
}

/// What `of` reads from the newest client in `kept` (oldest first) that
/// passes `live` and has any: a client is one account's login, and only a
/// login of that account holds its credential beside its user id. Clients
/// `live` refuses are never read.
fn newest_of(
   kept: &[usize],
   live: impl Fn(usize) -> bool,
   of: impl Fn(usize) -> Vec<Vec<u8>>,
) -> Option<Vec<Vec<u8>>> {
   kept.iter()
      .rev()
      .copied()
      .filter(|&arc| live(arc))
      .map(of)
      .find(|found| !found.is_empty())
}

/// The `Arc<String>` beside `user` in the client `arc`, which [`keep`] holds
/// alive. Reads go through `read_memory`, so a field Discord swaps meanwhile
/// fails the comparison instead of faulting.
fn credentials_in(arc: usize, user: u64) -> Vec<Vec<u8>> {
   let Some(client) = phoenix_hook::x86::read_memory(arc, SESSION_SPAN) else {
      return Vec::new();
   };
   let words = client
      .as_chunks::<8>()
      .0
      .iter()
      .map(|word| u64::from_le_bytes(*word))
      .collect::<Vec<_>>();
   words
      .windows(2)
      .filter(|pair| pair[1] == user)
      .filter_map(|pair| usize::try_from(pair[0]).ok())
      .filter_map(shared_string)
      .collect()
}

/// The bytes of the `String` in the `ArcInner` at `inner`: the strong and
/// weak counts, then `cap`, `ptr` and `len`.
fn shared_string(inner: usize) -> Option<Vec<u8>> {
   if inner == 0 || !inner.is_multiple_of(8) {
      return None;
   }
   let header = phoenix_hook::x86::read_memory(inner, 0x28).filter(|bytes| bytes.len() == 0x28)?;
   let word = |at: usize| {
      header[at..at + 8]
         .try_into()
         .map_or(0, usize::from_le_bytes)
   };
   let (strong, weak, cap, ptr, len) = (word(0), word(8), word(0x10), word(0x18), word(0x20));
   let shaped = (1..=u32::MAX as usize).contains(&strong)
      && (1..=u32::MAX as usize).contains(&weak)
      && ptr != 0
      && (1..=MAX_CREDENTIAL).contains(&len)
      && len <= cap;
   if !shaped {
      return None;
   }
   phoenix_hook::x86::read_memory(ptr, len).filter(|bytes| bytes.len() == len)
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn a_credential_counts_only_beside_its_user_id() {
      let credential = std::sync::Arc::new("a-1".to_owned());
      let inner = std::sync::Arc::as_ptr(&credential) as usize - 0x10;
      // A client's words: something else, the credential, then its user id.
      let mut client = vec![0; SESSION_SPAN / 8];
      client[..5].copy_from_slice(&[7, inner, 42, inner, 43]);
      let arc = client.as_ptr() as usize;
      assert_eq!(credentials_in(arc, 42), vec![b"a-1".to_vec()]);
      assert_eq!(credentials_in(arc, 43), vec![b"a-1".to_vec()]);
      assert_eq!(credentials_in(arc, 7), Vec::<Vec<u8>>::new());
      assert_eq!(credentials_in(arc, 1), Vec::<Vec<u8>>::new());
   }

   #[test]
   fn an_account_acts_only_through_its_newest_login_discord_holds() {
      // Logins oldest first: 1 and 3 are one account's, 2 another's.
      let kept = [1, 2, 3];
      let of = |user: &'static str| {
         move |arc: usize| {
            let account = if arc == 2 { "b" } else { "a" };
            if account == user { vec![vec![u8::try_from(arc).unwrap()]] } else { Vec::new() }
         }
      };
      let held = |live: &'static [usize]| move |arc: usize| live.contains(&arc);
      assert_eq!(newest_of(&kept, held(&[1, 2, 3]), of("a")), Some(vec![vec![3]]));
      assert_eq!(newest_of(&kept, held(&[1, 2]), of("a")), Some(vec![vec![1]]));
      assert_eq!(newest_of(&kept, held(&[2]), of("a")), None);
      assert_eq!(newest_of(&kept, held(&[1, 3]), of("b")), None);
      assert_eq!(newest_of(&kept, held(&[1, 2, 3]), of("c")), None);
      // A client Discord let go is never read.
      let read = std::cell::RefCell::new(Vec::new());
      let reading = |arc: usize| {
         read.borrow_mut().push(arc);
         of("b")(arc)
      };
      assert_eq!(newest_of(&kept, held(&[2]), reading), Some(vec![vec![2]]));
      assert_eq!(*read.borrow(), vec![2]);
      assert!(!held_beyond_ours(1));
      assert!(held_beyond_ours(2));
   }
}
