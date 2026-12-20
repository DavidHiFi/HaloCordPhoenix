//! Converts saved `TestCord` panel choices into `HaloCord` plugin settings.

use serde_json::{
   Map,
   Value,
};

use crate::panel::{
   button_colours,
   valid_plugin_id,
};

const FAKE_STATES_LABELS: &[&str] = &[
   "Fake States",
   "Fake Voice",
   "Fake Voice Menu",
   "Enable Fake States",
   "Disable Fake States",
];
const STEREO_MODE_LABELS: &[&str] = &["Stereo Mode", "Enable Stereo Mode", "Disable Stereo Mode"];

// The first saved alias wins after settings and the DataStore cache are
// combined.
const BUTTONS: &[(&str, &[&str])] = &[
   ("hc-fake-voice.mute", &["Fake Mute"]),
   ("hc-fake-voice.deafen", &["Fake Deafen"]),
   ("hc-fake-voice.camera", &["Fake Camera"]),
   ("hc-fake-voice.stream", &[
      "Fake Stream",
      "Fake Screen Share",
   ]),
   ("hc-fake-voice.game", &["Fake Game", "Fake Game Activity"]),
   ("hc-fake-voice.menu", FAKE_STATES_LABELS),
   ("hc-better-user-tools.mic", &[
      "Mic Test Loopback",
      "better-user-tools-mic-loopback",
   ]),
   ("hc-better-user-tools.radar", &[
      "Off The Radar",
      "Off The Radar (on)",
      "Off The Radar (off)",
      "better-user-tools-off-the-radar",
   ]),
   ("game-activity-toggle", &[
      "Game Activity",
      "Enable Game Activity",
      "Disable Game Activity",
   ]),
   ("hc-anti-move", &[
      "AntiMove&Deco",
      "Enable AntiMove&Deco",
      "Disable AntiMove&Deco",
   ]),
   ("hc-follow-user", &["Follow User"]),
   ("hc-force-mono", &[
      "Force Mono",
      "Enable Force Mono",
      "Disable Force Mono",
   ]),
   ("hc-halo-stream", &["Stream Enhancer"]),
   ("hc-halo-stream.preview", &["Custom Stream Preview"]),
   ("hc-user-notes", &["Open Notes Data"]),
   ("hc-lyrics-status", &[
      "Lyrics Status",
      "Enable Lyrics Status",
      "Disable Lyrics Status",
   ]),
   ("hc-mic-spam-guard", &["Mic Spam Guard"]),
   ("hc-panel-layout", &["Panel Layout"]),
   ("hc-plugins-shortcut", &["Plugins"]),
   ("hc-random-voice", &["Random Voice"]),
   ("hc-solo-audio", &[
      "Solo Audio",
      "Solo Active (Right-click for options)",
   ]),
   ("hc-spotify-activity-toggle", &[
      "Spotify Activity",
      "Turn on Spotify activity",
      "Turn off Spotify activity",
   ]),
   ("hc-stereo-guard", &["Stereo Guard"]),
   ("hc-stereo-loader", STEREO_MODE_LABELS),
];

const TESTCORD_BACKGROUND: &str = "var(--background-gradient-highest, var(--background-base-low))";

/// Keep preview and apply on the same allowlist. An export that only
/// changes shortcuts is valid and must not reset the panel.
pub(super) fn supported(source: &Value) -> Option<Map<String, Value>> {
   let mut settings = Map::new();
   if let Some(panel) = convert(source) {
      settings.insert("hc-panel-layout".to_owned(), panel);
   }
   apply_visibility(source, &mut settings);
   let approved = super::preferences::plugin_settings(&serde_json::json!({"settings": settings}));
   match approved {
      Value::Object(choices) if !choices.is_empty() => Some(choices),
      _ => None,
   }
}

/// Reads an export, a raw settings document, or the `PanelLayout` object
/// itself.
pub(super) fn convert(source: &Value) -> Option<Value> {
   let root = source.as_object()?;
   let mut output = panel(root)
      .into_iter()
      .flatten()
      .filter_map(|(key, value)| panel_value(key, value).map(|value| (key.clone(), value)))
      .collect();
   apply_buttons(source, &mut output);
   (!output.is_empty()).then_some(Value::Object(output))
}

fn plugins(root: &Map<String, Value>) -> Option<&Map<String, Value>> {
   if let Some(settings) = root.get("settings") {
      settings.get("plugins")?.as_object()
   } else {
      root.get("plugins")?.as_object()
   }
}

fn panel(root: &Map<String, Value>) -> Option<&Map<String, Value>> {
   if root.contains_key("settings") || root.contains_key("plugins") {
      plugins(root)?.get("PanelLayout")?.as_object()
   } else {
      Some(root)
   }
}

