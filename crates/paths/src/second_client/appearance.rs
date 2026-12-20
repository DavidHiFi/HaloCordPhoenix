//! Give a new profile the main window's controls without cloning its login,
//! plugin storage, native permissions, debug shell or remembered voice state.
//! Installed packages are independent copies. Afterwards each profile can
//! update or remove its own packages without the next launch undoing it.
use std::{
   collections::BTreeSet,
   path::PathBuf,
};

use serde_json::{
   Value,
   json,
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
   preferences::{
      plugin_settings,
      theme_settings,
   },
};

const SEEDED: &str = "appearance-v1";
const BAD_SETTINGS: &str =
   "Couldn't read the main window's appearance. Try again after saving its settings.";

// Discover the full set first. No executable plugin is installed before its
// settings are in place, including after an interrupted first launch.
fn pending(source: &Path, dest: &Path, kind: &str) -> Result<Vec<(PathBuf, PathBuf)>> {
   let from = source.join(kind);
   let to = dest.join(kind);
   directory(&to)?;
   let mut files = Vec::new();
   if !plain(&from, true)? {
      return Ok(files);
   }
   for entry in fs::read_dir(from).map_err(|_| COPY)? {
      let entry = entry.map_err(|_| COPY)?;
      let path = entry.path();
      let valid = if kind == "themes" {
         path
            .file_name()
            .and_then(|s| s.to_str())
            .is_some_and(phoenix_themes::valid_theme_file)
      } else {
         matches!(
            path.extension().and_then(|s| s.to_str()),
            Some("wasm" | "js")
         ) && path.file_stem().and_then(|s| s.to_str()).is_some_and(name)
      };
      if !valid
         || !entry.file_type().map_err(|_| COPY)?.is_file()
         || entry.metadata().map_err(|_| COPY)?.len() == 0
         || !plain(&path, false)?
      {
         continue;
      }
      let target = to.join(entry.file_name());
      if !plain(&target, false)? {
         files.push((path, target));
      }
   }
   Ok(files)
}

fn save(path: &Path, data: &[u8]) -> Result<()> {
   if plain(path, false)? {
      return Ok(());
   }
   replace(path, data)
}

fn replace(path: &Path, data: &[u8]) -> Result<()> {
   let temp = path.with_added_extension("seed-next");
   if plain(&temp, false)? {
      fs::remove_file(&temp).map_err(|_| COPY)?;
   }
   let mut file = File::create_new(&temp).map_err(|_| COPY)?;
   io::Write::write_all(&mut file, data).map_err(|_| COPY)?;
   file.sync_all().map_err(|_| COPY)?;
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

fn object(bytes: &[u8]) -> Result<Value> {
   let value: Value = serde_json::from_slice(bytes).map_err(|_| BAD_SETTINGS)?;
   if !value.is_object() {
      return Err(BAD_SETTINGS);
   }
   Ok(value)
}
fn choices<'a>(value: &'a Value, key: &str) -> Result<BTreeSet<&'a str>> {
   let Some(raw) = value.get(key) else {
      return Ok(BTreeSet::new());
   };
   raw.as_array()
      .ok_or(BAD_SETTINGS)?
      .iter()
      .map(|v| v.as_str().ok_or(BAD_SETTINGS))
      .collect()
}

const DECK: &str = "hc-deck";

