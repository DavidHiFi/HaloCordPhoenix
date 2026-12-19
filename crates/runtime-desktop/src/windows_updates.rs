//! The installed Setup owns release resolution and verification. Discord only
//! passes its build stamp and the identity of the offer the user accepted.
use std::{
   collections::BTreeMap,
   fs,
   io,
   os::windows::process::CommandExt as _,
   path::PathBuf,
   process::Command,
   sync::{Mutex, Once},
   thread,
   time::{
      Duration,
      SystemTime,
   },
};

use phoenix_runtime::update::VERSION;
use serde::{
   Deserialize,
   Serialize,
};

use crate::{
   config,
   managed,
   notices::{
      self,
      Notice,
      NoticeAction,
   },
};

const CHECK: u64 = 4 * 3600;
const LATER: u64 = 24 * 3600;

fn now() -> u64 {
   SystemTime::now()
      .duration_since(SystemTime::UNIX_EPOCH)
      .unwrap_or_default()
      .as_secs()
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct History {
   build:   String,
   checked: u64,
   // A skipped tag stays skipped across channel switches. A timestamp
   // means snoozed until that time, None means skipped.
   decisions: BTreeMap<String, Option<u64>>,
}

impl History {
   fn due(&self, time: u64) -> bool {
      self.build != VERSION || time < self.checked || time - self.checked >= CHECK
   }

   fn offer(&self, tag: &str, time: u64) -> bool {
      match self.decisions.get(tag) {
         None => true,
         Some(None) => false,
         Some(Some(until)) => time >= *until || until.saturating_sub(time) > LATER,
      }
   }

   fn remember(&mut self, tag: &str, skip: bool, time: u64) {
      self.decisions.retain(|_, until| until.is_none_or(|u| u > time && u - time <= LATER));
      self.decisions.insert(tag.to_owned(), (!skip).then(|| time.saturating_add(LATER)));
   }
}

#[derive(Clone, Debug, PartialEq)]
struct Offer {
   channel: String,
   tag:     String,
   digest:  String,
}

fn parse(reply: &str) -> Option<Offer> {
   let mut fields = reply.split_ascii_whitespace();
   let channel = fields.next()?;
   let prefix = match channel {
      "Stable" => "halocord-",
      "Nightly" => "nightly-",
      "Developer" => "developer-",
      _ => return None,
   };
   let tag = fields.next()?;
   let sha = tag.strip_prefix(prefix)?;
   let digest = fields.next()?;
   if fields.next().is_some()
      || sha.len() != 12
      || digest.len() != 64
      || !sha
         .bytes()
         .chain(digest.bytes())
         .all(|b| b.is_ascii_hexdigit())
   {
      return None;
   }
   Some(Offer {
      channel: channel.into(),
      tag:     tag.into(),
      digest:  digest.into(),
   })
}

fn installed() -> Option<String> {
   let dll = managed::managed()?;
   let stamp = fs::read_to_string(dll.with_file_name(managed::STAMP)).ok()?;
   let version = stamp.trim();
   (!version.is_empty() && dll.is_file() && dll.with_file_name("HaloCordPhoenix.exe").is_file())
      .then(|| version.to_owned())
}

fn setup(offer: Option<&Offer>) -> Option<String> {
   let dll = managed::managed()?;
   if installed().as_deref() != Some(VERSION) {
      return None;
   }
   let mut cmd = Command::new(dll.with_file_name("HaloCordPhoenix-Setup.exe"));
   cmd.creation_flags(0x0800_0000)
      .args(["--desktop-update", VERSION]);
   if let Some(release) = offer {
      cmd.args([&release.tag, &release.digest]);
   }
   let output = cmd.output().ok()?;
   output
      .status
      .success()
      .then(|| String::from_utf8(output.stdout).ok())?
}

fn history_file() -> Option<PathBuf> {
   Some(phoenix_runtime::state()?.home.join("halocord-updates.json"))
}

fn read() -> History {
   history_file()
      .and_then(|p| fs::read(p).ok())
      .and_then(|v| serde_json::from_slice(&v).ok())
      .unwrap_or_default()
}

fn save(history: &History) -> io::Result<()> {
   let path = history_file().ok_or_else(|| io::Error::other("Profile unavailable"))?;
   let temp = path.with_extension("json.tmp");
   fs::write(&temp, serde_json::to_vec(history)?)?;
   fs::rename(temp, path)
}

static HISTORY: Mutex<()> = Mutex::new(());
static SHOWN: Mutex<Option<(u64, Offer)>> = Mutex::new(None);

fn remember(tag: &str, skip: bool) {
   let _guard = HISTORY.lock().unwrap_or_else(|e| e.into_inner());
   let mut history = read();
   history.remember(tag, skip, now());
   if save(&history).is_err() {
      phoenix_ui_desktop::toast("Couldn't save the update reminder.");
   } else {
      phoenix_ui_desktop::toast(if skip {
         "Skipped this release."
      } else {
         "We'll remind you tomorrow."
      });
   }
}

fn idle(reply: &str) -> bool {
   serde_json::from_str::<serde_json::Value>(reply)
      .is_ok_and(|v| v["connected"] == false && v["channel_id"].is_null() && v["streaming"] != true)
}

fn restart(target: &str) {
   if installed().as_deref() != Some(target) {
      phoenix_ui_desktop::toast("The installation changed. Check for updates again.");
   } else if phoenix_runtime::discord::command("voice_state", "{}").is_ok_and(|s| idle(&s)) {
      crate::restart_after_update();
   } else {
      phoenix_ui_desktop::toast("Finish your call and reopen HaloCord to finish updating.");
   }
}

fn ready(target: String, warning: bool) -> Notice {
   let body = if warning {
      "The new files are installed. Run Repair to restore missing shortcuts."
   } else {
      "Restart now or keep working. To restart later, choose Check for Updates again or reopen HaloCord."
   };
   let mut notice = Notice::plain("HaloCord", "HaloCord updated", Some(body));
   notice.duration = None;
   notice.actions = vec![
      NoticeAction::new("Restart now", true, move || restart(&target)),
      NoticeAction::new("Restart later", false, || {}),
   ];
   notice
}

fn install(offer: &Offer) {
   let Some(slot) = phoenix_runtime::update::begin("Updating HaloCord…") else {
      phoenix_ui_desktop::toast("Another update is running. Try again from HaloCord Updates.");
      return;
   };
   phoenix_ui_desktop::toast("Downloading and checking the HaloCord update…");
   let reply = setup(Some(offer)).unwrap_or_default();
   let pending = installed().filter(|version| {
      version != VERSION && matches!(reply.trim(), "installed" | "installed-with-warning")
   });
   let success = pending.is_some();
   let mut notice = if let Some(target) = pending {
      ready(target, reply.trim() == "installed-with-warning")
   } else {
      let _guard = HISTORY.lock().unwrap_or_else(|e| e.into_inner());
      let mut history = read();
      history.decisions.remove(&offer.tag);
      let _ = save(&history);
      Notice::plain(
         "HaloCord",
         "Update couldn’t finish",
         Some(
            "Choose Check for Updates to retry. If Setup reports an incompatible Phoenix build, keep your current version until a compatible release is available.",
         ),
      )
   };
   slot.finish(Some(notice.title.clone()));
   notice.duration = None;
   if notices::show(notice).is_none() {
      phoenix_ui_desktop::toast(if success {
         "HaloCord updated. Restart when ready."
      } else {
         "Open HaloCord Updates to try again."
      });
   }
}

fn banner(offer: Offer) -> Notice {
   let mut notice = Notice::plain(
      "HaloCord",
      "Update available",
      Some(&format!(
         "A new {} build is ready. You can restart later. Skipping applies only to this release.",
         offer.channel
      )),
   );
   let later = offer.tag.clone();
   let skip = offer.tag.clone();
   notice.duration = None;
   notice.actions = vec![
      NoticeAction::new("Update", true, move || install(&offer)),
      NoticeAction::new("Remind later", false, move || remember(&later, false)),
      NoticeAction::new("Skip version", false, move || remember(&skip, true)),
   ];
   notice
}

fn check(manual: bool) {
   let Ok(mut shown) = SHOWN.try_lock() else {
      if manual {
         phoenix_ui_desktop::toast("HaloCord is already checking for updates.");
      }
      return;
   };
   if !manual && !config::load().auto_update {
      if let Some((id, _)) = shown.take() {
         notices::dismiss(id);
      }
      return;
   }
   if let Some(target) = installed().filter(|v| v != VERSION) {
      if let Some((id, _)) = shown.take() {
         notices::dismiss(id);
      }
      if manual && notices::show(ready(target, false)).is_none() {
         phoenix_ui_desktop::toast("Reopen HaloCord to use the installed build.");
      }
      return;
   }
   let time = now();
   if !manual && !read().due(time) {
      return;
   }
   let Some(reply) = setup(None) else {
      if manual {
         phoenix_ui_desktop::toast("Couldn’t verify this HaloCord build. Open HaloCord Updates from Start.");
      }
      return;
   };
   let offer = parse(&reply);
   if let Some((id, previous)) = shown.as_ref() {
      if notices::is_shown(*id) && offer.as_ref() == Some(previous) {
         return;
      }
      notices::dismiss(*id);
      *shown = None;
   }
   let _guard = HISTORY.lock().unwrap_or_else(|e| e.into_inner());
   let mut history = read();
   history.build = VERSION.to_owned();
   history.checked = time;
   let _ = save(&history);
   let Some(offer) = offer else {
      if manual {
         phoenix_ui_desktop::toast(if reply.trim() == "current" {
            "No newer HaloCord build is available on this channel."
         } else {
            "Open HaloCord Updates from Start to check this build."
         });
      }
      return;
   };
   if !manual && (!config::load().auto_update || !history.offer(&offer.tag, time)) {
      return;
   }
   if let Some(id) = notices::show_when_ready(banner(offer.clone()), Duration::from_secs(5)) {
      if history.offer(&offer.tag, time) {
         history.remember(&offer.tag, false, time);
      }
      let _ = save(&history);
      *shown = Some((id, offer));
   } else {
      phoenix_ui_desktop::toast("Update available. Open HaloCord Updates from Start.");
   }
}

pub fn manual() {
   if !halocord_paths::upstream_updates() && managed::managed().is_some() {
      thread::spawn(|| check(true));
   }
}

pub fn disabled() {
   if let Ok(mut shown) = SHOWN.try_lock()
      && let Some((id, _)) = shown.take()
   {
      notices::dismiss(id);
   }
}

pub fn start() {
   static START: Once = Once::new();
   if halocord_paths::upstream_updates() || managed::managed().is_none() {
      return;
   }
   START.call_once(|| {
      thread::spawn(|| {
         thread::sleep(Duration::from_secs(45));
         loop {
            check(false);
            thread::sleep(Duration::from_secs(CHECK));
         }
      });
   });
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn decisions_are_per_release_and_survive_restart() {
      let mut h = History {
         build: VERSION.into(),
         checked: 50,
         ..History::default()
      };
      assert!(!h.due(50 + CHECK - 1));
      assert!(h.due(50 + CHECK));
      assert!(h.due(49));
      h.remember("a", false, 50);
      assert!(!h.offer("a", 51));
      assert!(h.offer("a", 50 + LATER));
      assert!(h.offer("b", 51));
      h.remember("a", true, 51);
      h.remember("b", false, 52);
      let restored: History = serde_json::from_slice(&serde_json::to_vec(&h).unwrap()).unwrap();
      assert!(!restored.offer("a", 51 + LATER * 7));
      assert!(!restored.offer("b", 52));
      assert!(restored.offer("b", 52 + LATER));
      assert!(restored.offer("c", 52));
   }

   #[test]
   fn desktop_only_recognises_complete_offers() {
      let hash = "a".repeat(64);
      let reply = format!("Nightly nightly-012345abcdef {hash}");
      let notice = banner(parse(&reply).unwrap());
      assert_eq!(
         notice
            .actions
            .iter()
            .map(|a| a.label.as_str())
            .collect::<Vec<_>>(),
         ["Update", "Remind later", "Skip version"]
      );
      assert!(notice.duration.is_none());
      let staged = ready("target".into(), true);
      assert!(staged.body.unwrap().contains("Repair"));
      assert_eq!(staged.actions[0].label, "Restart now");
      assert_eq!(staged.actions[1].label, "Restart later");
      assert!(parse("current").is_none());
      assert!(parse(&reply.replace("Nightly", "Developer")).is_none());
      assert!(parse(&format!("{reply} extra")).is_none());
      assert!(parse("Stable halocord-012345abcdef abc").is_none());
   }

   #[test]
   fn no_restart_during_calls_or_unconfirmed_state() {
      assert!(idle(r#"{"connected":false}"#));
      for s in [
         "{}",
         "unknown",
         r#"{"connected":true}"#,
         r#"{"connected":false,"channel_id":"123"}"#,
         r#"{"connected":false,"streaming":true}"#,
      ] {
         assert!(!idle(s));
      }
   }
}