fn cached_buttons(root: &Map<String, Value>) -> Option<&Map<String, Value>> {
   let rows = root.get("dataStore")?.as_array()?;
   let record = |key: &str| {
      rows.iter().rev().find_map(|row| {
         let [name, value] = row.as_array()?.as_slice() else {
            return None;
         };
         if name.as_str()? != key {
            return None;
         }
         // The offline restore skips marker rows and writes repeated keys in
         // order.
         (value.get("__unreadable").is_none() && value.get("__unserializable").is_none())
            .then_some(value)
      })
   };
   // A current record, even an empty object, supersedes the old key.
   record("panel-layout-configs")
      .filter(|value| !value.is_null())
      .or_else(|| record("deracul-panel-layout-configs"))?
      .as_object()
}

fn panel_value(key: &str, value: &Value) -> Option<Value> {
   let choices: &[&str] = match key {
      // TestCord also saves "hidden", which hides the native controls.
      "userPanelLayout" => {
         &[
            "default",
            "all_top",
            "split_row",
            "split_grid2",
            "split_grid3",
            "split_grid4",
            "grid2",
            "grid3",
            "vertical",
         ]
      },
      "buttonStyle" => {
         &[
            "default",
            "filled",
            "pill",
            "square",
            "outlined",
            "outlineold",
         ]
      },
      "hoverEffect" => &["default", "glow", "none", "scale", "bright"],
      "iconSize" => return number(value, 12.0, 28.0),
      "buttonContainerSize" => return number(value, 24.0, 48.0),
      "buttonGap" => return number(value, 0.0, 12.0),
      "panelBackgroundOpacity" => return number(value, 0.0, 100.0),
      "hideChevrons" | "pluginsCollapsed" => return value.as_bool().map(Value::Bool),
      "glowColor" => return rgb(value.as_str()?).map(Value::from),
      "panelBackgroundColor" => {
         let text = value.as_str()?.trim();
         return match text {
            "" | TESTCORD_BACKGROUND => Some(Value::from("")),
            _ => rgb(text).map(Value::from),
         };
      },
      _ => return None,
   };
   let text = value.as_str()?;
   choices.contains(&text).then(|| Value::from(text))
}

fn number(value: &Value, min: f64, max: f64) -> Option<Value> {
   (min..=max)
      .contains(&value.as_f64()?)
      .then(|| value.clone())
}

fn rgb(text: &str) -> Option<&str> {
   let text = text.trim();
   let digits = text.strip_prefix('#')?;
   (matches!(digits.len(), 3 | 6) && digits.bytes().all(|digit| digit.is_ascii_hexdigit()))
      .then_some(text)
}

fn button_configs<'a>(
   root: &'a Map<String, Value>,
) -> impl Fn(&[&str]) -> Option<&'a Map<String, Value>> {
   let disk = panel(root)
      .and_then(|panel| panel.get("buttonConfigs"))
      .and_then(Value::as_object);
   let cache = cached_buttons(root);
   move |labels| {
      labels.iter().find_map(|label| {
         // TestCord spreads the settings over the cache by key. A sparse record
         // replaces the whole cached record for that label.
         let config = disk
            .and_then(|disk| disk.get(*label))
            .or_else(|| cache.and_then(|cache| cache.get(*label)))?
            .as_object()?;
         if let Some(saved) = config.get("label")
            && !labels.contains(&saved.as_str()?)
         {
            return None;
         }
         Some(config)
      })
   }
}

fn button_hidden(config: Option<&Map<String, Value>>) -> Option<bool> {
   config?.get("hidden")?.as_bool()
}

/// Merge explicitly saved visibility and placement into the destination's
/// `settings` object from `plugins.json`. Returns the number of Boolean keys
/// applied, including equal values. An empty map can be used to count choices
/// for a preview. Existing non-object plugin entries are skipped.
fn apply_visibility(source: &Value, saved: &mut Map<String, Value>) -> usize {
   let Some(root) = source.as_object() else {
      return 0;
   };
   let plugins = plugins(root);
   let property = |plugin: &str, key: &str| plugins?.get(plugin)?.get(key);
   let button_config = button_configs(root);

   // TestCord's Stereo Mode switch controls the audio profile. Its shortcut
   // visibility is saved separately by Panel Layout.
   let stereo_mode = button_hidden(button_config(STEREO_MODE_LABELS)).map(|hidden| !hidden);
   let fake_states = property("FakeVoicePremium", "userAreaButton")
      .and_then(Value::as_bool)
      .or_else(|| button_hidden(button_config(FAKE_STATES_LABELS)).map(|hidden| !hidden));
   // The chat bar and channel toolbar have no matching native Shield placement.
   let shield = match property("StreamProof", "location").and_then(Value::as_str) {
      Some("headerbar") => Some(true),
      Some("disabled") => Some(false),
      _ => None,
   };

   let edits = [
      (
         "hc-user-notes",
         "addNotesDataToolBar",
         property("UserNotes", "addNotesDataToolBar").and_then(Value::as_bool),
      ),
      (
         "hc-follow-user",
         "showPanelButton",
         property("FollowUser", "showPanelButton").and_then(Value::as_bool),
      ),
      (
         "hc-halo-stream",
         "showPanelButton",
         property("StreamEnhancer", "showPanelButton").and_then(Value::as_bool),
      ),
      ("hc-halo-stream-proof", "headerShield", shield),
      (
         "hc-halo-stream-proof",
         "showAccountShortcut",
         shield.map(|_| false),
      ),
      ("hc-fake-voice", "fakesButton", fake_states),
      ("hc-stereo-loader", "showStereoModeButton", stereo_mode),
   ];
   let mut count = 0;
   for (plugin, key, value) in edits {
      let Some(value) = value else {
         continue;
      };
      if let Some(settings) = saved
         .entry(plugin)
         .or_insert_with(|| Value::Object(Map::new()))
         .as_object_mut()
      {
         settings.insert(key.into(), Value::Bool(value));
         count += 1;
      }
   }
   count
}