fn prepare_plugins(source: &Path, dest: &Path, packages: &[(PathBuf, PathBuf)]) -> Result<()> {
   let input = source.join("plugins.json");
   let output = dest.join("plugins.json");
   let source = if plain(&input, false)? {
      object(&fs::read(input).map_err(|_| BAD_SETTINGS)?)?
   } else {
      json!({})
   };
   let on = choices(&source, "enabled")?;
   let off = choices(&source, "disabled")?;
   let added: BTreeSet<_> = packages
      .iter()
      .filter_map(|(p, _)| p.file_stem()?.to_str())
      .collect();
   // The physical Deck has one command queue. Only the main window owns it
   // unless the user deliberately switches the integration on here.
   if !plain(&output, false)? {
      let enabled: Vec<_> = on
         .iter()
         .copied()
         .filter(|&id| name(id) && id != DECK && !off.contains(id))
         .collect();
      let mut disabled: BTreeSet<_> = off.iter().copied().filter(|id| name(id)).collect();
      if added.contains(DECK) {
         disabled.insert(DECK);
      }
      let filtered =
         json!({"enabled":enabled,"disabled":disabled,"settings":plugin_settings(&source)});
      return save(
         &output,
         &serde_json::to_vec_pretty(&filtered).map_err(|_| COPY)?,
      );
   }
   if added.is_empty() {
      return Ok(());
   }
   let raw = fs::read(&output).map_err(|_| COPY)?;
   let mut local = object(&raw)?;
   let local_on = choices(&local, "enabled")?;
   let local_off = choices(&local, "disabled")?;
   let mut enable = Vec::new();
   let mut disable = Vec::new();
   for id in added {
      if local_on.contains(id) || local_off.contains(id) {
         continue;
      }
      // Unknown defaults must not silently start new code on an established
      // account.
      if id != DECK && on.contains(id) && !off.contains(id) {
         enable.push(Value::from(id));
      } else {
         disable.push(Value::from(id));
      }
   }
   if enable.is_empty() && disable.is_empty() {
      return Ok(());
   }
   for (key, extra) in [("enabled", enable), ("disabled", disable)] {
      if !extra.is_empty() {
         if local.get(key).is_none() {
            local[key] = json!([]);
         }
         local[key].as_array_mut().ok_or(BAD_SETTINGS)?.extend(extra);
      }
   }
   // Only a local copy stays here. Never transport account settings between
   // profiles.
   save(
      &output.with_added_extension("bak-before-profile-import"),
      &raw,
   )?;
   replace(
      &output,
      &serde_json::to_vec_pretty(&local).map_err(|_| COPY)?,
   )
}

fn merge_buttons(local: &mut Value, incoming: &Value) -> Result<()> {
   for (plugin, values) in incoming.as_object().into_iter().flatten() {
      if matches!(
         plugin.as_str(),
         "hc-mocha-look" | "hc-voice-buttons" | "hc-voice-quality-readout"
      ) {
         continue;
      }
      let plugins = local
         .as_object_mut()
         .ok_or(BAD_SETTINGS)?
         .entry("settings")
         .or_insert_with(|| json!({}))
         .as_object_mut()
         .ok_or(BAD_SETTINGS)?;
      let dict = plugins
         .entry(plugin)
         .or_insert_with(|| json!({}))
         .as_object_mut()
         .ok_or(BAD_SETTINGS)?;
      for (key, value) in values.as_object().into_iter().flatten() {
         if plugin == "hc-voice-vu-meters"
            && !matches!(key.as_str(), "selfPanel" | "showUserAreaButton")
         {
            continue;
         }
         dict.insert(key.clone(), value.clone());
      }
   }
   Ok(())
}

