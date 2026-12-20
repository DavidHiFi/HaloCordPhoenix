//! Give a new profile the main window's controls without cloning its login,
//! plugin storage, native permissions, debug shell or remembered voice state.
//! Installed packages are independent copies. Afterwards each profile can
//! update or remove its own packages without the next launch undoing it.
use serde_json::{
   Map,
   Value,
};

use super::{
   COPY,
   File,
   Path,
   Result,
   directory,
   fs,
   io,
   mirror_file,
   plain,
};

const SEEDED: &str = "appearance-v1";
const BAD_SETTINGS: &str =
   "Couldn't read the main window's appearance. Try again after saving its settings.";

// Only package names from the local install. Backups, maps, plugin state,
// user scripts and nested directories are never walked.
fn packages(source: &Path, dest: &Path, kind: &str, extensions: &[&str]) -> Result<()> {
   let from = source.join(kind);
   let to = dest.join(kind);
   directory(&to)?;
   if !plain(&from, true)? {
      return Ok(());
   }
   for entry in fs::read_dir(from).map_err(|_| COPY)? {
      let entry = entry.map_err(|_| COPY)?;
      let path = entry.path();
      if !path
         .extension()
         .and_then(|s| s.to_str())
         .is_some_and(|s| extensions.iter().any(|ext| ext.eq_ignore_ascii_case(s)))
         || !entry.file_type().map_err(|_| COPY)?.is_file()
         || entry.metadata().map_err(|_| COPY)?.len() == 0
      {
         continue;
      }
      let target = to.join(entry.file_name());
      if !plain(&target, false)? {
         mirror_file(&path, &target)?;
      }
   }
   Ok(())
}

// Publish a complete file or nothing. A profile is exclusively locked while
// it is prepared, and an existing setting is always owned by that profile.
fn save(path: &Path, data: &[u8]) -> Result<()> {
   if plain(path, false)? {
      return Ok(());
   }
   let temp = path.with_added_extension("seed-next");
   if plain(&temp, false)? {
      fs::remove_file(&temp).map_err(|_| COPY)?;
   }
   let mut file = File::create_new(&temp).map_err(|_| COPY)?;
   io::Write::write_all(&mut file, data).map_err(|_| COPY)?;
   drop(file);
   fs::rename(temp, path).map_err(|_| COPY)
}

fn name(s: &str) -> bool {
   !s.is_empty()
      && s.len() <= 160
      && s
         .bytes()
         .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
}

fn display_key(plugin: &str, key: &str) -> bool {
   match plugin {
      "hc-panel-layout" => {
         matches!(
            key,
            "userPanelLayout"
               | "iconSize"
               | "buttonContainerSize"
               | "buttonGap"
               | "buttonStyle"
               | "buttonRadius"
               | "buttonColor"
               | "hoverEffect"
               | "glowColor"
               | "panelBackgroundColor"
               | "panelBackgroundOpacity"
               | "hideChevrons"
               | "buttonOrder"
               | "hiddenButtons"
               | "colorfulButtons"
               | "activeColor"
         )
      },
      "hc-mocha-look" => matches!(key, "radius" | "stateColours" | "stayDark"),
      "hc-voice-buttons" => matches!(key, "showChatButton" | "showMuteButton" | "whichNameToShow"),
      "hc-voice-vu-meters" => {
         matches!(
            key,
            "floorDb"
               | "frameRate"
               | "peakHoldEnabled"
               | "selfPanel"
               | "showMeters"
               | "showPeak"
               | "showSelf"
               | "showUserAreaButton"
               | "showWhileDeafened"
         )
      },
      "hc-voice-quality-readout" => key == "level",
      "hc-halo-account-panel-server-profile" => key == "prioritizeServerProfile",
      _ => false,
   }
}