/// Apply just the button overrides in the export to the saved hc-panel-layout
/// object. Merge the other keys from convert separately so its standalone lists
/// do not replace the destination lists before this runs.
pub(super) fn apply_buttons(source: &Value, saved: &mut Map<String, Value>) {
   let Some(root) = source.as_object() else {
      return;
   };
   let button_config = button_configs(root);
   let hide_panel_button = panel(root)
      .and_then(|panel| panel.get("hideUserPanelButton"))
      .and_then(Value::as_bool);

   let mut order = Vec::new();
   let mut hidden = Vec::new();
   let mut colorful = Vec::new();
   let mut active = Vec::new();
   let mut inactive = Vec::new();
   let mut chords = Vec::new();
   for &(id, labels) in BUTTONS {
      let config = button_config(labels);
      let mut hide = button_hidden(config);
      // TestCord can hide its layout button through either setting.
      if id == "hc-panel-layout"
         && let Some(dedicated) = hide_panel_button
      {
         hide = Some(dedicated || hide.unwrap_or(false));
      }
      if let Some(value) = hide {
         hidden.push((id, value.then_some("")));
      }
      let Some(config) = config else {
         continue;
      };

      if let Some(position) = config.get("order") {
         if position.is_null() {
            order.push((id, None));
         } else if let Some(position) = position.as_i64() {
            order.push((id, Some(position)));
         }
      }
      if let Some(value) = config.get("keybind") {
         if value.is_null() || value.as_str().is_some_and(|v| v.trim().is_empty()) {
            chords.push((id, None));
         } else if let Some(chord) = value.as_str().and_then(|v| crate::panel_chord::parse(v).ok()) {
            chords.push((id, Some(chord)));
         }
      }
      if let Some(value) = config.get("colorfulActiveButton").and_then(Value::as_bool) {
         colorful.push((id, value.then_some("")));
         if !value {
            active.push((id, None));
         } else if let Some(color) = button_color(config.get("color"), "#5865f2") {
            active.push((id, Some(color)));
         }
      }
      if let Some(value) = config
         .get("colorfulInActiveButton")
         .and_then(Value::as_bool)
      {
         if !value {
            inactive.push((id, None));
         } else if let Some(color) = button_color(config.get("colorOff"), "#000000") {
            inactive.push((id, Some(color)));
         }
      }
   }

   merge_order(saved, &order);
   merge_assignments(saved, "hiddenButtons", &hidden, false);
   merge_assignments(saved, "colorfulButtons", &colorful, false);
   merge_assignments(saved, "buttonActiveColors", &active, true);
   merge_assignments(saved, "buttonInactiveColors", &inactive, true);
   merge_chords(saved, &chords);
}

// Apply edits as one set. Swaps are valid, conflicting exports leave the
// existing shortcuts alone, and an explicit clear affects only its action.
fn merge_chords(saved: &mut Map<String, Value>, edits: &[(&str, Option<String>)]) {
   const KEY: &str = "buttonShortcuts";
   if edits.is_empty() {
      return;
   }
   let old = saved.get(KEY).and_then(Value::as_str).unwrap_or_default();
   let Some(mut bindings) = crate::panel_chord::bindings(old) else {
      return;
   };
   for (id, chord) in edits {
      if let Some(chord) = chord {
         bindings.insert((*id).to_owned(), chord.clone());
      } else {
         bindings.remove(*id);
      }
   }
   let value = crate::panel_chord::encode(&bindings);
   if crate::panel_chord::bindings(&value).is_some() {
      saved.insert(KEY.to_owned(), Value::String(value));
   }
}

fn button_color<'a>(value: Option<&'a Value>, default: &'static str) -> Option<&'a str> {
   let Some(value) = value else {
      return Some(default);
   };
   match value.as_str()? {
      "" => Some(default),
      color => rgb(color),
   }
}

// The native renderer and editor also accept this legacy owner ID.
fn canonical_id(id: &str) -> &str {
   if id == "hc-stereo-mode" {
      "hc-stereo-loader"
   } else {
      id
   }
}