/// The manual command never installs code, enables plugins, or copies
/// account-specific settings. It can safely be repeated after a layout edit.
pub(super) fn copy_panel(original: &Path, dest: &Path) -> Result<()> {
   for n in [crate::DATA, crate::LEGACY_DATA] {
      plain(&original.join(n), true)?;
   }
   let home = crate::data_dir(original);
   let mut changes = Vec::new();
   let input = home.join("plugins.json");
   if plain(&input, false)? {
      let source = object(&fs::read(&input).map_err(|_| BAD_SETTINGS)?)?;
      let incoming = plugin_settings(&source);
      let output = dest.join("plugins.json");
      let before = if plain(&output, false)? {
         Some(fs::read(&output).map_err(|_| COPY)?)
      } else {
         None
      };
      let mut local = before
         .as_deref()
         .map(object)
         .transpose()?
         .unwrap_or_else(|| json!({}));
      let saved = local.clone();
      merge_buttons(&mut local, &incoming)?;
      if local != saved {
         changes.push((
            output,
            before,
            serde_json::to_vec_pretty(&local).map_err(|_| COPY)?,
         ));
      }
   }
   let buttons = "account-buttons.conf";
   let input = home.join(buttons);
   if plain(&input, false)? {
      let source = fs::read_to_string(&input).map_err(|_| BAD_SETTINGS)?;
      let output = dest.join(buttons);
      let before = if plain(&output, false)? {
         Some(fs::read(&output).map_err(|_| COPY)?)
      } else {
         None
      };
      let additions: Vec<_> = source
         .lines()
         .filter(|line| allowed_line(true, line))
         .collect();
      if !additions.is_empty() {
         let raw =
            std::str::from_utf8(before.as_deref().unwrap_or_default()).map_err(|_| BAD_SETTINGS)?;
         let mut updated = String::new();
         for line in raw
            .lines()
            .filter(|line| !allowed_line(true, line))
            .chain(additions)
         {
            updated.push_str(line);
            updated.push('\n');
         }
         if updated != raw {
            changes.push((output, before, updated.into_bytes()));
         }
      }
   }
   for (path, old, _) in &changes {
      if let Some(bytes) = old {
         let backup = path.with_added_extension("bak-before-panel-copy");
         plain(&backup, false)?;
         replace(&backup, bytes)?;
      }
   }
   for (i, (path, _, bytes)) in changes.iter().enumerate() {
      if let Err(error) = replace(path, bytes) {
         for (done, before, _) in changes[..i].iter().rev() {
            if let Some(raw) = before {
               replace(done, raw)?;
            } else {
               fs::remove_file(done).map_err(|_| COPY)?;
            }
         }
         return Err(error);
      }
   }
   Ok(())
}

fn allowed_line(panel: bool, line: &str) -> bool {
   line.len() <= 4096
      && !line.contains(char::is_control)
      && line
         .split_once('=')
         .is_some_and(|(key, value)| allow_setting(panel, key.trim(), value.trim()))
}

fn allow_setting(panel: bool, key: &str, value: &str) -> bool {
   if panel {
      return match key {
         "above" => matches!(value, "0" | "1"),
         "chevrons" => matches!(value, "show" | "hide"),
         "order" | "inline" => value.is_empty() || value.split(',').all(|id| name(id.trim())),
         _ => false,
      };
   }
   match key {
      "native_titlebar" | "hide_title_row" | "title_buttons" | "battery_glass" | "shortcuts"
      | "no_min_size" => matches!(value, "true" | "false"),
      "glass" => matches!(value, "frosted" | "clear" | "off"),
      "tint" | "menu_fill" => phoenix_themes::parse_css_color(value).is_some(),
      "strength" | "shade" | "menu_opacity" => value.parse::<u8>().is_ok_and(|v| v <= 100),
      "unfocused" => matches!(value, "keep" | "solid"),
      "corners" => matches!(value, "round" | "small" | "square"),
      "icon" => matches!(value, "mocha" | "green" | "discord"),
      _ => false,
   }
}

