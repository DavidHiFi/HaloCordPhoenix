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
      .filter(|p| mounted(p) || PROVIDERS.contains(&p.name.as_str()))
      .collect();
   items.sort_by_cached_key(|p| (!mounted(p), display_title(p).to_lowercase()));
   let mut details = Vec::new();
   let mut switches = Vec::new();
   for p in items {
      let label = display_title(p);
      let owner = p.name.clone();
      if !p.settings.is_empty() || p.state.error().is_some() {
         let name = owner.clone();
         details.push(page_button(&label, false, move || {
            open_sunbird_settings(Some(&name))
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
      switches.push(ModalSection::Switch {
         id: format!("halocord-panel-{owner}"),
         label,
         description: Some(description.into()),
         checked: p.state.is_on(),
         on_toggle: Arc::new(move |on| {
            change(id, owner.clone(), on, false);
         }),
      });
   }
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
