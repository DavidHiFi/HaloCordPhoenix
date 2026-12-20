//! Appearance choices that may be seeded into another `HaloCord` profile.
use std::{
   collections::HashSet,
   path::Path,
};

use phoenix_themes::{
   ParamKind,
   ThemeSpec,
   params::parse_hex,
   read_contained_theme,
   valid_theme_file,
};
use serde_json::{
   Map,
   Value,
};

use super::{
   Result,
   plain,
};
use crate::panel::{
   MAX_BUTTON_ID_LEN,
   MAX_BUTTON_IDS,
   button_colours,
   valid_plugin_id,
};

#[derive(Clone, Copy)]
enum Rule {
   Boolean,
   Number(f64, f64),
   Choice(&'static [&'static str]),
   ShortcutLabel,
   Rgb,
   PanelBackground,
   PaletteColour,
   PluginIds,
   ButtonColours,
   Shortcuts,
   FrameRate,
}

fn rule(plugin: &str, key: &str) -> Option<Rule> {
   use Rule::{
      Boolean,
      Choice,
      Number,
      PaletteColour,
      PanelBackground,
      PluginIds,
      Rgb,
   };
   if plugin == "hc-voice-vu-meters" {
      return meter_rule(key);
   }
   Some(match (plugin, key) {
      ("hc-panel-layout", "userPanelLayout") => {
         Choice(&[
            "default",
            "all_top",
            "split_row",
            "split_grid2",
            "split_grid3",
            "split_grid4",
            "grid2",
            "grid3",
            "vertical",
            "hidden",
         ])
      },
      ("hc-panel-layout", "buttonStyle") => {
         Choice(&[
            "default",
            "filled",
            "pill",
            "square",
            "outlined",
            "outlineold",
         ])
      },
      ("hc-panel-layout", "hoverEffect") => Choice(&["default", "glow", "none", "scale", "bright"]),
      ("hc-panel-layout", "iconSize") => Number(12.0, 28.0),
      ("hc-panel-layout", "buttonContainerSize") => Number(24.0, 48.0),
      ("hc-panel-layout", "buttonGap") => Number(0.0, 12.0),
      ("hc-panel-layout", "buttonRadius") => Number(0.0, 24.0),
      ("hc-panel-layout", "panelBackgroundOpacity") => Number(0.0, 100.0),
      ("hc-panel-layout", "buttonColor" | "glowColor" | "activeColor")
      | ("hc-spotify-activity-toggle", "onColor" | "offColor") => Rgb,
      ("hc-panel-layout", "panelBackgroundColor") => PanelBackground,
      ("hc-panel-layout", "buttonOrder" | "hiddenButtons" | "colorfulButtons" | "inlineButtons" | "aboveButtons") => PluginIds,
      ("hc-panel-layout", "buttonActiveColors" | "buttonInactiveColors") => Rule::ButtonColours,
      ("hc-panel-layout", "buttonShortcuts") => Rule::Shortcuts,

      ("hc-mocha-look", "radius") => Number(0.0, 3.0),
      ("hc-mocha-look", "menuGlassOpacity") => Number(80.0, 100.0),
      (
         "hc-mocha-look",
         "bgTertiary" | "bgSecondary" | "bgPrimary" | "bgElevated" | "popout" | "accent" | "text"
         | "textMuted" | "border" | "control" | "controlEdge" | "hoverEdge" | "pressedEdge"
         | "selected" | "rowHover" | "rowSelected" | "danger" | "success" | "warning",
      ) => PaletteColour,

      ("hc-voice-buttons", "whichNameToShow") => Choice(&["both", "global", "username"]),
      ("hc-voice-buttons", "showButtonsSelf") => Choice(&["display", "hide", "disable"]),
      ("hc-voice-buttons", "buttonPosition") => Choice(&["left", "right"]),
      ("hc-direct-message-opener", "button") => Choice(&["header", "account", "none"]),
      ("hc-bulk-friend-remove", "spot") => Choice(&["header", "account", "both"]),
      ("hc-halo-clips", "showWhen") => Choice(&["call", "always"]),
      ("hc-plugins-shortcut", "buttonLabel") => Rule::ShortcutLabel,

      (
         "hc-fake-voice",
         "muteButton" | "deafenButton" | "cameraButton" | "fakesButton" | "streamButton"
         | "gameButton",
      )
      | ("hc-halo-clips", "showClip" | "showRecord")
      | ("hc-better-user-tools", "micLoopbackButton" | "offTheRadarButton")
      | ("hc-stereo-loader", "showStereoModeButton")
      | ("hc-plugins-shortcut" | "hc-halo-stream-proof", "showAccountShortcut")
      | ("hc-halo-stream-proof", "headerShield")
      | ("hc-halo-music-panel", "showMusic" | "showMonitor")
      | ("hc-user-notes", "showAccountButton" | "addNotesDataToolBar")
      | ("hc-halo-stream", "showPreviewButton")
      | ("hc-halo-stream" | "hc-follow-user" | "hc-lyrics-status", "showPanelButton")
      | ("hc-force-mono", "showButton")
      | ("hc-panel-layout", "hideChevrons" | "pluginsCollapsed")
      | (
         "hc-mocha-look",
         "stateColours" | "stayDark" | "menuGlass" | "solidButtons" | "useDefaults",
      )
      | ("hc-voice-buttons", "showChatButton" | "showMuteButton" | "showDeafenButton")
      | ("hc-solo-audio", "showAccountButton")
      | ("hc-random-voice" | "hc-stereo-mode", "button")
      | ("hc-modes", "accountButton")
      | ("hc-mute-alert", "pauseButton")
      | ("hc-voice-quality-readout", "level")
      | (
         "hc-halo-account-panel-server-profile",
         "prioritizeServerProfile" | "showPicture" | "serverProfileFirst",
      ) => Boolean,
      ("hc-spotify-activity-toggle", "location") => Choice(&["PANEL", "header"]),
      _ => return None,
   })
}