fn copy_preferences(source: &Path, dest: &Path) -> Result<()> {
   let input = source.join("themes.json");
   let path = dest.join("themes.json");
   if !plain(&path, false)? && plain(&input, false)? {
      let src = object(&fs::read(&input).map_err(|_| BAD_SETTINGS)?)?;
      let filtered = theme_settings(&src, dest)?;
      save(
         &path,
         &serde_json::to_vec_pretty(&filtered).map_err(|_| COPY)?,
      )?;
   }
   for filename in ["account-buttons.conf", "window.conf"] {
      let input = source.join(filename);
      let path = dest.join(filename);
      if !plain(&path, false)? && plain(&input, false)? {
         let raw = fs::read_to_string(input).map_err(|_| BAD_SETTINGS)?;
         let mut output = String::new();
         for line in raw.lines() {
            if allowed_line(filename == "account-buttons.conf", line) {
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
   let plugins = pending(&home, dest, "plugins")?;
   let themes = pending(&home, dest, "themes")?;
   for (from, to) in themes {
      mirror_file(&from, &to)?;
   }
   copy_preferences(&home, dest)?;
   prepare_plugins(&home, dest, &plugins)?;
   for (from, to) in plugins {
      mirror_file(&from, &to)?;
   }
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
   fn manual_panel_copy_is_idempotent_and_never_transfers_activity_or_plugin_code() {
      use crate::second_client::copy_panel_from;
      let f = Fixture::new();
      assert!(copy_panel_from(&f.0, 3).is_err());
      let prep = prepare(&f.0).unwrap();
      let home = prep.data.join("halocord");
      let source = f.0.join("DiscordPhoenix/halocord");
      fs::create_dir_all(source.join("plugins")).unwrap();
      fs::write(source.join("plugins/extra.js"), b"// plugin").unwrap();
      fs::write(
         source.join("account-buttons.conf"),
         "inline=\nabove=1\nprivate=hidden\n",
      )
      .unwrap();
      fs::write(source.join("plugins.json"),br#"{"enabled":["new"],"settings":{"hc-panel-layout":{"iconSize":24},"hc-fake-voice":{"muteButton":false,"fakeMute":true},"hc-mocha-look":{"radius":2}}}"#).unwrap();
      let local=br#"{"enabled":["mine"],"settings":{"hc-fake-voice":{"muteButton":true,"fakeMute":false},"other":{"foo":42}}}"#;
      fs::write(home.join("plugins.json"), local).unwrap();
      fs::write(
         home.join("account-buttons.conf"),
         "inline=one\nprivate=mine\n",
      )
      .unwrap();
      assert_eq!(copy_panel_from(&f.0, 2).err(), Some(super::super::BUSY));
      drop(prep);
      for _ in 0..2 {
         copy_panel_from(&f.0, 2).unwrap();
      }
      assert_eq!(
         fs::read(home.join("plugins.json.bak-before-panel-copy")).unwrap(),
         local
      );
      let after = object(&fs::read(home.join("plugins.json")).unwrap()).unwrap();
      assert_eq!(
         after,
         json!({"enabled":["mine"],"settings":{"hc-panel-layout":{"iconSize":24},"hc-fake-voice":{"muteButton":false,"fakeMute":false},"other":{"foo":42}}})
      );
      assert_eq!(
         fs::read_to_string(home.join("account-buttons.conf")).unwrap(),
         "private=mine\ninline=\nabove=1\n"
      );
      assert!(!home.join("plugins/extra.js").exists());
   }

   #[test]
   fn failed_second_panel_write_restores_the_first_file() {
      let f = Fixture::new();
      let prep = prepare(&f.0).unwrap();
      let home = prep.data.join("halocord");
      let source = f.0.join("DiscordPhoenix/halocord");
      fs::create_dir_all(&source).unwrap();
      fs::write(
         source.join("plugins.json"),
         br#"{"settings":{"hc-panel-layout":{"iconSize":24}}}"#,
      )
      .unwrap();
      fs::write(source.join("account-buttons.conf"), "above=1\n").unwrap();
      fs::write(home.join("plugins.json"), b"{}").unwrap();
      fs::write(home.join("account-buttons.conf"), "above=0\n").unwrap();
      fs::create_dir(home.join("account-buttons.conf.seed-next")).unwrap();
      drop(prep);
      assert!(super::super::copy_panel_from(&f.0, 2).is_err());
      assert_eq!(fs::read(home.join("plugins.json")).unwrap(), b"{}");
      assert_eq!(
         fs::read(home.join("account-buttons.conf")).unwrap(),
         b"above=0\n"
      );
      assert!(home.join("plugins.json.bak-before-panel-copy").is_file());
   }

   #[test]
   fn existing_profiles_keep_choices_and_import_before_install() {
      let f = Fixture::new();
      let prep = prepare(&f.0).unwrap();
      let local = prep.data.join("halocord");
      drop(prep);
      let src = f.0.join("DiscordPhoenix/halocord");
      fs::create_dir_all(src.join("plugins")).unwrap();
      for id in [
         "local-on",
         "local-off",
         "master-off",
         "unknown",
         "new-on",
         "hc-deck",
      ] {
         fs::write(src.join(format!("plugins/{id}.js")), b"// disabled fixture").unwrap();
      }
      let before=br#"{"enabled":["local-on"],"disabled":["local-off"],"settings":{"other":{"value":42}},"staff":false}"#;
      fs::write(local.join("plugins.json"), before).unwrap();
      fs::write(src.join("plugins.json"),br#"{"enabled":["local-off","hc-deck","new-on"],"disabled":["local-on","master-off"],"settings":{"other":{"value":100}}}"#).unwrap();
      drop(prepare(&f.0).unwrap());
      let config = object(&fs::read(local.join("plugins.json")).unwrap()).unwrap();
      assert_eq!(
         choices(&config, "enabled").unwrap(),
         BTreeSet::from(["local-on", "new-on"])
      );
      assert_eq!(
         choices(&config, "disabled").unwrap(),
         BTreeSet::from(["local-off", "master-off", "unknown", "hc-deck"])
      );
      assert_eq!(config["settings"]["other"]["value"], 42);
      assert_eq!(config["staff"], false);
      assert_eq!(
         fs::read(local.join("plugins.json.bak-before-profile-import")).unwrap(),
         before
      );
      assert!(local.join("plugins/master-off.js").is_file());
   }

   #[test]
   fn bad_local_choices_leave_the_package_uninstalled() {
      let f = Fixture::new();
      let prep = prepare(&f.0).unwrap();
      let local = prep.data.join("halocord");
      drop(prep);
      let src = f.0.join("DiscordPhoenix/halocord/plugins");
      fs::create_dir_all(&src).unwrap();
      fs::write(src.join("a.js"), b"// only after choices").unwrap();
      fs::write(local.join("plugins.json"), br#"{"disabled":"bad"}"#).unwrap();
      assert_eq!(prepare(&f.0).err(), Some(BAD_SETTINGS));
      assert!(!local.join("plugins/a.js").exists());
      assert!(!local.join(SEEDED).exists());
   }

   #[test]
   fn legacy_profile_migrates_before_any_import() {
      let f = Fixture::new();
      let prep = prepare(&f.0).unwrap();
      let data = prep.data.clone();
      drop(prep);
      fs::create_dir_all(data.join("sunbird")).unwrap();
      fs::write(
         data.join("sunbird/plugins.json"),
         br#"{"enabled":["mine"]}"#,
      )
      .unwrap();
      let src = f.0.join("DiscordPhoenix/halocord/plugins");
      fs::create_dir_all(&src).unwrap();
      fs::write(src.join("new.js"), b"// test").unwrap();
      drop(prepare(&f.0).unwrap());
      assert!(!data.join("halocord/plugins.json").exists());
      assert!(!data.join("halocord/appearance-v1").exists());
      crate::move_data(&data).unwrap();
      drop(prepare(&f.0).unwrap());
      let local = object(&fs::read(data.join("halocord/plugins.json")).unwrap()).unwrap();
      assert_eq!(local["enabled"], json!(["mine"]));
      assert_eq!(local["disabled"], json!(["new"]));
   }

   #[test]
   fn only_import_trusted_formats_and_keep_empty_inline_distinct() {
      assert!(allow_setting(true, "inline", ""));
      assert!(allow_setting(
         true,
         "inline",
         "hc-fake-voice, hc-stereo-loader"
      ));
      assert!(!allow_setting(true, "inline", "hc-fake-voice/extra"));
      assert!(!allow_setting(false, "glass", "a private value"));
      assert!(allow_setting(false, "title_buttons", "true"));
      let f = Fixture::new();
      let themes = f.0.join("DiscordPhoenix/halocord/themes");
      fs::create_dir_all(&themes).unwrap();
      fs::write(themes.join("new.theme.json"), b"{}").unwrap();
      fs::write(themes.join("secrets.json"), b"{}").unwrap();
      let prep = prepare(&f.0).unwrap();
      let to = prep.data.join("halocord/themes");
      assert!(to.join("new.theme.json").is_file());
      assert!(!to.join("secrets.json").exists());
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
      assert!(!home.join("plugins/a.wasm").exists());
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
