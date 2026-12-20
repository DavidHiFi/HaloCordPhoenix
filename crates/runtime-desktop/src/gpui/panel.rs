//! Native entry point even when the layout plugin is off or its button is
//! hidden. Read the plugin registry on open or an explicit action, never on a
//! frame.
use std::{
   sync::{
      Arc,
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

use phoenix_runtime::{
   Control,
   PluginInfo,
};

use super::{
   Tab,
   display_title,
   open_sunbird_settings,
   plugin_page::page_button,
   select_tab,
};
use crate::{
   composer::buttons::account_owners,
   modal::{
      self,
      ModalSection,
      PageModalSpec,
   },
};

const EDITOR: &str = "hc-panel-layout";
const EDIT: &str = "editPanelLayout";
const CLOCK: &str = "hc-panel-clock";
const MUSIC: &str = "hc-halo-music-panel";

// Disabled plugins cannot register buttons. Discover all live providers as
// well, including user plugins, without guessing from titles or descriptions.
const PROVIDERS: &[&str] = &[
   "game-activity-toggle",
   "hc-anti-move",
   "hc-better-user-tools",
   "hc-bulk-friend-remove",
   "hc-custom-status-timeouts",
   "hc-direct-message-opener",
   "hc-fake-voice",
   "hc-follow-user",
   "hc-force-mono",
   "hc-halo-account-panel-server-profile",
   "hc-halo-clips",
   "hc-halo-stream",
   "hc-halo-stream-proof",
   "hc-lyrics-status",
   "hc-mic-spam-guard",
   "hc-modes",
   "hc-mute-alert",
   EDITOR,
   "hc-plugins-shortcut",
   "hc-profile-copy-button",
   "hc-random-voice",
   "hc-solo-audio",
   "hc-spotify-activity-toggle",
   "hc-stereo-guard",
   "hc-stereo-loader",
   "hc-user-notes",
   "hc-voice-vu-meters",
];

pub(super) fn show() {
   let id = modal::open_page(PageModalSpec {
      title:    "User panel".into(),
      sections: vec![],
   });
   refresh(id);
}

fn refresh(id: u64) {
   let providers = account_owners();
   let plugins = phoenix_runtime::plugins();
   modal::replace_page(id, build(id, &plugins, &providers));
}

fn catalog(id: u64) {
   modal::close_page(id);
   select_tab(Tab::Catalog);
   crate::settings::refresh();
}

fn has_editor(p: &PluginInfo) -> bool {
   p.name == EDITOR
      && p.state.is_on()
      && p.state.error().is_none()
      && p
         .settings
         .iter()
         .any(|s| s.key == EDIT && matches!(s.control, Control::Button))
}

fn open_editor(id: u64) {
   if !modal::page_visible(id) {
      return;
   }
   if phoenix_runtime::wasm::host().is_some_and(|h| h.initializing(EDITOR)) {
      change(id, EDITOR.to_owned(), true, true);
      return;
   }
   let plugins = phoenix_runtime::plugins();
   let Some(p) = plugins.iter().find(|p| p.name == EDITOR) else {
      refresh(id);
      return;
   };
   if has_editor(p) {
      phoenix_runtime::press(EDITOR, EDIT);
   } else {
      // Older builds have only the standard settings. Show load errors there
      // too.
      open_sunbird_settings(Some(EDITOR));
   }
   crate::settings::refresh();
}

// Compiling a plugin and waiting for its first mount must not hold the page
// event queue. Serialise activations, including a repeated click on an old row.
static STARTING: AtomicBool = AtomicBool::new(false);
struct Startup;
impl Drop for Startup {
   fn drop(&mut self) {
      STARTING.store(false, Ordering::Release);
   }
}

fn change(id: u64, owner: String, on: bool, edit: bool) {
   if !modal::page_visible(id)
      || STARTING
         .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
         .is_err()
   {
      return;
   }
   let guard = Startup;
   let message = if edit {
      "Opening Panel Layout…"
   } else if on {
      "Starting plugin…"
   } else {
      "Turning off plugin…"
   };
   if !modal::replace_page(id, PageModalSpec {
      title:    "User panel".into(),
      sections: vec![ModalSection::Text {
         title: None,
         text:  message.into(),
      }],
   }) {
      return;
   }
   if std::thread::Builder::new()
      .name("halocord-panel".into())
      .spawn(move || {
         let _guard = guard;
         phoenix_runtime::set_enabled(&owner, on);
         let started = Instant::now();
         while on && phoenix_runtime::wasm::host().is_some_and(|h| h.initializing(&owner)) {
            if !modal::page_visible(id) {
               return;
            }
            if started.elapsed() >= Duration::from_secs(5) {
               let mut panel = build(id, &phoenix_runtime::plugins(), &account_owners());
               panel.sections.insert(0, ModalSection::Text {
                  title: None,
                  text:  "Still starting. Choose Refresh to check again.".into(),
               });
               modal::replace_page(id, panel);
               return;
            }
            std::thread::sleep(Duration::from_millis(25));
         }
         if modal::page_visible(id) {
            // Restore a working page before dispatching an asynchronous editor
            // action.
            refresh(id);
            if edit {
               open_editor(id);
            } else {
               crate::settings::refresh();
            }
         }
      })
      .is_err()
   {
      refresh(id);
   }
}

fn can_stop_solo(p: &PluginInfo) -> bool {
   p.name == "hc-solo-audio"
      && p.state.is_on()
      && p.state.error().is_none()
      && p
         .settings
         .iter()
         .any(|s| s.key == "stopSoloAudio" && matches!(s.control, Control::Button))
}

fn audio_guidance(p: &PluginInfo) -> Option<&'static str> {
   if !p.state.is_on() || p.state.error().is_some() {
      return None;
   }
   match p.name.as_str() {
      "hc-solo-audio" if can_stop_solo(p) => {
         Some("Restore everyone’s volume before switching Solo Audio off.")
      },
      "hc-solo-audio" => {
         Some("Stop solo listening from the panel before switching this plugin off.")
      },
      "hc-stereo-loader"
         if p
            .settings
            .iter()
            .any(|s| s.key == "enabled" && matches!(s.control, Control::Switch(true))) =>
      {
         Some("Switch off Stereo Loader in its settings before turning off the plugin.")
      },
      _ => None,
   }
}

fn build(id: u64, plugins: &[PluginInfo], owners: &[String]) -> PageModalSpec {
   let layout = plugins.iter().find(|p| p.name == EDITOR);
   let primary = match layout {
      Some(p) if p.state.supported() && !p.state.is_on() => {
         page_button("Turn on and edit layout", true, move || {
            change(id, EDITOR.into(), true, true)
         })
      },
      Some(p) if has_editor(p) => page_button("Edit layout", true, move || open_editor(id)),
      Some(_) => {
         page_button("Panel Layout settings", true, || {
            open_sunbird_settings(Some(EDITOR))
         })
      },
      None => page_button("Find Panel Layout", true, move || catalog(id)),
   };
   let count = match owners.len() {
      0 => "No plugin buttons loaded".to_owned(),
      1 => "1 plugin button loaded".to_owned(),
      n => format!("{n} plugin buttons loaded"),
   };
   let mut sections = vec![ModalSection::Buttons {
      title:   Some(count),
      buttons: vec![primary, page_button("Refresh", false, move || refresh(id))],
   }];
   if layout.is_none() {
      sections.push(ModalSection::Text {
         title: None,
         text:  "Install Panel Layout from the Plugin Catalog to arrange your buttons.".into(),
      });
   }
   let providers: std::collections::HashSet<&str> = owners.iter().map(String::as_str).collect();
   let mounted = |p: &PluginInfo| providers.contains(p.name.as_str());
   let mut items: Vec<_> = plugins
      .iter()
      .filter(|p| {
         !matches!(p.name.as_str(), CLOCK | MUSIC)
            && (mounted(p) || PROVIDERS.contains(&p.name.as_str()))
      })
      .collect();
   items.sort_by_cached_key(|p| (!mounted(p), display_title(p).to_lowercase()));
   let mut details = Vec::new();
   let mut switches = Vec::new();
   for p in items {
      let label = display_title(p);
      if !p.settings.is_empty() || p.state.error().is_some() {
         let name = p.name.clone();
         details.push(page_button(&label, false, move || {
            if modal::page_visible(id) {
               open_sunbird_settings(Some(&name))
            }
         }));
      }
      if !p.state.supported() {
         switches.push(ModalSection::Text {
            title: Some(label),
            text:  "Unavailable on this platform.".into(),
         });
         continue;
      }
      if let Some(guide) = audio_guidance(p) {
         switches.push(ModalSection::Text {
            title: Some(label),
            text:  guide.into(),
         });
         if can_stop_solo(p) {
            switches.push(ModalSection::Buttons {
               title:   None,
               buttons: vec![page_button("Stop Solo Audio", false, move || {
                  if modal::page_visible(id) && phoenix_runtime::plugins().iter().any(can_stop_solo)
                  {
                     phoenix_runtime::press("hc-solo-audio", "stopSoloAudio");
                  }
               })],
            });
         }
         continue;
      }
      let description = if p.state.error().is_some() {
         "Couldn’t load. Check plugin settings."
      } else if mounted(p) {
         "Button registered. Layout controls its position and visibility."
      } else if p.state.is_on() {
         "No button registered. Check the plugin’s settings."
      } else {
         "Plugin off"
      };
      switches.push(plugin_switch(id, p, label, description));
   }
   append_modules(&mut sections, id, plugins);
   sections.push(ModalSection::Text {
      title: Some("Panel plugins".into()),
      text:  "These switches turn whole plugins on or off. To hide just a button, use the layout \
              editor."
         .into(),
   });
   if !details.is_empty() {
      sections.push(ModalSection::Buttons {
         title:   Some("Plugin settings".into()),
         buttons: details,
      });
   }
   sections.extend(switches);
   PageModalSpec {
      title: "User panel".into(),
      sections,
   }
}

fn plugin_switch(id: u64, plugin: &PluginInfo, label: String, description: &str) -> ModalSection {
   let owner = plugin.name.clone();
   ModalSection::Switch {
      id: format!("halocord-panel-{owner}"),
      label,
      description: Some(description.into()),
      checked: plugin.state.is_on(),
      on_toggle: Arc::new(move |on| change(id, owner.clone(), on, false)),
   }
}

fn append_modules(sections: &mut Vec<ModalSection>, id: u64, plugins: &[PluginInfo]) {
   sections.push(ModalSection::Text {
      title: Some("Modules".into()),
      text:  "These modules appear above your account.".into(),
   });
   let mut settings = Vec::new();
   for (owner, label, settings_label) in [
      (CLOCK, "Panel Clock", "Clock settings"),
      (
         MUSIC,
         "Music and monitor plugin",
         "Music and monitor settings",
      ),
   ] {
      let Some(plugin) = plugins.iter().find(|p| p.name == owner) else {
         sections.push(ModalSection::Text {
            title: Some(label.into()),
            text:  "Install from the Plugin Catalog.".into(),
         });
         continue;
      };
      if !plugin.state.supported() {
         sections.push(ModalSection::Text {
            title: Some(label.into()),
            text:  "Unavailable on this platform.".into(),
         });
         continue;
      }
      let description = if plugin.state.error().is_some() {
         "Couldn’t load. Check plugin settings."
      } else if !plugin.state.is_on() {
         "Plugin off"
      } else if owner == MUSIC {
         "Runs Music Controls and System Monitor."
      } else {
         "Shows the clock above your account."
      };
      sections.push(plugin_switch(id, plugin, label.into(), description));
      settings.push(page_button(settings_label, false, move || {
         if modal::page_visible(id) {
            open_sunbird_settings(Some(owner));
         }
      }));

      if owner == MUSIC {
         for (key, label) in [
            ("showMusic", "Music Controls"),
            ("showMonitor", "System Monitor"),
         ] {
            let Some(checked) = module_preference(plugin, key) else {
               sections.push(ModalSection::Text {
                  title: Some(label.into()),
                  text:  "This plugin version has no switch for this module.".into(),
               });
               continue;
            };
            sections.push(ModalSection::Switch {
               id: format!("halocord-panel-{MUSIC}-{key}"),
               label: label.into(),
               description: (!plugin.state.is_on() || plugin.state.error().is_some())
                  .then(|| "Saved choice for when the plugin is running.".into()),
               checked,
               on_toggle: Arc::new(move |on| set_module_preference(id, key, on)),
            });
         }
      }
   }
   if !settings.is_empty() {
      sections.push(ModalSection::Buttons {
         title:   None,
         buttons: settings,
      });
   }
}

fn module_preference(plugin: &PluginInfo, key: &str) -> Option<bool> {
   if !plugin.state.supported() {
      return None;
   }
   let setting = plugin.settings.iter().find(|setting| setting.key == key)?;
   match &setting.control {
      Control::Switch(on) => Some(*on),
      _ => None,
   }
}

fn set_module_preference(id: u64, key: &str, on: bool) {
   if !modal::page_visible(id) {
      return;
   }
   let plugins = phoenix_runtime::plugins();
   if plugins
      .iter()
      .find(|p| p.name == MUSIC)
      .and_then(|p| module_preference(p, key))
      .is_some_and(|current| current != on)
   {
      phoenix_runtime::set_setting(MUSIC, key, phoenix_runtime::Chosen::Switch(on));
   }
   refresh(id);
}

#[cfg(test)]
mod tests {
   use phoenix_runtime::{
      Header,
      PluginState,
      Setting,
   };

   use super::*;
   fn plugin(name: &str) -> PluginInfo {
      PluginInfo {
         name:        name.into(),
         state:       PluginState::Off,
         installed:   true,
         header:      Header::default(),
         settings:    vec![],
         permissions: vec![],
      }
   }

   fn primary(plugins: &[PluginInfo]) -> String {
      let page = build(1, plugins, &[]);
      let ModalSection::Buttons { buttons, .. } = &page.sections[0] else {
         panic!("no editor")
      };
      buttons[0].label.clone()
   }

   #[test]
   fn editor_is_reachable_with_no_button_and_old_builds_fall_back() {
      assert_eq!(primary(&[]), "Find Panel Layout");
      let mut p = plugin(EDITOR);
      assert_eq!(primary(std::slice::from_ref(&p)), "Turn on and edit layout");
      p.state = PluginState::On;
      assert_eq!(primary(std::slice::from_ref(&p)), "Panel Layout settings");
      p.settings.push(Setting {
         key:         EDIT.into(),
         title:       "Open".into(),
         description: None,
         control:     Control::Button,
         multiline:   false,
      });
      assert_eq!(primary(std::slice::from_ref(&p)), "Edit layout");
      p.state = PluginState::Failed("load failed".into());
      assert!(!has_editor(&p));
   }

   #[test]
   fn do_not_remove_an_active_audio_controller_from_the_panel() {
      let mut solo = plugin("hc-solo-audio");
      assert_eq!(audio_guidance(&solo), None);
      solo.state = PluginState::On;
      assert!(audio_guidance(&solo).is_some());
      assert!(!can_stop_solo(&solo));
      solo.settings.push(Setting {
         key:         "stopSoloAudio".into(),
         title:       "Stop Solo Audio".into(),
         description: None,
         control:     Control::Button,
         multiline:   false,
      });
      assert!(can_stop_solo(&solo));
      let page = build(1, std::slice::from_ref(&solo), &[]);
      assert!(page.sections.iter().any(|s| {
         matches!(s,ModalSection::Buttons{buttons,..}
           if buttons.iter().any(|button|button.label=="Stop Solo Audio"))
      }));
      solo.state = PluginState::Off;
      assert!(!can_stop_solo(&solo));
      let mut stereo = plugin("hc-stereo-loader");
      stereo.state = PluginState::On;
      assert_eq!(audio_guidance(&stereo), None);
      stereo.settings.push(Setting {
         key:         "enabled".into(),
         title:       "Stereo Loader".into(),
         description: None,
         control:     Control::Switch(true),
         multiline:   false,
      });
      assert!(audio_guidance(&stereo).is_some());
      stereo.state = PluginState::Failed("missing".into());
      assert_eq!(audio_guidance(&stereo), None);
   }

   fn visibility_setting(key: &str, checked: bool) -> Setting {
      Setting {
         key:         key.into(),
         title:       key.into(),
         description: None,
         control:     Control::Switch(checked),
         multiline:   false,
      }
   }

   #[test]
   fn modules_use_local_choices_and_appear_once_even_with_registered_buttons() {
      let mut clock = plugin(CLOCK);
      clock.settings.push(visibility_setting("showDate", true));
      let mut music = plugin(MUSIC);
      music.state = PluginState::On;
      music.settings = vec![
         visibility_setting("showMusic", false),
         visibility_setting("showMonitor", true),
      ];
      let page = build(1, &[clock, music, plugin("custom")], &[
         CLOCK.into(),
         MUSIC.into(),
         MUSIC.into(),
         "custom".into(),
      ]);
      let switches: Vec<_> = page
         .sections
         .iter()
         .filter_map(|section| {
            match section {
               ModalSection::Switch {
                  id, label, checked, ..
               } => Some((id.as_str(), label.as_str(), *checked)),
               _ => None,
            }
         })
         .collect();
      assert_eq!(switches, [
         ("halocord-panel-hc-panel-clock", "Panel Clock", false),
         (
            "halocord-panel-hc-halo-music-panel",
            "Music and monitor plugin",
            true
         ),
         (
            "halocord-panel-hc-halo-music-panel-showMusic",
            "Music Controls",
            false
         ),
         (
            "halocord-panel-hc-halo-music-panel-showMonitor",
            "System Monitor",
            true
         ),
         ("halocord-panel-custom", "Custom", false),
      ]);

      let modules = page
         .sections
         .iter()
         .position(|s| matches!(s, ModalSection::Text { title: Some(t), .. } if t == "Modules"))
         .unwrap();
      let panel_plugins = page
         .sections
         .iter()
         .position(
            |s| matches!(s, ModalSection::Text { title: Some(t), .. } if t == "Panel plugins"),
         )
         .unwrap();
      let settings: Vec<_> = page.sections[modules + 1..panel_plugins]
         .iter()
         .filter_map(|section| {
            match section {
               ModalSection::Buttons { buttons, .. } => Some(buttons),
               _ => None,
            }
         })
         .flatten()
         .map(|button| button.label.as_str())
         .collect();
      assert_eq!(settings, ["Clock settings", "Music and monitor settings"]);
      assert!(
         !page.sections[panel_plugins..]
            .iter()
            .any(|s| { matches!(s, ModalSection::Buttons { buttons, .. } if !buttons.is_empty()) })
      );
   }

   #[test]
   fn off_plugin_keeps_its_saved_choice_and_missing_switches_stay_unavailable() {
      let mut music = plugin(MUSIC);
      let mut legacy = visibility_setting("showMonitor", true);
      legacy.control = Control::Button;
      music.settings = vec![visibility_setting("showMusic", true), legacy];
      let page = build(1, &[music], &[]);
      assert!(page.sections.iter().any(|s| matches!(s,
         ModalSection::Switch { label, checked: false, .. } if label == "Music and monitor plugin"
      )));
      assert!(page.sections.iter().any(|s| {
         matches!(s,
            ModalSection::Switch { label, checked: true, description: Some(text), .. }
               if label == "Music Controls" && text.starts_with("Saved choice")
         )
      }));
      assert!(page.sections.iter().any(|s| {
         matches!(s,
            ModalSection::Text { title: Some(label), text }
               if label == "System Monitor" && text.contains("no switch")
         )
      }));
      assert!(!page.sections.iter().any(|s| {
         matches!(s,
            ModalSection::Switch { label, .. } if label == "System Monitor"
         )
      }));
   }

   #[test]
   fn absent_and_unsupported_modules_have_no_controls() {
      let mut clock = plugin(CLOCK);
      clock.state = PluginState::Unsupported { requested: true };
      let page = build(1, &[clock], &[CLOCK.into(), MUSIC.into()]);
      assert!(page.sections.iter().any(|s| {
         matches!(s,
            ModalSection::Text { title: Some(label), text }
               if label == "Panel Clock" && text == "Unavailable on this platform."
         )
      }));
      assert!(page.sections.iter().any(|s| {
         matches!(s,
            ModalSection::Text { title: Some(label), text }
               if label == "Music and monitor plugin" && text == "Install from the Plugin Catalog."
         )
      }));
      assert!(
         !page
            .sections
            .iter()
            .any(|s| matches!(s, ModalSection::Switch { .. }))
      );
      assert!(!page.sections.iter().any(|s| {
         matches!(s,
            ModalSection::Buttons { buttons, .. }
               if buttons.iter().any(|button| button.label.ends_with("settings"))
         )
      }));
   }

   #[test]
   fn registry_discovers_user_buttons_once_and_keeps_off_plugins_reachable() {
      let page = build(
         1,
         &[
            plugin("custom"),
            plugin("hc-fake-voice"),
            plugin("hc-unrelated"),
         ],
         &["custom".into(), "custom".into()],
      );
      assert!(
         matches!(&page.sections[0], ModalSection::Buttons { title: Some(title), .. }
         if title == "2 plugin buttons loaded")
      );
      let ids: Vec<_> = page
         .sections
         .iter()
         .filter_map(|s| {
            match s {
               ModalSection::Switch { id, .. } => Some(id.as_str()),
               _ => None,
            }
         })
         .collect();
      assert_eq!(ids, [
         "halocord-panel-custom",
         "halocord-panel-hc-fake-voice"
      ]);
   }
}
