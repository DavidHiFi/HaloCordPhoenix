//! Converts saved `TestCord` panel choices into `HaloCord` plugin settings.
use serde_json::{
   Map,
   Value,
};

// The first saved alias wins when TestCord stored multiple labels for a button.
const BUTTONS: &[(&str, &[&str])] = &[
   ("hc-fake-voice.mute", &["Fake Mute"]),
   ("hc-fake-voice.deafen", &["Fake Deafen"]),
   ("hc-fake-voice.camera", &["Fake Camera"]),
   ("hc-fake-voice.stream", &[
      "Fake Stream",
      "Fake Screen Share",
   ]),
   ("hc-fake-voice.game", &["Fake Game", "Fake Game Activity"]),
   ("hc-fake-voice.menu", &[
      "Fake States",
      "Fake Voice",
      "Fake Voice Menu",
      "Enable Fake States",
      "Disable Fake States",
   ]),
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
];

const TESTCORD_BACKGROUND: &str = "var(--background-gradient-highest, var(--background-base-low))";

/// Reads an export, a raw settings document, or the `PanelLayout` object
/// itself.
pub(super) fn convert(source: &Value) -> Option<Value> {
   let root = source.as_object()?;
   let panel = if let Some(settings) = root.get("settings") {
      settings.get("plugins")?.get("PanelLayout")?.as_object()?
   } else if let Some(plugins) = root.get("plugins") {
      plugins.get("PanelLayout")?.as_object()?
   } else {
      root
   };

   let mut output = panel
      .iter()
      .filter_map(|(key, value)| panel_value(key, value).map(|value| (key.clone(), value)))
      .collect();
   if let Some(buttons) = panel.get("buttonConfigs").and_then(Value::as_object) {
      convert_buttons(buttons, &mut output);
   }
   (!output.is_empty()).then_some(Value::Object(output))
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

fn convert_buttons(source: &Map<String, Value>, output: &mut Map<String, Value>) {
   let mut order = Vec::new();
   let mut hidden = Vec::new();
   let mut colorful = Vec::new();
   let mut active = Vec::new();
   let mut inactive = Vec::new();
   for &(id, labels) in BUTTONS {
      let Some(config) = labels.iter().find_map(|label| {
         let config = source.get(*label)?.as_object()?;
         // TestCord saves both the key and label. Reject a mismatched target.
         if let Some(saved) = config.get("label")
            && !labels.contains(&saved.as_str()?)
         {
            return None;
         }
         Some(config)
      }) else {
         continue;
      };

      if let Some(position) = config.get("order").and_then(Value::as_i64) {
         order.push((position, id));
      }
      if config.get("hidden").and_then(Value::as_bool) == Some(true) {
         hidden.push(id);
      }
      if config.get("colorfulActiveButton").and_then(Value::as_bool) == Some(true) {
         colorful.push(id);
         if let Some(color) = button_color(config.get("color"), "#5865f2") {
            active.push(format!("{id}={color}"));
         }
      }
      if config
         .get("colorfulInActiveButton")
         .and_then(Value::as_bool)
         == Some(true)
         && let Some(color) = button_color(config.get("colorOff"), "#000000")
      {
         inactive.push(format!("{id}={color}"));
      }
   }

   order.sort_unstable();
   let order: Vec<_> = order.into_iter().map(|(_, id)| id).collect();
   // An absent list leaves the destination's choice alone.
   for (key, value) in [
      ("buttonOrder", order.join(", ")),
      ("hiddenButtons", hidden.join(", ")),
      ("colorfulButtons", colorful.join(", ")),
      ("buttonActiveColors", active.join(", ")),
      ("buttonInactiveColors", inactive.join(", ")),
   ] {
      if !value.is_empty() {
         output.insert(key.into(), Value::from(value));
      }
   }
}

fn button_color<'a>(value: Option<&'a Value>, default: &'static str) -> Option<&'a str> {
   match value {
      None => Some(default),
      Some(value) => {
         let color = value.as_str()?;
         if color.is_empty() {
            Some(default)
         } else {
            rgb(color)
         }
      },
   }
}

#[cfg(test)]
mod tests {
   use serde_json::json;

   use super::convert;

   #[test]
   fn reads_export_raw_settings_and_panel_only() {
      let panel = json!({
         "enabled": true,
         "userPanelLayout": "split_grid3",
         "buttonStyle": "outlineold",
         "hoverEffect": "bright",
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
         "hideChevrons": true,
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
         Some(json!({"colorfulButtons": "hc-fake-voice.stream"}))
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
   fn rejects_empty_or_unrecognised_sources_and_ignores_backup_datastore() {
      for source in [
         json!(null),
         json!([]),
         json!({}),
         json!({"buttonConfigs": {"Fake Mute": {"hidden": false}}}),
         json!({"settings": {"plugins": {"Other": {"iconSize": 20}}}, "iconSize": 24}),
         json!({"settings": {"plugins": {"PanelLayout": []}}, "iconSize": 24}),
         json!({"dataStore": [["panel-layout-configs", {"Fake Mute": {"hidden": true}}]]}),
      ] {
         assert_eq!(convert(&source), None);
      }
   }
}