pub(super) fn panel_key(plugin: &str, key: &str) -> bool {
   match plugin {
      "hc-mocha-look" | "hc-voice-buttons" | "hc-voice-quality-readout" => false,
      "hc-voice-vu-meters" => matches!(key, "selfPanel" | "showUserAreaButton"),
      _ => rule(plugin, key).is_some(),
   }
}

fn meter_rule(key: &str) -> Option<Rule> {
   use Rule::{
      Boolean,
      Choice,
      FrameRate,
      Number,
   };
   Some(match key {
      "floorDb" => Number(-80.0, -20.0),
      "frameRate" => FrameRate,
      "tileMeterHeight" => Number(25.0, 100.0),
      "peakNumberUsers" => Choice(&["all", "self", "others"]),
      "peakNumberSurfaces" | "tileSurfaces" => Choice(&["voice", "streams", "both"]),
      "tilePlacement" => Choice(&["background", "avatar"]),
      "tileMeterPosition" => {
         Choice(&[
            "top-left",
            "top",
            "top-right",
            "left",
            "center",
            "right",
            "bottom-left",
            "bottom",
            "bottom-right",
         ])
      },
      "peakHoldEnabled" | "selfPanel" | "showMeters" | "showPeak" | "showPeakNumbers"
      | "showSelf" | "showUserAreaButton" | "showWhileDeafened" => Boolean,
      _ => return None,
   })
}

// The native panel expects comma-separated text. Legacy lists can also be
// arrays or newline-separated. An explicitly empty list resets the choice.
fn button_ids(value: &Value) -> Option<Value> {
   let (ids, empty): (Vec<_>, _) = match value {
      Value::String(text) if text.len() <= MAX_BUTTON_IDS * (MAX_BUTTON_ID_LEN + 2) => {
         let ids: Vec<_> = text
            .split([',', '\n'])
            .map(str::trim)
            .filter(|id| !id.is_empty())
            .collect();
         let empty = ids.is_empty();
         (ids, empty)
      },
      Value::Array(items) if items.len() <= MAX_BUTTON_IDS => {
         (
            items
               .iter()
               .filter_map(Value::as_str)
               .map(str::trim)
               .collect(),
            items.is_empty(),
         )
      },
      _ => return None,
   };
   let mut seen = HashSet::new();
   let safe: Vec<_> = ids
      .into_iter()
      .filter(|id| valid_plugin_id(id) && seen.insert(*id))
      .take(MAX_BUTTON_IDS)
      .collect();
   (empty || !safe.is_empty()).then(|| Value::from(safe.join(", ")))
}

