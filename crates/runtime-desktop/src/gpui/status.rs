//! Health is sampled on demand. No poller, file writes or network requests.
use phoenix_runtime::{PluginState, update};

use super::{Action, BtnSize, BtnVariant, Builder, RawDiv, Tab};
use crate::os::{DesktopOs, Os};

#[cfg(windows)]
mod process;

#[derive(Default)]
struct Counts {
   running: usize,
   off: usize,
   unavailable: usize,
   failed: Vec<String>,
}

impl Counts {
   fn add(&mut self, name: &str, state: &PluginState) {
      match state {
         PluginState::On => self.running += 1,
         PluginState::Off => self.off += 1,
         PluginState::Unsupported { .. } => self.unavailable += 1,
         PluginState::Failed(_) => self.failed.push(name.to_owned()),
      }
   }

   fn summary(&self) -> String {
      let mut line = format!(
         "{} running · {} off · {} unsupported · {} failed",
         self.running,
         self.off,
         self.unavailable,
         self.failed.len()
      );
      if !self.failed.is_empty() {
         line.push_str(&format!("\nCheck {} in Plugins.", short_list(&self.failed)));
      }
      line
   }
}

fn short_list(names: &[String]) -> String {
   let n = names.len().min(4);
   let mut list = names[..n].join(", ");
   if names.len() > n {
      list.push_str(&format!(" and {} more", names.len() - n));
   }
   list
}

fn patch_status(patches: &[crate::health::Patch]) -> String {
   if patches.is_empty() {
      return "No checks recorded yet. Refresh after startup.".to_owned();
   }
   let failed: Vec<_> = patches.iter().filter(|p| p.error.is_some()).collect();
   if failed.is_empty() {
      return format!("All {} recorded checks passed.", patches.len());
   }
   let critical = failed
      .iter()
      .any(|p| p.kind == crate::health::Kind::Critical);
   let names: Vec<_> = failed.iter().map(|p| p.name.to_owned()).collect();
   let help = if critical {
      "A required check failed. Use regular Discord and check for updates."
   } else {
      "Affected features may be unavailable. Check for updates."
   };
   format!(
      "{} of {} failed · {}\n{help}",
      failed.len(),
      patches.len(),
      short_list(&names)
   )
}

pub(super) struct Snapshot {
   rows: Vec<(&'static str, String)>,
}

impl Snapshot {
   pub(super) fn capture() -> Self {
      let installed = crate::discord_version::installed();
      let build = installed.as_deref().unwrap_or("unknown");
      let tested = match crate::discord_pins::last() {
         Some(pins) if installed.is_some() && !pins.tested().is_empty() => {
            if pins.is_tested(build) {
               "Tested build"
            } else {
               "Outside the tested builds"
            }
         },
         _ => "Compatibility unknown",
      };
      let mut counts = Counts::default();
      for plugin in phoenix_runtime::plugins() {
         counts.add(&plugin.name, &plugin.state);
      }
      let memory = Os::memory_in_use().map_or_else(
         |_| "Memory unavailable".to_owned(),
         |bytes| format!("{} MiB in use", bytes / 1_048_576),
      );
      #[cfg(windows)]
      let memory = format!("{memory}\n{}", process::summary());
      let mut warnings = 0;
      let mut errors = 0;
      let lines = phoenix_runtime::console::lines();
      for line in &lines {
         match line.level {
            log::Level::Warn => warnings += 1,
            log::Level::Error => errors += 1,
            _ => {},
         }
      }
      let mut rows = vec![
         ("Discord", format!("{build} · {tested}")),
         (
            "HaloCord",
            format!("{} · {}", update::channel().label(), update::VERSION),
         ),
         ("Discord process", memory),
         (
            "Patch checks",
            patch_status(&crate::health::snapshot().patches),
         ),
         ("Plugins", counts.summary()),
         (
            "Recent log",
            format!(
               "{warnings} warnings · {errors} errors in the last {} entries. Open DevTools to inspect them.",
               lines.len()
            ),
         ),
      ];
      if crate::safe_mode::reason().is_some() {
         rows.insert(
            0,
            (
               "Safe mode",
               "Plugins are paused for this session.".to_owned(),
            ),
         );
      }
      Self { rows }
   }

   pub(super) fn render(&self, b: &Builder, mut root: RawDiv) -> RawDiv {
      let header = b.action_row(
         "halocord-health-refresh",
         "Health & performance",
         "Local snapshot. Refresh to take a new reading.",
         "Refresh",
         BtnVariant::Primary,
         BtnSize::Medium,
         Action::Health,
      );
      root = b.push_div(root, header);
      for section in self.rows.chunks(3) {
         let mut card = b.card(12.0, 16.0, 8.0, 0.20);
         for (index, (label, detail)) in section.iter().enumerate() {
            if index != 0 {
               card = b.push_div(card, b.divider());
            }
            card = b.push_div(card, b.text_block(label, detail));
         }
         root = b.push_div(root, card);
      }
      let mut actions = b.h_row(8.0, false);
      for (id, label, tab) in [
         ("halocord-health-back", "Back", Tab::General),
         ("halocord-health-plugins", "Plugins", Tab::Plugins),
         ("halocord-health-updates", "Updater", Tab::Updater),
      ] {
         actions = b.push_button(
            actions,
            id,
            label,
            BtnVariant::Secondary,
            BtnSize::Small,
            Action::SetTab(tab),
         );
      }
      b.push_div(root, actions)
   }
}

#[cfg(test)]
mod tests {
   use super::*;
   use crate::health::{Kind, Patch};

   #[test]
   fn counts_only_running_plugins_and_keeps_errors_private() {
      let mut counts = Counts::default();
      counts.add("on", &PluginState::On);
      counts.add("off", &PluginState::Off);
      counts.add("other", &PluginState::Unsupported { requested: true });
      counts.add("broken", &PluginState::Failed("sensitive path".to_owned()));
      assert_eq!(
         counts.summary(),
         "1 running · 1 off · 1 unsupported · 1 failed\nCheck broken in Plugins."
      );
   }

   #[test]
   fn missing_checks_are_distinct_from_success() {
      assert!(patch_status(&[]).contains("No checks"));
      let mut patch = Patch {
         name: "window",
         kind: Kind::Critical,
         error: None,
      };
      assert!(patch_status(std::slice::from_ref(&patch)).contains("passed"));
      patch.error = Some("private".to_owned());
      let line = patch_status(&[patch]);
      assert!(line.contains("regular Discord"));
      assert!(!line.contains("private"));
   }
}
