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
      panel_key,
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
   let mut ids = BTreeSet::new();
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
      if kind == "plugins" {
         let id = path.file_stem().and_then(|s| s.to_str()).ok_or(COPY)?;
         // One plugin ID has one source even when its implementation moves
         // from JS to WebAssembly. Do not install over a peer's different type.
         if plain(&to.join(format!("{id}.js")), false)?
            || plain(&to.join(format!("{id}.wasm")), false)?
         {
            continue;
         }
         if !ids.insert(id.to_ascii_lowercase()) {
            return Err(BAD_SETTINGS);
         }
      }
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

pub(super) fn replace(path: &Path, data: &[u8]) -> Result<()> {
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
   // Clear old placement overrides when the main profile uses defaults.
   // Leave unrelated and unknown settings alone.
   if let Some(settings) = local.get_mut("settings") {
      for (plugin, values) in settings.as_object_mut().ok_or(BAD_SETTINGS)? {
         if let Some(dict) = values.as_object_mut() {
            dict.retain(|key, _| !panel_key(plugin, key));
         }
      }
   }
   for (plugin, values) in incoming.as_object().into_iter().flatten() {
      for (key, value) in values
         .as_object()
         .into_iter()
         .flatten()
         .filter(|(key, _)| panel_key(plugin, key))
      {
         local
            .as_object_mut()
            .ok_or(BAD_SETTINGS)?
            .entry("settings")
            .or_insert_with(|| json!({}))
            .as_object_mut()
            .ok_or(BAD_SETTINGS)?
            .entry(plugin)
            .or_insert_with(|| json!({}))
            .as_object_mut()
            .ok_or(BAD_SETTINGS)?
            .insert(key.clone(), value.clone());
      }
   }
   Ok(())
}

const PARTS: [&str; 2] = ["plugins.json", "account-buttons.conf"];
const PENDING: &str = "panel-copy-v1.pending";
const BACKUP: &str = "bak-before-panel-copy";
const CREATED: &str = "panel-created";
const RESTORE: u8 = 1;
const REMOVE_CREATED: u8 = 2;

fn current(path: &Path) -> Result<Option<Vec<u8>>> {
   if let Some(_guard) = crate::file_guard(path).map_err(|_| COPY)? {
      Ok(Some(fs::read(path).map_err(|_| COPY)?))
   } else {
      Ok(None)
   }
}

// Only these two local files may be restored. The journal contains no paths,
// input from another profile or personal settings. A crash between the two
// renames is rolled back before a launcher can use either file.
pub(super) fn recover(dest: &Path) -> Result<()> {
   let pending = dest.join(PENDING);
   let Some(flags) = current(&pending)? else {
      return Ok(());
   };
   if flags.len() != PARTS.len() || flags.iter().any(|&b| b > REMOVE_CREATED) {
      return Err(COPY);
   }
   for (name, &changed) in PARTS.into_iter().zip(&flags) {
      if changed == 0 {
         continue;
      }
      let path = dest.join(name);
      if changed == REMOVE_CREATED {
         // A missing preferences file must stay missing. A synthetic empty
         // object would permanently suppress first-run defaults. Leave any
         // independently saved file alone, even during error recovery.
         if let Some(now) = current(&path)? {
            let prepared = current(&path.with_added_extension(CREATED))?.ok_or(COPY)?;
            if now == prepared {
               fs::remove_file(&path).map_err(|_| COPY)?;
            }
         }
         continue;
      }
      let backup = path.with_added_extension(BACKUP);
      let saved = current(&backup)?.ok_or(COPY)?;
      if name == PARTS[0] {
         object(&saved)?;
      }
      if current(&path)?.as_ref() != Some(&saved) {
         replace(&path, &saved)?;
      }
   }
   finish_copy(dest, &flags)
}

fn finish_copy(dest: &Path, flags: &[u8]) -> Result<()> {
   fs::remove_file(dest.join(PENDING)).map_err(|_| COPY)?;
   for (part, &how) in PARTS.into_iter().zip(flags) {
      if how == REMOVE_CREATED {
         let staged = dest.join(part).with_added_extension(CREATED);
         if plain(&staged, false) == Ok(true) {
            let _ = fs::remove_file(staged);
         }
      }
   }
   Ok(())
}