impl Rule {
   fn accept(self, value: &Value) -> Option<Value> {
      match self {
         Self::Boolean => value.as_bool().map(Value::Bool),
         Self::ShortcutLabel => {
            let label = value.as_str()?;
            // Only a short single-line button name belongs on another
            // profile. Exclude IDs, paths, links and formatting controls.
            (label.chars().count() <= 32
               && !label
                  .split(|ch: char| !ch.is_ascii_digit())
                  .any(|n| n.len() >= 15)
               && label
                  .chars()
                  .all(|ch| ch.is_alphanumeric() || " -_&'’()".contains(ch)))
            .then(|| Value::from(label))
         },
         Self::Number(min, max) => {
            value
               .as_f64()
               .filter(|number| (min..=max).contains(number))
               .map(|_| value.clone())
         },
         Self::Choice(options) => {
            value
               .as_str()
               .filter(|name| options.contains(name))
               .map(Value::from)
         },
         Self::Rgb | Self::PanelBackground => {
            let text = value.as_str()?.trim();
            if text.is_empty()
               || matches!(self, Self::PanelBackground) && text == "var(--background-base-lower)"
            {
               return Some(Value::from(""));
            }
            parse_hex(text).map(|_| Value::from(text))
         },
         Self::PaletteColour => {
            let text = value.as_str()?.trim();
            if text.is_empty() {
               return Some(Value::from(""));
            }
            let digits = text.strip_prefix('#')?;
            (matches!(digits.len(), 3 | 6 | 8)
               && digits.bytes().all(|digit| digit.is_ascii_hexdigit()))
            .then(|| Value::from(text))
         },
         Self::PluginIds => button_ids(value),
         Self::Shortcuts => {
            let keys = crate::panel_chord::bindings(value.as_str()?)?;
            Some(Value::from(crate::panel_chord::encode(&keys)))
         },
         Self::ButtonColours => {
            let entries = button_colours(value.as_str()?)?;
            Some(Value::from(
               entries
                  .into_iter()
                  .map(|(id, hex, _)| format!("{id}={hex}"))
                  .collect::<Vec<_>>()
                  .join(", "),
            ))
         },
         Self::FrameRate => {
            match (value.as_str(), value.as_f64()) {
               (Some("15"), _) | (_, Some(15.0)) => Some(Value::from("15")),
               (Some("24"), _) | (_, Some(24.0)) => Some(Value::from("24")),
               (Some("30"), _) | (_, Some(30.0)) => Some(Value::from("30")),
               _ => None,
            }
         },
      }
   }
}

/// Takes the whole plugins.json and returns only its filtered settings object.
pub(super) fn plugin_settings(source: &Value) -> Value {
   let mut settings = Map::new();
   for (plugin, values) in source["settings"].as_object().into_iter().flatten() {
      let appearance: Map<_, _> = values
         .as_object()
         .into_iter()
         .flatten()
         .filter_map(|(key, value)| Some((key.clone(), rule(plugin, key)?.accept(value)?)))
         .collect();
      if !appearance.is_empty() {
         settings.insert(plugin.clone(), Value::Object(appearance));
      }
   }
   // Older profiles used a separate Stereo Mode plugin. Honour a newer
   // preference, including an explicit false, when both controls exist.
   if let Some(visible) = settings
      .get("hc-stereo-mode")
      .and_then(|v| v["button"].as_bool())
   {
      let loader = settings
         .entry("hc-stereo-loader")
         .or_insert_with(|| Value::Object(Map::new()));
      if loader.get("showStereoModeButton").is_none() {
         loader["showStereoModeButton"] = Value::Bool(visible);
      }
   }
   Value::Object(settings)
}

/// Keeps the selected installed theme and its typed overrides in themes.json.
pub(super) fn theme_settings(source: &Value, dest: &Path) -> Result<Value> {
   let mut output = Map::new();
   let Some(active) = source["active"].as_str().filter(|file| {
      valid_theme_file(file)
         && file.encode_utf16().count() <= 255
         && !file.contains(['<', '>', '"', '|', '?', '*'])
         && !file.contains(char::is_control)
   }) else {
      return Ok(Value::Object(output));
   };
   let themes = dest.join("themes");
   if !plain(&themes, true)? || !plain(&themes.join(active), false)? {
      return Ok(Value::Object(output));
   }
   let Ok(content) = read_contained_theme(&themes, active) else {
      return Ok(Value::Object(output));
   };
   let Ok(spec) = ThemeSpec::parse_file(active, &content) else {
      return Ok(Value::Object(output));
   };

   output.insert("active".into(), Value::from(active));
   if let Some(saved) = source["settings"].get(active).and_then(Value::as_object) {
      let picked: Map<_, _> = spec
         .meta
         .params
         .iter()
         .filter_map(|param| {
            let accepted = param.accept(saved.get(&param.name)?)?;
            match &param.kind {
               // Some themes omit one or both range ends. Still cap the size
               // of a number we carry into the new profile.
               ParamKind::Number { .. } if accepted.as_f64()?.abs() > 1_000_000.0 => return None,
               ParamKind::Select { .. } => {
                  let option = accepted.as_str()?;
                  // Selections can be expanded into CSS custom properties.
                  if option.len() > 32
                     || !option
                        .bytes()
                        .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
                     || !(option.bytes().any(|byte| byte.is_ascii_alphabetic())
                        || option.len() <= 6 && option.bytes().all(|byte| byte.is_ascii_digit()))
                  {
                     return None;
                  }
               },
               _ => {},
            }
            Some((param.name.clone(), accepted))
         })
         .collect();
      if !picked.is_empty() {
         let mut themes = Map::new();
         themes.insert(active.to_owned(), Value::Object(picked));
         output.insert("settings".into(), Value::Object(themes));
      }
   }
   Ok(Value::Object(output))
}