fn saved_ids(value: Option<&Value>) -> Vec<&str> {
   let ids: Vec<_> = match value {
      Some(Value::String(text)) => text.split([',', '\n']).collect(),
      Some(Value::Array(items)) => items.iter().filter_map(Value::as_str).collect(),
      _ => return Vec::new(),
   };
   ids.into_iter()
      .map(str::trim)
      .filter(|id| valid_plugin_id(id))
      .collect()
}

fn merge_order(saved: &mut Map<String, Value>, edits: &[(&str, Option<i64>)]) {
   const KEY: &str = "buttonOrder";
   if edits.is_empty() {
      return;
   }
   let mut ordered: Vec<_> = edits
      .iter()
      .filter_map(|&(id, position)| Some((position?, id)))
      .collect();
   ordered.sort_unstable();
   let mut ordered = ordered.into_iter().map(|(_, id)| id);

   // Reuse the slots of the edited buttons. Any additional buttons follow in
   // their imported order. Untouched buttons keep their relative order.
   let mut ids: Vec<_> = saved_ids(saved.get(KEY))
      .into_iter()
      .filter_map(|id| {
         match edits
            .iter()
            .find(|&&(target, _)| target == canonical_id(id))
         {
            Some((_, Some(_))) => ordered.next(),
            Some((_, None)) => None,
            None => Some(id),
         }
      })
      .collect();
   ids.extend(ordered);
   saved.insert(KEY.into(), Value::from(ids.join(", ")));
}

fn merge_assignments(
   saved: &mut Map<String, Value>,
   key: &str,
   edits: &[(&str, Option<&str>)],
   colours: bool,
) {
   if edits.is_empty() {
      return;
   }
   let mut entries: Vec<_> = if colours {
      let text = saved.get(key).and_then(Value::as_str).unwrap_or_default();
      button_colours(text)
         .unwrap_or_default()
         .into_iter()
         .map(|(id, colour, _)| (id, colour))
         .collect()
   } else {
      saved_ids(saved.get(key))
         .into_iter()
         .map(|id| (id, ""))
         .collect()
   };
   for &(id, value) in edits {
      if value.is_none() {
         expand_inherited_assignment(&mut entries, id);
      }
      entries.retain(|&(saved_id, _)| canonical_id(saved_id) != id);
      if let Some(value) = value {
         entries.push((id, value));
      }
   }
   let text = if colours {
      entries
         .iter()
         .map(|(id, color)| format!("{id}={color}"))
         .collect::<Vec<_>>()
         .join(", ")
   } else {
      entries
         .iter()
         .map(|&(id, _)| id)
         .collect::<Vec<_>>()
         .join(", ")
   };
   saved.insert(key.into(), Value::from(text));
}

fn expand_inherited_assignment<'a>(entries: &mut Vec<(&'a str, &'a str)>, id: &str) {
   let Some((owner, _)) = id.split_once('.') else {
      return;
   };
   let Some((index, &(_, value))) = entries.iter().enumerate().find(|(_, (id, _))| *id == owner)
   else {
      return;
   };
   // The owner assignment affects every button in the group. Expand it so
   // clearing one button keeps the other buttons' existing choices.
   let siblings: Vec<_> = BUTTONS
      .iter()
      .map(|&(id, _)| id)
      .filter(|&sibling| {
         sibling != id
            && sibling
               .split_once('.')
               .is_some_and(|(group, _)| group == owner)
      })
      .filter(|&sibling| !entries.iter().any(|&(id, _)| id == sibling))
      .map(|sibling| (sibling, value))
      .collect();
   entries.retain(|&(id, _)| id != owner);
   entries.splice(index..index, siblings);
}

#[cfg(test)]
mod tests {
   use serde_json::{
      Map,
      Value,
      json,
   };

   use super::{
      apply_buttons,
      apply_visibility,
      convert,
   };

   #[test]
   fn imports_notes_toolbar_switch_but_never_note_text() {
      let mut saved = Map::new();
      let source = json!({"plugins": {"UserNotes":{"addNotesDataToolBar":false,"notes":"private","importOverwrite":true}}});
      assert_eq!(apply_visibility(&source, &mut saved), 1);
      assert_eq!(saved["hc-user-notes"], json!({"addNotesDataToolBar":false}));
   }

   #[test]
   fn reads_export_raw_settings_and_panel_only() {
      let panel = json!({
         "enabled": true,
         "userPanelLayout": "split_grid3",
         "buttonStyle": "outlineold",
         "hoverEffect": "bright",
         "hideChevrons": false,
         "iconSize": 24,
         "buttonContainerSize": 40,
         "buttonGap": 7.5,
         "panelBackgroundColor": "var(--background-gradient-highest, var(--background-base-low))",
         "panelBackgroundOpacity": 0,
         "glowColor": " #abc "
      });
      let settings = json!({"plugins": {"PanelLayout": &panel, "Other": {"iconSize": 13}}});
      let export = json!({"settings": &settings, "quickCss": "ignored"});
      let expected = json!({
         "userPanelLayout": "split_grid3",
         "buttonStyle": "outlineold",
         "hoverEffect": "bright",
         "hideChevrons": false,
         "iconSize": 24,
         "buttonContainerSize": 40,
         "buttonGap": 7.5,
         "panelBackgroundColor": "",
         "panelBackgroundOpacity": 0,
         "glowColor": "#abc"
      });
      for source in [&export, &settings, &panel] {
         assert_eq!(convert(source).as_ref(), Some(&expected));
      }
   }