fn plugins(source: &Value) -> Value {
   let mut output = Map::new();
   for key in ["enabled", "disabled"] {
      let ids = source[key]
         .as_array()
         .into_iter()
         .flatten()
         .filter_map(Value::as_str)
         .filter(|s| name(s))
         .map(Value::from)
         .collect();
      output.insert(key.into(), Value::Array(ids));
   }
   let mut settings = Map::new();
   if let Some(entries) = source["settings"].as_object() {
      for (plugin, values) in entries {
         let Some(values) = values.as_object() else {
            continue;
         };
         for (key, value) in values {
            if display_key(plugin, key)
               && (value.is_boolean()
                  || value.is_number()
                  || value
                     .as_str()
                     .is_some_and(|s| s.len() <= 4096 && !s.contains(char::is_control)))
            {
               settings
                  .entry(plugin)
                  .or_insert_with(|| Value::Object(Map::new()))[key] = value.clone();
            }
         }
      }
   }
   output.insert("settings".into(), Value::Object(settings));
   Value::Object(output)
}

fn themes(source: &Value, dest: &Path) -> Result<Value> {
   let mut output = Map::new();
   if let Some(active) = source["active"].as_str()
      && Path::new(active)
         .extension()
         .is_some_and(|ext| ext.eq_ignore_ascii_case("css"))
      && !active.contains(['/', '\\', ':'])
      && plain(&dest.join("themes").join(active), false)?
   {
      output.insert("active".into(), Value::from(active));
   }
   if let Some(enabled) = source["quick_css_on"].as_bool() {
      output.insert("quick_css_on".into(), Value::Bool(enabled));
   }
   Ok(Value::Object(output))
}

fn copy_preferences(source: &Path, dest: &Path) -> Result<()> {
   for filename in ["plugins.json", "themes.json"] {
      let input = source.join(filename);
      let path = dest.join(filename);
      if !plain(&path, false)? && plain(&input, false)? {
         let raw = fs::read(&input).map_err(|_| BAD_SETTINGS)?;
         let value: Value = serde_json::from_slice(&raw).map_err(|_| BAD_SETTINGS)?;
         if !value.is_object() {
            return Err(BAD_SETTINGS);
         }
         let filtered = if filename == "plugins.json" {
            plugins(&value)
         } else {
            themes(&value, dest)?
         };
         save(
            &path,
            &serde_json::to_vec_pretty(&filtered).map_err(|_| COPY)?,
         )?;
      }
   }
   for filename in ["account-buttons.conf", "window.conf"] {
      let input = source.join(filename);
      let path = dest.join(filename);
      if !plain(&path, false)? && plain(&input, false)? {
         let raw = fs::read_to_string(input).map_err(|_| BAD_SETTINGS)?;
         let mut output = String::new();
         for line in raw.lines() {
            let Some((key, _)) = line.split_once('=') else {
               continue;
            };
            let allowed = if filename == "window.conf" {
               matches!(
                  key,
                  "native_titlebar"
                     | "hide_title_row"
                     | "glass"
                     | "tint"
                     | "strength"
                     | "shade"
                     | "menu_fill"
                     | "menu_opacity"
                     | "unfocused"
                     | "battery_glass"
                     | "corners"
                     | "shortcuts"
                     | "no_min_size"
               )
            } else {
               matches!(key, "above" | "chevrons" | "order" | "inline")
            };
            if allowed && line.len() <= 4096 && !line.contains(char::is_control) {
               output.push_str(line);
               output.push('\n');
            }
         }
         if !output.is_empty() {
            save(&path, output.as_bytes())?;
         }
      }
   }
   Ok(())
}

pub(super) fn seed(original: &Path, dest: &Path) -> Result<()> {
   let marker = dest.join(SEEDED);
   if plain(&marker, false)? {
      return Ok(());
   }
   for name in [crate::DATA, crate::LEGACY_DATA] {
      plain(&original.join(name), true)?;
   }
   let home = crate::data_dir(original);
   if !plain(&home, true)? {
      return Ok(());
   }
   packages(&home, dest, "plugins", &["wasm", "js"])?;
   packages(&home, dest, "themes", &["css"])?;
   copy_preferences(&home, dest)?;
   save(&marker, b"1\n")
}

#[cfg(test)]
mod tests {
   use super::*;
   use crate::second_client::{
      prepare,
      tests::Fixture,
   };