#[cfg(test)]
mod tests {
   use std::fs;

   use serde_json::json;

   use super::*;
   use crate::second_client::tests::Fixture;

   #[test]
   fn copies_positions_and_module_visibility_without_notes_or_media() {
      let source = json!({"settings":{
         "hc-panel-layout":{"inlineButtons":["hc-better-user-tools.mic","bad name"],"aboveButtons":"hc-halo-stream.preview"},
         "hc-user-notes":{"showAccountButton":true,"addNotesDataToolBar":false,"notes":"private","importOverwrite":true},
         "hc-halo-music-panel":{"showMusic":false,"showMonitor":true,"artist":"private"},
         "hc-halo-stream":{"showPreviewButton":false,"previewPath":"private","customPreview":true}
      }});
      assert_eq!(
         plugin_settings(&source),
         json!({
            "hc-panel-layout":{"inlineButtons":"hc-better-user-tools.mic","aboveButtons":"hc-halo-stream.preview"},
            "hc-user-notes":{"showAccountButton":true,"addNotesDataToolBar":false},
            "hc-halo-music-panel":{"showMusic":false,"showMonitor":true},
            "hc-halo-stream":{"showPreviewButton":false}
         })
      );
   }

   #[test]
   fn copies_button_placement_without_clip_data_or_contact_lists() {
      let source = json!({"settings":{
         "hc-direct-message-opener":{"button":"account","recipient":"private"},
         "hc-bulk-friend-remove":{"spot":"both","accounts":["private"]},
         "hc-halo-clips":{"showWhen":"call","showClip":true,"showRecord":false,"directory":"private"},
         "hc-plugins-shortcut":{"buttonLabel":"My plug-ins","title":"private"}
      }});
      assert_eq!(
         plugin_settings(&source),
         json!({
            "hc-direct-message-opener":{"button":"account"},
            "hc-bulk-friend-remove":{"spot":"both"},
            "hc-halo-clips":{"showWhen":"call","showClip":true,"showRecord":false},
            "hc-plugins-shortcut":{"buttonLabel":"My plug-ins"}
         })
      );
      for bad in [
         "https://example.org",
         "123456789012345678",
         "a\nb",
         "x\u{202e}bad",
         "a@b.example",
         "abcdefghijklmnopqrstuvwxyz1234567",
      ] {
         assert_eq!(Rule::ShortcutLabel.accept(&json!(bad)), None);
      }
   }

   #[test]
   fn individual_colours_import_without_copying_arbitrary_text() {
      let panel = json!({
        "buttonActiveColors":"hc-fake-voice.mute= #fa8, hc-fake-voice.mute=#000, other=#abcf,\nhc-better-user-tools.mic=#00FF11",
        "buttonInactiveColors":" ", "buttonColor":"", "activeColor":"#1BB", "glowColor":"red"
      });
      let filtered = plugin_settings(&json!({"settings":{"hc-panel-layout":panel}}));
      assert_eq!(
         filtered["hc-panel-layout"],
         json!({
           "buttonActiveColors":"hc-fake-voice.mute=#fa8, hc-better-user-tools.mic=#00FF11",
           "buttonInactiveColors":"", "buttonColor":"", "activeColor":"#1BB"
         })
      );
   }