   #[test]
   fn translates_supported_buttons_and_numeric_order() {
      let panel = json!({"buttonConfigs": {
         "Fake Mute": {
            "label": "Fake Mute", "order": 40,
            "colorfulActiveButton": true, "color": "#abc",
            "colorfulInActiveButton": true, "colorOff": "#123ABC"
         },
         "Fake Deafen": {
            "order": 30, "hidden": true, "colorfulActiveButton": true, "color": "#128aed"
         },
         "Fake Camera": {"order": 20, "colorfulInActiveButton": true},
         "Fake Stream": {"order": 10},
         "Fake Game": {"order": 50, "hidden": true},
         "Fake States": {"order": 60, "colorfulActiveButton": true},
         "Mic Test Loopback": {"order": 0},
         "Off The Radar (off)": {"order": 80}
      }});
      assert_eq!(
         convert(&panel),
         Some(json!({
            "buttonOrder": concat!(
               "hc-better-user-tools.mic, hc-fake-voice.stream, hc-fake-voice.camera, ",
               "hc-fake-voice.deafen, hc-fake-voice.mute, hc-fake-voice.game, ",
               "hc-fake-voice.menu, hc-better-user-tools.radar"
            ),
            "hiddenButtons": "hc-fake-voice.deafen, hc-fake-voice.game",
            "colorfulButtons": "hc-fake-voice.mute, hc-fake-voice.deafen, hc-fake-voice.menu",
            "buttonActiveColors": concat!(
               "hc-fake-voice.mute=#abc, hc-fake-voice.deafen=#128aed, ",
               "hc-fake-voice.menu=#5865f2"
            ),
            "buttonInactiveColors": "hc-fake-voice.mute=#123ABC, hc-fake-voice.camera=#000000"
         }))
      );
   }

   #[test]
   fn skips_native_buttons_invalid_values_and_unrelated_fields() {
      let panel = json!({
         "userPanelLayout": "hidden",
         "hideChevrons": "true",
         "forceNativeButtonColor": true,
         "hideUserAccountArea": true,
         "buttonStyle": "unknown",
         "hoverEffect": 10,
         "buttonContainerSize": "40",
         "iconSize": 29,
         "buttonGap": -1,
         "panelBackgroundOpacity": 101,
         "panelBackgroundColor": "url(ignored)",
         "glowColor": "#12",
         "buttonOrder": "mute",
         "buttonConfigs": {
            "Mute": {"hidden": true, "order": 0},
            "Deafen": {"hidden": true, "colorfulActiveButton": true},
            "User Settings": {"hidden": true, "colorfulInActiveButton": true},
            "123456789012345678": {"label": "Fake Mute", "hidden": true},
            "Fake Mute": {"label": "Mute", "hidden": true, "order": 20},
            "Fake Game": {"order": "30", "hidden": "true", "keybind": "ignored"},
            "Fake Stream": {
               "colorfulActiveButton": true, "color": "#1234",
               "colorfulInActiveButton": true, "colorOff": "#abcdef01"
            },
            "Fake Camera": {"colorfulInActiveButton": true, "colorOff": "#12zz45"},
            "Off The Radar (on)": {"colorfulInActiveButton": false, "colorOff": "#fff"}
         }
      });
      assert_eq!(
         convert(&panel),
         Some(json!({"colorfulButtons": "hc-fake-voice.stream", "buttonInactiveColors": ""}))
      );
   }

   #[test]
   fn deduplicates_aliases_and_orders_ties_by_destination_id() {
      let panel = json!({"buttonConfigs": {
         "Fake States": {"order": 0, "colorfulInActiveButton": true, "colorOff": "#abc"},
         "Fake Voice": {"order": 5, "colorfulInActiveButton": true, "colorOff": "#def"},
         "Off The Radar (on)": {"order": 0},
         "Off The Radar (off)": {"order": 4}
      }});
      assert_eq!(
         convert(&panel),
         Some(json!({
            "buttonOrder": "hc-better-user-tools.radar, hc-fake-voice.menu",
            "buttonInactiveColors": "hc-fake-voice.menu=#abc"
         }))
      );
   }

   #[test]
   fn only_a_saved_boolean_can_collapse_the_drawer() {
      for collapsed in [false, true] {
         let panel = json!({"pluginsCollapsed": collapsed});
         let source = json!({"settings":{"plugins":{"PanelLayout":panel}}});
         assert_eq!(super::supported(&source).unwrap()["hc-panel-layout"], panel);
      }
      assert!(super::supported(&json!({"pluginsCollapsed": "yes"})).is_none());
   }