fn buttons(source: &[u8], local: &[u8]) -> Result<Vec<u8>> {
   let source = std::str::from_utf8(source).map_err(|_| BAD_SETTINGS)?;
   let local = std::str::from_utf8(local).map_err(|_| BAD_SETTINGS)?;
   let mut updated = String::new();
   for line in local
      .lines()
      .filter(|line| !allowed_line(true, line))
      .chain(source.lines().filter(|line| allowed_line(true, line)))
   {
      updated.push_str(line);
      updated.push('\n');
   }
   Ok(updated.into_bytes())
}

/// The manual command never installs code, enables plugins, or copies
/// account-specific settings. It can safely be repeated after a layout edit.
// Exports can be sparse. Keep all options the user did not export, including
// controls from newer versions and locally chosen enablement.
pub(super) fn import_panel(dest: &Path, incoming: &serde_json::Map<String, Value>) -> Result<()> {
   let path = dest.join("plugins.json");
   let before = current(&path)?;
   let mut local = object(before.as_deref().unwrap_or(b"{}"))?;
   let panel = local
      .as_object_mut()
      .ok_or(BAD_SETTINGS)?
      .entry("settings")
      .or_insert_with(|| json!({}))
      .as_object_mut()
      .ok_or(BAD_SETTINGS)?
      .entry("hc-panel-layout")
      .or_insert_with(|| json!({}))
      .as_object_mut()
      .ok_or(BAD_SETTINGS)?;
   if incoming
      .iter()
      .all(|(key, value)| panel.get(key) == Some(value))
   {
      return Ok(());
   }
   panel.extend(incoming.clone());
   let after = serde_json::to_vec_pretty(&local).map_err(|_| COPY)?;
   if let Some(saved) = before {
      let backup = path.with_added_extension("bak-before-testcord");
      crate::write_whole(&backup, |temp| fs::write(temp, &saved)).map_err(|_| COPY)?;
   }
   replace(&path, &after)
}

