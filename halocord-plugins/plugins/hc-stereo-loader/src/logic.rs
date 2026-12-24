//! The INI PhoenixStereo reads, built and clamped here, kept free of Sunbird so it tests on the
//! host.

pub(crate) const STUDIO: &str = "studio";

/// Phoenix profile names are identifiers. Accept new names without inventing a fallback.
pub(crate) fn valid_profile(name: &str) -> bool {
   !name.is_empty() && name.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

pub(crate) trait ProfileHost {
   fn saved(&self) -> Result<Option<String>, String>;
   fn save(&self, profile: Option<&str>) -> Result<(), String>;
   async fn current(&self) -> Result<String, String>;
   async fn select(&self, profile: &str) -> Result<(), String>;
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ProfileChange {
   Enabled,
   Restored,
   AlreadyStudio,
   ChangedElsewhere,
}

async fn restore(host: &impl ProfileHost, previous: &str) -> Result<(), String> {
   // Phoenix can report a command failure even if the profile took effect.
   let selection = host.select(previous).await;
   if host.current().await.as_deref() != Ok(previous) {
      return Err(selection.err().unwrap_or_else(|| "previous profile was not confirmed".into()));
   }
   host.save(None)
}

/// Changes the input profile only after keeping the exact value to put back.
pub(crate) async fn toggle_profile(host: &impl ProfileHost) -> Result<ProfileChange, String> {
   let saved = host.saved()?;
   let current = host.current().await?;
   if let Some(previous) = saved {
      if current == STUDIO {
         restore(host, &previous).await?;
         return Ok(ProfileChange::Restored);
      }
      // The profile may have changed in Discord while the button was active.
      host.save(None)?;
      return Ok(if current == previous {
         ProfileChange::Restored
      } else {
         ProfileChange::ChangedElsewhere
      });
   }
   if current == STUDIO {
      return Ok(ProfileChange::AlreadyStudio);
   }

   host.save(Some(&current))?;
   let selection = host.select(STUDIO).await;
   let observed = host.current().await;
   if selection.is_ok() && observed.as_deref() == Ok(STUDIO) {
      return Ok(ProfileChange::Enabled);
   }
   let failure = selection.err().unwrap_or_else(|| "Studio was not confirmed".into());
   if observed.as_deref() == Ok(current.as_str()) {
      host.save(None)?;
   } else {
      restore(host, &current).await?;
   }
   Err(failure)
}

/// The settings as the INI takes them.
pub struct Wanted {
   pub enabled:          bool,
   pub gain_db:          f64,
   pub cbr:              bool,
   pub force_celt:       bool,
   pub music_signal:     bool,
   pub fullband:         bool,
   pub disable_dtx:      bool,
   pub complexity:       f64,
   pub lsb_depth:        f64,
   pub apm_stereo_guard: bool,
   pub raw_pcm:          bool,
   pub verbose_stats:    bool,
   pub ui_enabled:       bool,
}

/// PhoenixStereo's gain range, in decibels.
pub const MIN_GAIN_DB: f64 = -12.0;
pub const MAX_GAIN_DB: f64 = 30.0;

/// `value` clamped to PhoenixStereo's gain range and rounded to whole decibels.
#[must_use]
pub fn gain_db(value: f64) -> i16 {
   #[expect(clippy::cast_possible_truncation, reason = "clamped to -12..=30 first")]
   let whole = value.clamp(MIN_GAIN_DB, MAX_GAIN_DB).round() as i16;
   whole
}

/// `value` clamped to Opus's 0 to 10 effort and rounded.
#[must_use]
pub fn complexity(value: f64) -> u8 {
   #[expect(clippy::cast_possible_truncation, reason = "clamped to 0..=10 first")]
   let whole = value.clamp(0.0, 10.0).round() as u8;
   whole
}

/// `value` clamped to Opus's 8 to 24 bit sample depth and rounded.
#[must_use]
pub fn lsb_depth(value: f64) -> u8 {
   #[expect(clippy::cast_possible_truncation, reason = "clamped to 8..=24 first")]
   let whole = value.clamp(8.0, 24.0).round() as u8;
   whole
}

/// A yes or no as the INI writes it.
fn flag(value: bool) -> &'static str {
   if value { "true" } else { "false" }
}

/// The `key=value` lines PhoenixStereo reads from `phoenix_stereo.ini`.
#[must_use]
pub fn lines(wanted: &Wanted) -> String {
   format!(
      "enabled={}\ngain_db={}\ncbr={}\nforce_celt={}\nmusic_signal={}\nfullband={}\n\
       disable_dtx={}\ncomplexity={}\nlsb_depth={}\napm_stereo_guard={}\nraw_pcm={}\n\
       verbose_stats={}\nui_enabled={}\n",
      flag(wanted.enabled),
      gain_db(wanted.gain_db),
      flag(wanted.cbr),
      flag(wanted.force_celt),
      flag(wanted.music_signal),
      flag(wanted.fullband),
      flag(wanted.disable_dtx),
      complexity(wanted.complexity),
      lsb_depth(wanted.lsb_depth),
      flag(wanted.apm_stereo_guard),
      flag(wanted.raw_pcm),
      flag(wanted.verbose_stats),
      flag(wanted.ui_enabled),
   )
}

#[cfg(test)]
mod tests {
   use super::*;

   use std::{
      cell::{Cell, RefCell},
      collections::VecDeque,
      future::Future,
      pin::pin,
      task::{Context, Poll, Waker},
   };

   #[derive(Clone, Copy, Default)]
   enum Selection {
      #[default]
      Apply,
      Refuse,
      ApplyThenFail,
      Ignore,
      SelectWrongProfile,
   }

   struct Device {
      current: RefCell<String>,
      saved: RefCell<Option<String>>,
      fail_save: Cell<bool>,
      reads: Cell<u32>,
      fail_reads: Vec<u32>,
      writes: RefCell<Vec<String>>,
      selections: RefCell<VecDeque<Selection>>,
   }

   impl Device {
      fn new(current: &str) -> Self {
         Self {
            current: RefCell::new(current.into()),
            saved: RefCell::new(None),
            fail_save: Cell::new(false),
            reads: Cell::new(0),
            fail_reads: Vec::new(),
            writes: RefCell::new(Vec::new()),
            selections: RefCell::new(VecDeque::new()),
         }
      }

      fn toggle(&self) -> Result<ProfileChange, String> {
         let future = pin!(toggle_profile(self));
         match future.poll(&mut Context::from_waker(Waker::noop())) {
            Poll::Ready(result) => result,
            Poll::Pending => panic!("the offline device completes immediately"),
         }
      }
   }

   impl ProfileHost for Device {
      fn saved(&self) -> Result<Option<String>, String> {
         Ok(self.saved.borrow().clone())
      }

      fn save(&self, profile: Option<&str>) -> Result<(), String> {
         if self.fail_save.get() {
            return Err("storage refused the change".into());
         }
         self.saved.replace(profile.map(str::to_owned));
         Ok(())
      }

      async fn current(&self) -> Result<String, String> {
         let read = self.reads.get() + 1;
         self.reads.set(read);
         if self.fail_reads.contains(&read) {
            return Err("input profile unavailable".into());
         }
         Ok(self.current.borrow().clone())
      }

      async fn select(&self, profile: &str) -> Result<(), String> {
         self.writes.borrow_mut().push(profile.into());
         let selection = self.selections.borrow_mut().pop_front().unwrap_or_default();
         if matches!(selection, Selection::Apply | Selection::ApplyThenFail) {
            self.current.replace(profile.into());
         }
         if matches!(selection, Selection::SelectWrongProfile) {
            self.current.replace("another_profile".into());
         }
         match selection {
            Selection::Apply | Selection::Ignore | Selection::SelectWrongProfile => Ok(()),
            Selection::Refuse | Selection::ApplyThenFail => Err("selection failed".into()),
         }
      }
   }

   #[test]
   fn saves_and_restores_each_exact_profile() {
      for profile in ["custom", "voice_isolation", "my_next_profile"] {
         let device = Device::new(profile);
         assert_eq!(device.toggle(), Ok(ProfileChange::Enabled));
         assert_eq!(device.current.borrow().as_str(), STUDIO);
         assert_eq!(device.saved.borrow().as_deref(), Some(profile));
         let reopened = Device::new(STUDIO);
         reopened.saved.replace(device.saved.take());
         assert_eq!(reopened.toggle(), Ok(ProfileChange::Restored));
         assert_eq!(reopened.current.borrow().as_str(), profile);
         assert!(reopened.saved.borrow().is_none());
      }
   }

   #[test]
   fn preexisting_studio_profile_has_nothing_to_restore() {
      let device = Device::new(STUDIO);
      assert_eq!(device.toggle(), Ok(ProfileChange::AlreadyStudio));
      assert!(device.writes.borrow().is_empty());
      assert!(device.saved.borrow().is_none());
   }

   #[test]
   fn unreadable_or_unsavable_profile_cannot_be_changed() {
      let mut device = Device::new("custom");
      device.fail_reads = vec![1];
      assert!(device.toggle().is_err());
      device.fail_save.set(true);
      assert!(device.toggle().is_err());
      assert!(device.writes.borrow().is_empty());
      assert_eq!(device.current.borrow().as_str(), "custom");
   }

   #[test]
   fn refused_or_ignored_studio_leaves_the_current_profile_in_place() {
      for selection in [Selection::Refuse, Selection::Ignore] {
         let device = Device::new("custom");
         device.selections.borrow_mut().push_back(selection);
         assert!(device.toggle().is_err());
         assert_eq!(&*device.writes.borrow(), &[STUDIO]);
         assert_eq!(device.current.borrow().as_str(), "custom");
         assert!(device.saved.borrow().is_none());
      }
   }

   #[test]
   fn rolls_back_partial_or_unconfirmed_studio_selection() {
      for selection in [Selection::ApplyThenFail, Selection::Apply, Selection::SelectWrongProfile] {
         let mut device = Device::new("custom");
         if matches!(selection, Selection::Apply) {
            device.fail_reads = vec![2];
         }
         device.selections.borrow_mut().push_back(selection);
         assert!(device.toggle().is_err());
         assert_eq!(&*device.writes.borrow(), &[STUDIO, "custom"]);
         assert_eq!(device.current.borrow().as_str(), "custom");
         assert!(device.saved.borrow().is_none());
      }
   }

   #[test]
   fn an_unconfirmed_restore_keeps_the_original_for_retry() {
      let device = Device::new("custom");
      device.selections.replace(VecDeque::from([Selection::ApplyThenFail, Selection::Refuse]));
      assert!(device.toggle().is_err());
      assert_eq!(device.current.borrow().as_str(), STUDIO);
      assert_eq!(device.saved.borrow().as_deref(), Some("custom"));
      device.selections.borrow_mut().push_back(Selection::Ignore);
      assert!(device.toggle().is_err());
      assert_eq!(device.saved.borrow().as_deref(), Some("custom"));
      device.selections.borrow_mut().push_back(Selection::ApplyThenFail);
      assert_eq!(device.toggle(), Ok(ProfileChange::Restored));
      assert_eq!(device.current.borrow().as_str(), "custom");
      assert!(device.saved.borrow().is_none());
   }

   #[test]
   fn leaves_a_manually_selected_profile_in_place() {
      let device = Device::new("custom");
      assert_eq!(device.toggle(), Ok(ProfileChange::Enabled));
      device.current.replace("voice_isolation".into());
      assert_eq!(device.toggle(), Ok(ProfileChange::ChangedElsewhere));
      assert_eq!(&*device.writes.borrow(), &[STUDIO]);
      assert_eq!(device.current.borrow().as_str(), "voice_isolation");
      assert!(device.saved.borrow().is_none());
   }

   #[test]
   fn already_restored_profile_only_needs_to_clear_the_saved_value() {
      let mut device = Device::new("custom");
      device.fail_reads = vec![4];
      assert_eq!(device.toggle(), Ok(ProfileChange::Enabled));
      assert!(device.toggle().is_err());
      assert_eq!(device.current.borrow().as_str(), "custom");
      assert_eq!(device.saved.borrow().as_deref(), Some("custom"));
      assert_eq!(device.toggle(), Ok(ProfileChange::Restored));
      assert_eq!(&*device.writes.borrow(), &[STUDIO, "custom"]);
      assert!(device.saved.borrow().is_none());
   }

   #[test]
   fn profile_names_are_safe_to_serialize_as_json_strings() {
      assert!(valid_profile("voice_isolation"));
      for invalid in ["", "\"studio\"", "custom\n", "voice isolation", "\\x"] {
         assert!(!valid_profile(invalid));
      }
   }

   fn wanted() -> Wanted {
      Wanted {
         enabled:          true,
         gain_db:          6.0,
         cbr:              true,
         force_celt:       true,
         music_signal:     true,
         fullband:         true,
         disable_dtx:      true,
         complexity:       10.0,
         lsb_depth:        24.0,
         apm_stereo_guard: true,
         raw_pcm:          true,
         verbose_stats:    false,
         ui_enabled:       false,
      }
   }

   #[test]
   fn every_key_phoenix_stereo_reads_is_written() {
      let text = lines(&wanted());
      for key in [
         "enabled",
         "gain_db",
         "cbr",
         "force_celt",
         "music_signal",
         "fullband",
         "disable_dtx",
         "complexity",
         "lsb_depth",
         "apm_stereo_guard",
         "raw_pcm",
         "verbose_stats",
         "ui_enabled",
      ] {
         assert!(text.lines().any(|line| line.starts_with(&format!("{key}="))), "{key} missing");
      }
      assert!(text.contains("gain_db=6\n"));
      assert!(text.contains("ui_enabled=false\n"));
   }

   #[test]
   fn plugin_defaults_render_the_hooks_own_defaults() {
      // The cogwheel defaults in lib.rs, off at first: gain flat, every encoder
      // switch on, full effort and depth, and no overlay window.
      let text = lines(&Wanted {
         enabled:          true,
         gain_db:          0.0,
         cbr:              true,
         force_celt:       true,
         music_signal:     true,
         fullband:         true,
         disable_dtx:      true,
         complexity:       10.0,
         lsb_depth:        24.0,
         apm_stereo_guard: true,
         raw_pcm:          true,
         verbose_stats:    false,
         ui_enabled:       false,
      });
      assert!(text.contains("gain_db=0\n"), "{text}");
      assert!(text.contains("complexity=10\n"), "{text}");
      assert!(text.contains("lsb_depth=24\n"), "{text}");
      assert!(text.contains("ui_enabled=false\n"), "{text}");
      assert!(text.contains("raw_pcm=true\n"), "{text}");
      assert!(text.contains("verbose_stats=false\n"), "{text}");
   }

   #[test]
   fn numbers_are_clamped_to_what_opus_takes() {
      assert_eq!(gain_db(99.0), 30);
      assert_eq!(gain_db(-99.0), -12);
      assert_eq!(gain_db(2.4), 2);
      assert_eq!(gain_db(2.6), 3);
      assert_eq!(complexity(99.0), 10);
      assert_eq!(complexity(-1.0), 0);
      assert_eq!(lsb_depth(99.0), 24);
      assert_eq!(lsb_depth(0.0), 8);
   }
}