   #[test]
   fn rejects_empty_or_unrecognised_sources() {
      for source in [
         json!(null),
         json!([]),
         json!({}),
         json!({"settings": {"plugins": {"Other": {"iconSize": 20}}}, "iconSize": 24}),
         json!({"settings": {"plugins": {"PanelLayout": []}}, "iconSize": 24}),
      ] {
         assert_eq!(convert(&source), None);
      }
   }

   #[test]
   fn imports_verified_testcord_plugin_labels() {
      let source = json!({"buttonConfigs": {
         "Stereo Mode": {"order": 10},
         "Enable Force Mono": {"order": 20},
         "Solo Active (Right-click for options)": {"order": 30},
         "Follow User": {"order": 40},
         "Turn off Spotify activity": {"order": 50},
         "Game Activity": {"order": 60},
         "Random Voice": {"order": 70},
         "Lyrics Status": {"order": 80},
         "Stereo Guard": {"order": 90},
         "Mic Spam Guard": {"order": 100},
         "AntiMove&Deco": {"order": 110},
         "Stream Enhancer": {"order": 120},
         "Plugins": {"order": 130},
         "Panel Layout": {"order": 140},
         "Following private display name": {"order": 0}
      }});
      assert_eq!(
         convert(&source),
         Some(json!({"buttonOrder": concat!(
            "hc-stereo-loader, hc-force-mono, hc-solo-audio, hc-follow-user, ",
            "hc-spotify-activity-toggle, game-activity-toggle, hc-random-voice, ",
            "hc-lyrics-status, hc-stereo-guard, hc-mic-spam-guard, hc-anti-move, ",
            "hc-halo-stream, hc-plugins-shortcut, hc-panel-layout"
         )}))
      );
      assert_eq!(
         convert(&json!({"hideChevrons": true})),
         Some(json!({"hideChevrons": true}))
      );
   }

   #[test]
   fn honours_disk_and_cache_precedence_per_saved_label() {
      let source = json!({
         "settings": {"plugins": {"PanelLayout": {"buttonConfigs": {
            "Stereo Mode": {"hidden": false},
            "Solo Audio": {"order": 20}
         }}}},
         "dataStore": [
            ["deracul-panel-layout-configs", {"Random Voice": {"hidden": true}}],
            ["panel-layout-configs", {
               "Stereo Mode": {"hidden": true, "order": 30},
               "Solo Audio": {"colorfulActiveButton": true},
               "Force Mono": {"hidden": true, "order": 10, "linkedTo": ["ignored"]}
            }],
            ["panel-layout-configs", {"__unreadable": true, "error": "ignored"}],
            ["other", {"Fake Camera": {"hidden": true}}]
         ]
      });
      assert_eq!(
         convert(&source),
         Some(json!({
            "buttonOrder": "hc-force-mono, hc-solo-audio",
            "hiddenButtons": "hc-force-mono"
         }))
      );
   }

   #[test]
   fn uses_only_the_real_backup_rows_and_falls_back_when_current_is_null() {
      let mut source = json!({
         "dataStore": [
            ["deracul-panel-layout-configs", {"Solo Audio": {"hidden": true}}],
            ["panel-layout-configs", {"Follow User": {"hidden": true}}],
            ["panel-layout-configs", null],
            ["panel-layout-configs", {"Fake Camera": {"hidden": true}}, "invalid"]
         ]
      });
      assert_eq!(
         convert(&source),
         Some(json!({"hiddenButtons": "hc-solo-audio"}))
      );
      source["dataStore"][2][1] = json!({});
      assert_eq!(convert(&source), None);
      source["dataStore"] = json!({"panel-layout-configs": {"Solo Audio": {"hidden": true}}});
      assert_eq!(convert(&source), None);
   }