   #[test]
   fn keeps_testcord_layout_appearance_and_rejects_malformed_values() {
      let source = json!({
         "enabled": ["hc-panel-layout"],
         "disabled": ["hc-mocha-look"],
         "native": ["any"],
         "settings": {
            "hc-panel-layout": {
               "userPanelLayout": "split_grid3",
               "iconSize": 22,
               "buttonContainerSize": 36.5,
               "buttonGap": 12.01,
               "buttonRadius": "8",
               "buttonStyle": "outlineold",
               "hoverEffect": "scale",
               "glowColor": "#AbC",
               "buttonColor": "url(https://example.invalid)",
               "panelBackgroundColor": "var(--background-base-lower)",
               "panelBackgroundOpacity": 0,
               "hideChevrons": false,
               "buttonOrder": "hc-fake-voice,\nshortcut.example, hc-fake-voice, 12345678901234567",
               "hiddenButtons": [],
               "colorfulButtons": ["hc-stereo-mode", 42, "words with spaces", "7tv"],
               "unknown": true
            },
            "hc-mocha-look": {
               "stayDark": true,
               "radius": 1.5,
               "rowHover": "#3132448c",
               "textMuted": "",
               "extraColours": "--text-link: #f5c2e7;",
               "control": "#123xyz"
            }
         }
      });
      assert_eq!(
         plugin_settings(&source),
         json!({
            "hc-panel-layout": {
               "userPanelLayout": "split_grid3",
               "iconSize": 22,
               "buttonContainerSize": 36.5,
               "buttonStyle": "outlineold",
               "hoverEffect": "scale",
               "glowColor": "#AbC",
               "panelBackgroundColor": "",
               "panelBackgroundOpacity": 0,
               "hideChevrons": false,
               "buttonOrder": "hc-fake-voice, shortcut.example",
               "hiddenButtons": "",
               "colorfulButtons": "hc-stereo-mode, 7tv"
            },
            "hc-mocha-look": {
               "stayDark": true,
               "radius": 1.5,
               "rowHover": "#3132448c",
               "textMuted": ""
            }
         })
      );
   }

   #[test]
   fn keeps_button_visibility_without_copying_voice_activity() {
      let source = json!({
         "settings": {
            "hc-fake-voice": {
               "muteButton": false, "cameraButton": true, "gameButton": true, "streamButton": true,
               "deafenButton": "false", "fakesButton": true, "fakeMute": true, "fakeCam": true,
               "fakeDeafen": true, "fakeStream": true, "fakeGame": true, "cutMicTransmission": true,
               "cameraKeys": "ctrl+k", "voiceAccount": "12345678901234567"
            },
            "hc-force-mono": {"showButton": true, "forceMono": true},
            "hc-stereo-mode": {"button": false, "saved": "config"},
            "hc-solo-audio": {"button": true, "showAccountButton": false, "mix": [1, 2]},
            "hc-spotify-activity-toggle": {"location": "header", "show": true},
            "hc-voice-buttons": {"whichNameToShow": "global", "buttonPosition": "right", "useServer": true},
            "hc-voice-vu-meters": {"frameRate": 15, "floorDb": -80, "tileMeterPosition": "bottom-right"},
            "hc-plugins-shortcut": {"title": "Personal shortcut"},
            "hc-halo-keybinds": {"muteKeys": "ctrl+m"},
            "other": {"token": "secret"}
         }
      });
      assert_eq!(
         plugin_settings(&source),
         json!({
            "hc-fake-voice": {
               "muteButton": false, "cameraButton": true, "gameButton": true, "streamButton": true,
               "fakesButton": true
            },
            "hc-force-mono": {"showButton": true},
            "hc-stereo-mode": {"button": false},
            "hc-stereo-loader": {"showStereoModeButton": false},
            "hc-solo-audio": {"showAccountButton": false},
            "hc-spotify-activity-toggle": {"location": "header"},
            "hc-voice-buttons": {"whichNameToShow": "global", "buttonPosition": "right"},
            "hc-voice-vu-meters": {"frameRate": "15", "floorDb": -80, "tileMeterPosition": "bottom-right"}
         })
      );
   }

   #[test]
   fn loader_button_takes_precedence_over_an_old_choice() {
      for visible in [true, false] {
         let settings = plugin_settings(&json!({"settings": {
            "hc-stereo-mode": {"button": !visible},
            "hc-stereo-loader": {"showStereoModeButton": visible}
         }}));
         assert_eq!(
            settings["hc-stereo-loader"]["showStereoModeButton"],
            visible
         );
      }
   }