   #[test]
   fn seeds_only_packages_and_display_settings_and_keeps_local_changes() {
      let f = Fixture::new();
      let source = f.0.join("DiscordPhoenix/sunbird");
      for group in ["plugins", "themes", "storage", "native", "userplugins"] {
         fs::create_dir_all(source.join(group)).unwrap();
      }
      for name in [
         "plugins/a.wasm",
         "plugins/b.js",
         "themes/Mocha.theme.css",
         "plugins/a.wasm.bak",
         "storage/voice.json",
         "native/mic.dll",
         "userplugins/c.js",
      ] {
         fs::write(source.join(name), b"test").unwrap();
      }
      fs::write(
         source.join("themes.json"),
         br#"{"active":"Mocha.theme.css","quick_css_on":true,"secret":"private"}"#,
      )
      .unwrap();
      fs::write(source.join("plugins.json"), br#"{"enabled":["a","b"],"disabled":["e"],"staff":true,"remote_shell":true,"settings":{"hc-panel-layout":{"iconSize":22,"unknown":"private"},"hc-fake-voice":{"fakeMute":true},"other":{"password":"private"}}}"#).unwrap();
      fs::write(
         source.join("window.conf"),
         "glass=frosted\nicon_path=private\n",
      )
      .unwrap();
      fs::write(
         source.join("account-buttons.conf"),
         "above=1\nchevrons=hide\nunknown=private\n",
      )
      .unwrap();
      let prep = prepare(&f.0).unwrap();
      let home = prep.data.join("halocord");
      for name in ["plugins/a.wasm", "plugins/b.js", "themes/Mocha.theme.css"] {
         assert_eq!(fs::read(home.join(name)).unwrap(), b"test");
      }
      for name in ["plugins/a.wasm.bak", "storage", "native", "userplugins"] {
         assert!(!home.join(name).exists());
      }
      let settings: Value =
         serde_json::from_slice(&fs::read(home.join("plugins.json")).unwrap()).unwrap();
      assert_eq!(
         settings,
         serde_json::json!({"enabled":["a","b"],"disabled":["e"],"settings":{"hc-panel-layout":{"iconSize":22}}})
      );
      assert_eq!(
         fs::read_to_string(home.join("window.conf")).unwrap(),
         "glass=frosted\n"
      );
      assert_eq!(
         fs::read_to_string(home.join("account-buttons.conf")).unwrap(),
         "above=1\nchevrons=hide\n"
      );
      let theme = fs::read_to_string(home.join("themes.json")).unwrap();
      assert!(theme.contains("Mocha.theme.css") && !theme.contains("private"));
      drop(prep);
      fs::write(home.join("plugins.json"), b"local settings").unwrap();
      fs::remove_file(home.join("plugins/b.js")).unwrap();
      drop(prepare(&f.0).unwrap());
      assert_eq!(
         fs::read(home.join("plugins.json")).unwrap(),
         b"local settings"
      );
      assert!(!home.join("plugins/b.js").exists());
   }

   #[test]
   fn interrupted_seed_never_clobbers_existing_profile_and_can_retry() {
      let f = Fixture::new();
      let source = f.0.join("DiscordPhoenix/halocord");
      fs::create_dir_all(source.join("plugins")).unwrap();
      fs::write(source.join("plugins.json"), b"{").unwrap();
      fs::write(source.join("plugins/a.wasm"), b"main").unwrap();
      assert_eq!(prepare(&f.0).err(), Some(BAD_SETTINGS));
      let home =
         f.0.join("HaloCordProfiles/Native/Local/DiscordPhoenix/halocord");
      assert!(!home.join(SEEDED).exists());
      fs::write(home.join("plugins/a.wasm"), b"custom build").unwrap();
      fs::write(source.join("plugins.json"), b"{}").unwrap();
      drop(prepare(&f.0).unwrap());
      assert_eq!(
         fs::read(home.join("plugins/a.wasm")).unwrap(),
         b"custom build"
      );
      assert!(home.join(SEEDED).is_file());
   }
}