   #[test]
   fn merges_explicit_edits_and_preserves_unrelated_saved_buttons() {
      let source = json!({"buttonConfigs": {
         "Fake Mute": {"hidden": false, "order": 30, "colorfulActiveButton": false},
         "Force Mono": {"hidden": true, "order": 10, "colorfulInActiveButton": false},
         "Stereo Mode": {"order": null, "colorfulActiveButton": true, "color": "#123"},
         "Random Voice": {"order": 20, "colorfulInActiveButton": true, "colorOff": "#abc"},
         "Follow User": {"hidden": "true", "order": "0", "colorfulActiveButton": true, "color": "bad"},
         "arbitrary": {"hidden": true}
      }, "hideChevrons": true});
      let mut saved: Map<String, Value> = serde_json::from_value(json!({
         "buttonOrder": ["custom.one", "hc-fake-voice.mute", "custom.two", "hc-force-mono", "hc-stereo-mode", "custom.three"],
         "hiddenButtons": "custom.hidden,\nhc-fake-voice.mute",
         "colorfulButtons": "custom.active, hc-fake-voice.mute",
         "buttonActiveColors": "custom.active=#afe, hc-fake-voice.mute=#111, hc-stereo-mode=#222, hc-follow-user=#987",
         "buttonInactiveColors": "custom.inactive=#ABC, hc-force-mono=#fff",
         "hideChevrons": false
      })).unwrap();
      let expected = json!({
         "buttonOrder": "custom.one, hc-force-mono, custom.two, hc-random-voice, custom.three, hc-fake-voice.mute",
         "hiddenButtons": "custom.hidden, hc-force-mono",
         "colorfulButtons": "custom.active, hc-follow-user, hc-stereo-loader",
         "buttonActiveColors": "custom.active=#afe, hc-follow-user=#987, hc-stereo-loader=#123",
         "buttonInactiveColors": "custom.inactive=#ABC, hc-random-voice=#abc",
         "hideChevrons": false
      });
      apply_buttons(&source, &mut saved);
      assert_eq!(Some(&saved), expected.as_object());
      apply_buttons(&source, &mut saved);
      assert_eq!(Some(&saved), expected.as_object());
   }

   #[test]
   fn sparse_records_do_not_clear_and_explicit_resets_can_clear_last_entry() {
      let mut saved: Map<String, Value> = serde_json::from_value(json!({
         "hiddenButtons": "hc-stereo-mode",
         "colorfulButtons": "hc-stereo-loader",
         "buttonActiveColors": "hc-stereo-loader=#abc"
      }))
      .unwrap();
      let before = saved.clone();
      apply_buttons(
         &json!({"buttonConfigs": {
            "Stereo Mode": {"hidden": "false", "color": "#123", "colorfulInActiveButton": []}
         }}),
         &mut saved,
      );
      assert_eq!(saved, before);

      let reset = json!({"buttonConfigs": {
         "Stereo Mode": {"hidden": false, "colorfulActiveButton": false}
      }});
      apply_buttons(&reset, &mut saved);
      let expected = json!({"hiddenButtons": "", "colorfulButtons": "", "buttonActiveColors": ""});
      assert_eq!(Some(&saved), expected.as_object());
      assert_eq!(convert(&reset), Some(expected));
   }

   #[test]
   fn unhide_and_clear_one_member_of_a_saved_button_group() {
      let mut saved: Map<String, Value> = serde_json::from_value(json!({
         "hiddenButtons": "custom.one, hc-better-user-tools, hc-better-user-tools.mic, custom.two",
         "colorfulButtons": "hc-better-user-tools",
         "buttonActiveColors": "hc-better-user-tools=#abc, hc-better-user-tools.radar=#def",
         "buttonInactiveColors": "hc-better-user-tools=#fed"
      }))
      .unwrap();
      apply_buttons(
         &json!({"buttonConfigs": {
            "Mic Test Loopback": {"hidden": false, "colorfulActiveButton": false, "colorfulInActiveButton": false}
         }}),
         &mut saved,
      );
      assert_eq!(
         Some(&saved),
         json!({
            "hiddenButtons": "custom.one, hc-better-user-tools.radar, custom.two",
            "colorfulButtons": "hc-better-user-tools.radar",
            "buttonActiveColors": "hc-better-user-tools.radar=#def",
            "buttonInactiveColors": "hc-better-user-tools.radar=#fed"
         })
         .as_object()
      );
   }

   #[test]
   fn merges_only_explicit_plugin_display_preferences() {
      let source = json!({"plugins": {
         "FollowUser": {"showPanelButton": false, "enabled": true, "target": "ignored"},
         "StreamEnhancer": {"showPanelButton": true, "bitrate": 123},
         "StreamProof": {"location": "headerbar", "enabled": false},
         "FakeVoicePremium": {"userAreaButton": false, "fakeMute": true},
         "StereoLoader": {"stereoMode": true, "savedAudioState": "ignored", "enabled": true},
         "PanelLayout": {"buttonConfigs": {"Stereo Mode": {"hidden": false}}}
      }});
      let mut local = json!({"enabled": ["mine"], "disabled": ["hc-follow-user"], "settings": {
         "hc-follow-user": {"showPanelButton": true, "target": "local"},
         "hc-halo-stream-proof": {"showAccountShortcut": true, "hidePreview": true},
         "hc-fake-voice": {"fakesButton": true, "fakeMute": false},
         "hc-stereo-loader": {"stereoMode": false},
         "other": {"keep": 42}
      }, "account": {"local": true}});
      let expected = json!({"enabled": ["mine"], "disabled": ["hc-follow-user"], "settings": {
         "hc-follow-user": {"showPanelButton": false, "target": "local"},
         "hc-halo-stream": {"showPanelButton": true},
         "hc-halo-stream-proof": {"headerShield": true, "showAccountShortcut": false, "hidePreview": true},
         "hc-fake-voice": {"fakesButton": false, "fakeMute": false},
         "hc-stereo-loader": {"showStereoModeButton": true, "stereoMode": false},
         "other": {"keep": 42}
      }, "account": {"local": true}});
      for source in [json!({"settings": &source}), source] {
         assert_eq!(
            apply_visibility(&source, local["settings"].as_object_mut().unwrap()),
            6
         );
         assert_eq!(local, expected);
      }
   }