pub(super) fn copy_panel(original: &Path, dest: &Path) -> Result<()> {
   for name in [crate::DATA, crate::LEGACY_DATA] {
      plain(&original.join(name), true)?;
   }
   let home = crate::data_dir(original);
   recover(dest)?;
   let mut changes = Vec::new();
   let mut flags = [0u8; 2];
   for (i, name) in PARTS.into_iter().enumerate() {
      let path = dest.join(name);
      let default: &[u8] = if i == 0 { b"{}" } else { b"" };
      let source = current(&home.join(name))?;
      let before = current(&path)?;
      let present = before.is_some();
      let source = source.as_deref().unwrap_or(default);
      let before = before.as_deref().unwrap_or(default);
      let after = if i == 0 {
         let incoming = plugin_settings(&object(source)?);
         let mut local = object(before)?;
         let saved = local.clone();
         merge_buttons(&mut local, &incoming)?;
         if local == saved {
            continue;
         }
         serde_json::to_vec_pretty(&local).map_err(|_| COPY)?
      } else {
         buttons(source, before)?
      };
      if after == before {
         continue;
      }
      let backup = path.with_added_extension(if present { BACKUP } else { CREATED });
      plain(&backup, false)?;
      replace(&backup, if present { before } else { &after })?;
      changes.push((path, after));
      flags[i] = if present { RESTORE } else { REMOVE_CREATED };
   }
   if changes.is_empty() {
      return Ok(());
   }
   let pending = dest.join(PENDING);
   replace(&pending, &flags)?;
   for (path, data) in changes {
      if let Err(error) = replace(&path, &data) {
         recover(dest)?;
         return Err(error);
      }
   }
   finish_copy(dest, &flags)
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
         "order" | "inline" => {
            value
               .split(',')
               .map(str::trim)
               .filter(|id| !id.is_empty())
               .all(name)
         },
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
   let pending_ids = plugins
      .iter()
      .filter_map(|(path, _)| path.file_stem()?.to_str())
      .collect();
   super::sources::prepare(&home, dest, &pending_ids)?;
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
   fn new_package_keeps_its_update_source_and_a_local_type_change_wins() {
      let f = Fixture::new();
      let source = f.0.join("DiscordPhoenix/halocord");
      let dest = f.0.join("test");
      for dir in [&source, &dest] {
         fs::create_dir_all(dir.join("plugins")).unwrap();
      }
      for name in ["a", "b"] {
         fs::write(source.join(format!("plugins/{name}.wasm")), b"main").unwrap();
      }
      fs::write(dest.join("plugins/b.js"), b"keep").unwrap();
      let catalog =
         "https://raw.githubusercontent.com/DavidHiFi/HaloCord-Discord-Phoenix/catalog/index.json";
      fs::write(
         source.join("plugin-sources.json"),
         json!({"a":catalog,"b":catalog}).to_string(),
      )
      .unwrap();
      fs::write(source.join("repos.json"), json!([catalog]).to_string()).unwrap();
      seed(&f.0.join("DiscordPhoenix"), &dest).unwrap();
      assert!(dest.join("plugins/a.wasm").is_file());
      assert_eq!(
         object(&fs::read(dest.join("plugin-sources.json")).unwrap()).unwrap(),
         json!({"a":catalog})
      );
      assert!(!dest.join("plugins/b.wasm").exists());
      assert_eq!(fs::read(dest.join("plugins/b.js")).unwrap(), b"keep");
   }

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
   fn interrupted_copy_distinguishes_absent_empty_and_later_saves() {
      let f = Fixture::new();
      let prep = prepare(&f.0).unwrap();
      let home = prep.data.join("halocord");
      let prefs = home.join(PARTS[0]);
      let buttons = home.join(PARTS[1]);
      fs::write(&prefs, b"{}").unwrap();
      fs::write(prefs.with_added_extension(CREATED), b"{}").unwrap();
      fs::write(buttons.with_added_extension(BACKUP), b"").unwrap();
      fs::write(&buttons, b"above=1\n").unwrap();
      fs::write(home.join(PENDING), [REMOVE_CREATED, RESTORE]).unwrap();
      recover(&home).unwrap();
      assert!(!prefs.exists());
      assert!(!prefs.with_added_extension(CREATED).exists());
      assert_eq!(fs::read(&buttons).unwrap(), b"");
      fs::write(&prefs, br#"{"settings":{}}"#).unwrap();
      fs::write(prefs.with_added_extension(CREATED), b"{}").unwrap();
      fs::write(home.join(PENDING), [REMOVE_CREATED, 0]).unwrap();
      recover(&home).unwrap();
      assert_eq!(fs::read(prefs).unwrap(), br#"{"settings":{}}"#);
   }

   #[test]
   fn unfinished_layout_import_recovers_local_state_before_opening() {
      let f = Fixture::new();
      let old = br#"{"settings":{"hc-panel-layout":{"iconSize":18}}}"#;
      fs::write(f.0.join("plugins.json.bak-before-panel-copy"), old).unwrap();
      fs::write(f.0.join("plugins.json"), b"{}").unwrap();
      fs::write(
         f.0.join("account-buttons.conf.bak-before-panel-copy"),
         b"above=1\n",
      )
      .unwrap();
      fs::write(f.0.join(PENDING), [1, 1]).unwrap();
      recover(&f.0).unwrap();
      assert_eq!(fs::read(f.0.join("plugins.json")).unwrap(), old);
      assert_eq!(
         fs::read(f.0.join("account-buttons.conf")).unwrap(),
         b"above=1\n"
      );
      assert!(!f.0.join(PENDING).exists());
      recover(&f.0).unwrap();
      fs::write(f.0.join(PENDING), b"../not-a-path").unwrap();
      assert!(recover(&f.0).is_err());
   }

   #[test]
   fn copy_defaults_removes_only_known_layout_choices() {
      let mut local = json!({"settings":{"hc-fake-voice":{"muteButton":false,"fakeMute":true},"hc-panel-layout":{"custom":4,"buttonGap":2},"hc-voice-vu-meters":{"showMeters":false,"selfPanel":false}}});
      merge_buttons(&mut local, &json!({})).unwrap();
      assert_eq!(
         local,
         json!({"settings":{"hc-fake-voice":{"fakeMute":true},"hc-panel-layout":{"custom":4},"hc-voice-vu-meters":{"showMeters":false}}})
      );
      assert_eq!(
         buttons(b"", b"above=1\nprivate=keep\n").unwrap(),
         b"private=keep\n"
      );
      assert_eq!(
         buttons(b"order=one,two,\n", b"").unwrap(),
         b"order=one,two,\n"
      );
      assert_eq!(buttons(b"inline=../skip,\n", b"").unwrap(), b"");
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
      assert!(data.join("halocord/plugins.json").exists());
      assert!(data.join("halocord/appearance-v1").exists());
      assert_eq!(crate::data_dir(&data), data.join("halocord"));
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
