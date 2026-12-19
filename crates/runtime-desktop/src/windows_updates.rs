//! The installed Setup owns release resolution and verification. Discord only
//! passes its build stamp and the identity of the offer the user accepted.
use std::{
   fs,
   io,
   os::windows::process::CommandExt as _,
   path::PathBuf,
   process::Command,
   sync::Once,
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
   tag:     String,
   remind:  u64,
   skipped: bool,
}

impl History {
   fn due(&self, time: u64) -> bool {
      self.build != VERSION || time < self.checked || time - self.checked >= CHECK
   }

   fn offer(&self, tag: &str, time: u64) -> bool {
      self.tag != tag
         || (!self.skipped && (time >= self.remind || self.remind.saturating_sub(time) > LATER))
   }

   fn remember(&mut self, tag: &str, skip: bool, time: u64) {
      self.tag = tag.to_owned();
      self.remind = time.saturating_add(LATER);
      self.skipped = skip;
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

fn setup(offer: Option<&Offer>) -> Option<String> {
   let dll = managed::managed()?;
   let stamp = fs::read_to_string(dll.with_file_name(managed::STAMP)).ok()?;
   if stamp.trim() != VERSION {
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

fn remember(tag: &str, skip: bool) {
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

fn restart() {
   if phoenix_runtime::discord::command("voice_state", "{}").is_ok_and(|s| idle(&s)) {
      crate::restart_after_update();
   } else {
      phoenix_ui_desktop::toast("Finish your call and reopen HaloCord to finish updating.");
   }
}

fn install(offer: &Offer) {
   let Some(slot) = phoenix_runtime::update::begin("Updating HaloCord…") else {
      phoenix_ui_desktop::toast("Another update is running. Try again from HaloCord Updates.");
      return;
   };
   phoenix_ui_desktop::toast("Downloading and checking the HaloCord update…");
   let success = setup(Some(offer)).is_some_and(|s| s.trim() == "installed");
   let mut notice = if success {
      let mut ready = Notice::plain(
         "HaloCord",
         "HaloCord updated",
         Some(
            "Restart to use the new build, or keep working and it’ll be ready the next time you \
             open HaloCord.",
         ),
      );
      ready.actions = vec![
         NoticeAction::new("Restart now", true, restart),
         NoticeAction::new("Restart later", false, || {}),
      ];
      ready
   } else {
      Notice::plain(
         "HaloCord",
         "Update couldn’t finish",
         Some(
            "Keep using this window. Open HaloCord Updates from Start to check again or repair \
             the install.",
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

fn check(shown: &mut Option<u64>) {
   if !config::load().auto_update {
      if let Some(id) = shown.take() {
         notices::dismiss(id);
      }
      return;
   }
   let mut history = read();
   let time = now();
   if !history.due(time) {
      return;
   }
   history.build = VERSION.to_owned();
   history.checked = time;
   if save(&history).is_err() {
      return;
   }
   let Some(reply) = setup(None) else { return };
   let offer = parse(&reply);
   if let Some(id) = *shown {
      if notices::is_shown(id) && offer.as_ref().is_some_and(|r| r.tag == history.tag) {
         return;
      }
      notices::dismiss(id);
      *shown = None;
   }
   let Some(offer) = offer else { return };
   if !config::load().auto_update || !history.offer(&offer.tag, time) {
      return;
   }
   let tag = offer.tag.clone();
   *shown = notices::show_when_ready(banner(offer), Duration::from_secs(30));
   if shown.is_some() {
      // Closing the card is a one-day deferral. Replace it only for a newer
      // release.
      history.remember(&tag, false, time);
      let _ = save(&history);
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
         let mut shown = None;
         loop {
            check(&mut shown);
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
      let restored: History = serde_json::from_slice(&serde_json::to_vec(&h).unwrap()).unwrap();
      assert!(!restored.offer("a", 51 + LATER * 7));
      assert!(restored.offer("b", 52));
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