   #[test]
   fn dedicated_hide_and_saved_panel_button_hide_both_apply() {
      let original = json!({"hiddenButtons": "custom.hidden, hc-panel-layout, hc-panel-layout",
                            "buttonActiveColors": "custom.hidden=#abc"});
      for (dedicated, per_button, expected) in [
         (true, false, "custom.hidden, hc-panel-layout"),
         (false, true, "custom.hidden, hc-panel-layout"),
         (false, false, "custom.hidden"),
      ] {
         let source = json!({
            "hideUserPanelButton": dedicated,
            "buttonConfigs": {"Panel Layout": {"hidden": per_button}}
         });
         let mut saved = original.as_object().unwrap().clone();
         for _ in 0..2 {
            apply_buttons(&source, &mut saved);
            assert_eq!(saved["hiddenButtons"], expected);
            assert_eq!(saved["buttonActiveColors"], "custom.hidden=#abc");
         }
      }
      assert_eq!(
         convert(&json!({"hideUserPanelButton": true})),
         Some(json!({"hiddenButtons": "hc-panel-layout"}))
      );
      assert_eq!(
         convert(&json!({"hideUserPanelButton": false})),
         Some(json!({"hiddenButtons": ""}))
      );
   }

   #[test]
   fn deduplicates_visibility_aliases_and_respects_the_saved_record() {
      let mut source = json!({
         "settings": {"plugins": {"PanelLayout": {"buttonConfigs": {
            "Fake States": {"hidden": false},
            "Enable Fake States": {"hidden": true},
            "Stereo Mode": {"order": 3},
            "Disable Stereo Mode": {"hidden": false}
         }}}},
         "dataStore": [["panel-layout-configs", {
            "Fake States": {"hidden": true},
            "Stereo Mode": {"hidden": false}
         }]]
      });
      let mut saved = Map::new();
      assert_eq!(apply_visibility(&source, &mut saved), 1);
      assert_eq!(saved["hc-fake-voice"]["fakesButton"], true);
      assert!(!saved.contains_key("hc-stereo-loader"));

      source["settings"]["plugins"]["FakeVoicePremium"] = json!({"userAreaButton": false});
      source["settings"]["plugins"]["PanelLayout"]["buttonConfigs"]["Stereo Mode"]["hidden"] =
         json!(true);
      assert_eq!(apply_visibility(&source, &mut saved), 2);
      assert_eq!(saved["hc-fake-voice"]["fakesButton"], false);
      assert_eq!(saved["hc-stereo-loader"]["showStereoModeButton"], false);
   }

   #[test]
   fn imports_explicit_disabled_placement_and_keeps_partial_or_invalid_data_local() {
      let original = json!({
         "hc-follow-user": {"showPanelButton": true},
         "hc-halo-stream": {"showPanelButton": false},
         "hc-halo-stream-proof": {"headerShield": true, "showAccountShortcut": true},
         "hc-fake-voice": null,
         "hc-stereo-loader": {"showStereoModeButton": true}
      });
      let mut saved = original.as_object().unwrap().clone();
      for source in [
         json!(null),
         json!({"settings": null, "plugins": {"FollowUser": {"showPanelButton": false}}}),
         json!({"plugins": {
            "FollowUser": {"showPanelButton": "false"},
            "StreamEnhancer": {"showPanelButton": 1},
            "StreamProof": {"location": "chatbar"},
            "FakeVoiceStates": {"enabled": true, "fakeMute": true},
            "StereoLoader": {"enabled": true, "stereoMode": false}
         }}),
         json!({"plugins": {"StreamProof": {"location": "channeltoolbar"}}}),
         json!({"plugins": {"StreamProof": {"location": true}}}),
         json!({"buttonConfigs": {
            "Fake States": {"hidden": true, "label": "Other"},
            "Stereo Mode": {"hidden": "true"}
         }}),
      ] {
         assert_eq!(apply_visibility(&source, &mut saved), 0);
         assert_eq!(Some(&saved), original.as_object());
      }

      let source = json!({"plugins": {
         "StreamProof": {"location": "disabled"},
         "FakeVoicePremium": {"userAreaButton": true}
      }});
      assert_eq!(apply_visibility(&source, &mut saved), 2);
      assert_eq!(
         saved["hc-halo-stream-proof"],
         json!({"headerShield": false, "showAccountShortcut": false})
      );
      assert_eq!(saved["hc-fake-voice"], Value::Null);
      assert_eq!(saved["hc-stereo-loader"]["showStereoModeButton"], true);
   }
}