   #[test]
   fn drops_unrecognised_options_and_nonempty_lists_without_valid_ids() {
      for source in [
         Value::Null,
         json!({"settings": []}),
         json!({"settings": {
            "hc-panel-layout": {"userPanelLayout": "grid99", "buttonOrder": [true, "a/b"], "hiddenButtons": "bad words"},
            "hc-voice-buttons": {"whichNameToShow": "12345678901234567"},
            "hc-voice-vu-meters": {"frameRate": 600, "floorDb": -81, "tileSurfaces": "all"},
            "hc-spotify-activity-toggle": {"location": "sidebar"}
         }}),
      ] {
         assert_eq!(plugin_settings(&source), json!({}));
      }
   }

   #[test]
   fn legacy_and_current_panel_positions_round_trip() {
      for position in [
         "default",
         "all_top",
         "split_row",
         "split_grid2",
         "split_grid3",
         "split_grid4",
         "grid2",
         "grid3",
         "vertical",
         "hidden",
      ] {
         let settings = json!({"hc-panel-layout":{"userPanelLayout":position}});
         assert_eq!(plugin_settings(&json!({"settings":settings})), settings);
      }
   }

   #[test]
   fn copies_only_active_css_theme_overrides() {
      let f = Fixture::new();
      let themes = f.0.join("themes");
      fs::create_dir(&themes).unwrap();
      fs::write(
         themes.join("Mocha test.theme.css"),
         "/*\n * @param speed number 1 0.25..4 Speed\n * @param tint color #fff Tint\n * @param \
          trails switch on Trails\n * @param mood select calm|wild Mood\n */\n:root { \
          --text-default: var(--param-tint); }",
      )
      .unwrap();
      let source = json!({
         "active": "Mocha test.theme.css",
         "quick_css": "@import \"https://example.invalid/test.css\";",
         "quick_css_on": true,
         "settings": {
            "Mocha test.theme.css": {
               "speed": 500, "tint": " #AbC ", "trails": false, "mood": "wild", "notes": "private"
            },
            "other.theme.css": {"color": "#000"}
         }
      });
      assert_eq!(
         theme_settings(&source, &f.0).unwrap(),
         json!({"active": "Mocha test.theme.css", "settings": {
            "Mocha test.theme.css": {"speed": 4.0, "tint": "#aabbcc", "trails": false, "mood": "wild"}
         }})
      );
   }

   #[test]
   fn uses_json_theme_schema_and_rejects_free_form_selects_and_large_numbers() {
      let f = Fixture::new();
      let themes = f.0.join("themes");
      fs::create_dir(&themes).unwrap();
      let file = "Mocha.theme.JSON";
      fs::write(
         themes.join(file),
         json!({
            "tokens": {"text-default": "var(--param-text)"},
            "params": [
               {"name": "text", "kind": "color", "default": "#fff"},
               {"name": "mode", "kind": "select", "options": ["first", "other_mode"]},
               {"name": "glyph", "kind": "select", "options": ["star", "private note"]},
               {"name": "account", "kind": "select", "options": ["12345678901234567"]},
               {"name": "speed", "kind": "number", "default": 1},
               {"name": "limit", "kind": "switch", "default": false},
               {"name": "level", "kind": "number", "default": 1}
            ]
         })
         .to_string(),
      )
      .unwrap();
      let source = json!({"active": file, "settings": {(file): {
         "text": "#F1A",
         "mode": "other_mode",
         "glyph": "private note",
         "account": "12345678901234567",
         "speed": 12_345_678_901_234_567_u64,
         "limit": "true",
         "level": 2.5
      }}});
      assert_eq!(
         theme_settings(&source, &f.0).unwrap(),
         json!({"active": file, "settings": {(file): {
            "text": "#ff11aa", "mode": "other_mode", "level": 2.5
         }}})
      );
   }

   #[test]
   fn omits_missing_invalid_and_non_theme_files() {
      let f = Fixture::new();
      let themes = f.0.join("themes");
      fs::create_dir(&themes).unwrap();
      fs::write(themes.join("broken.theme.json"), "{").unwrap();
      fs::write(themes.join("private.json"), "{}").unwrap();
      fs::write(themes.join("quick.css"), ":root {}").unwrap();
      for name in [
         "broken.theme.json",
         "missing.theme.css",
         "private.json",
         "quick.css",
         "../Mocha.theme.css",
         "dir\\Mocha.theme.json",
         "other:Mocha.theme.css",
         "private\n.theme.css",
      ] {
         let source = json!({"active": name, "settings": {(name): {"speed": 2}}});
         assert_eq!(theme_settings(&source, &f.0).unwrap(), json!({}));
      }
   }
}
