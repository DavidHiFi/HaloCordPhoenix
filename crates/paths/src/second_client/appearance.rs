//! Give a new profile the main window's controls without cloning its login,
//! plugin storage, native permissions, debug shell or remembered voice state.
//! Installed packages are independent copies. Afterwards each profile can
//! update or remove its own packages without the next launch undoing it.
use std::{
   collections::{
      BTreeMap,
      BTreeSet,
   },
   path::PathBuf,
};

pub(super) mod local_plugins;

use serde_json::{
   Value,
   json,
   map::Entry,
};

use super::{
   COPY,
   File,
   Path,
   Result,
   directory,
   fs,
   io,
   plain,
   preferences::{
      full_plugin_settings,
      panel_key,
      plugin_settings,
      theme_settings,
   },
};

const SEEDED: &str = "appearance-v2";
const BAD_SETTINGS: &str =
   "Couldn't read the main window's appearance. Try again after saving its settings.";

fn is_backup_or_temp(name: &str) -> bool {
   let lower = name.to_ascii_lowercase();
   let ext_is = |ext: &str| {
      Path::new(&lower)
         .extension()
         .is_some_and(|e| e.eq_ignore_ascii_case(ext))
   };
   lower == "_old"
      || lower.contains(".bak")
      || ext_is("old")
      || ext_is("hcp-partial")
      || ext_is("seed-next")
      || ext_is("package-copy-next")
}

pub(super) fn valid_theme_name(file: &str) -> bool {
   !file.is_empty()
      && file.encode_utf16().count() <= 255
      && !file.contains(['/', '\\', ':', '<', '>', '"', '|', '?', '*'])
      && !file.contains(char::is_control)
      && !file.contains("..")
      && !is_backup_or_temp(file)
      && (phoenix_themes::valid_theme_file(file)
         || Path::new(file)
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("css")))
}

// Discover the full set first. No executable plugin is installed before its
// settings are in place, including after an interrupted first launch.
fn pending(
   source: &Path,
   dest: &Path,
   kind: &str,
   eligible: impl Fn(&str) -> bool,
) -> Result<Vec<(PathBuf, PathBuf)>> {
   let from = source.join(kind);
   let to = dest.join(kind);
   directory(&to)?;
   let mut files = Vec::new();
   if !plain(&from, true)? {
      return Ok(files);
   }
   let mut ids: BTreeMap<String, Option<(PathBuf, PathBuf)>> = BTreeMap::new();
   // A user plugin can be a single file or a directory with an entry point.
   // Never shadow the owner's version with another format or a stale build.
   let mut reserved = BTreeSet::new();
   if kind == "plugins" {
      let user = dest.join("userplugins");
      if let Some(_user) = crate::directory_guard(&user).map_err(|_| COPY)? {
         for item in fs::read_dir(&user).map_err(|_| COPY)? {
            let entry = item.map_err(|_| COPY)?;
            let file = entry.file_name().to_string_lossy().to_ascii_lowercase();
            let id = file
               .strip_suffix(".wasm")
               .or_else(|| file.strip_suffix(".js"));
            if let Some(id) = id {
               reserved.insert(id.to_owned());
            }
            reserved.insert(file);
         }
      }
   }
   for entry in fs::read_dir(from).map_err(|_| COPY)? {
      let entry = entry.map_err(|_| COPY)?;
      let path = entry.path();
      let valid = if kind == "themes" {
         path
            .file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|file| valid_theme_name(file) && eligible(file))
      } else {
         path
            .file_name()
            .and_then(|s| s.to_str())
            .is_some_and(|file| !is_backup_or_temp(file))
            && matches!(
               path.extension().and_then(|s| s.to_str()),
               Some("wasm" | "js")
            )
            && path
               .file_stem()
               .and_then(|s| s.to_str())
               .is_some_and(|id| name(id) && eligible(id))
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
         if reserved.contains(&id.to_ascii_lowercase())
            || plain(&to.join(format!("{id}.js")), false)?
            || plain(&to.join(format!("{id}.wasm")), false)?
         {
            continue;
         }
         // The runtime gives Wasm precedence when a JS port is left behind.
         // A case collision is ambiguous. Skip just that ID, and never fall
         // back to executing the shadowed JS if Wasm fails verification.
         let slot = ids.entry(id.to_ascii_lowercase());
         match slot {
            std::collections::btree_map::Entry::Vacant(slot) => {
               slot.insert(Some((path, target)));
            },
            std::collections::btree_map::Entry::Occupied(mut slot) => {
               if let Some((seen, _)) = slot.get() {
                  if seen.file_stem() != path.file_stem() || seen.extension() == path.extension() {
                     slot.insert(None);
                  } else if path.extension().is_some_and(|ext| ext == "wasm") {
                     slot.insert(Some((path, target)));
                  }
               }
            },
         }
         continue;
      }
      if !plain(&target, false)? {
         files.push((path, target));
      }
   }
   files.extend(ids.into_values().flatten());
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

fn update_seed_file(path: &Path, before: &[u8], after: &[u8]) -> Result<()> {
   save(
      &path.with_added_extension("bak-before-profile-import"),
      before,
   )?;
   replace(path, after)
}

fn fill_plugin_settings(local: &mut Value, incoming: Value) -> Result<bool> {
   let Value::Object(incoming) = incoming else {
      return Ok(false);
   };
   if incoming.is_empty() {
      return Ok(false);
   }
   let Some(settings) = local
      .as_object_mut()
      .ok_or(BAD_SETTINGS)?
      .entry("settings")
      .or_insert_with(|| json!({}))
      .as_object_mut()
   else {
      return Ok(false);
   };

   let mut changed = false;
   for (plugin, values) in incoming {
      let local = settings.entry(plugin).or_insert_with(|| json!({}));
      let (Some(local), Value::Object(values)) = (local.as_object_mut(), values) else {
         continue;
      };
      for (key, value) in values {
         if let Entry::Vacant(entry) = local.entry(key) {
            entry.insert(value);
            changed = true;
         }
      }
   }
   Ok(changed)
}

const DECK: &str = "hc-deck";

type Copies = Vec<(super::receipts::Verified, PathBuf)>;

fn all_plugins(
   home: &Path,
   dest: &Path,
   catalogues: &mut super::sources::Catalogues,
) -> Result<(Copies, BTreeSet<String>)> {
   let peer = super::sources::Catalogues::read(dest)?;
   let candidates = pending(home, dest, "plugins", |_| true)?;
   let mut copies = Vec::new();
   let mut catalogue_ids = BTreeSet::new();
   for (from, to) in candidates {
      let id = from.file_stem().and_then(|s| s.to_str()).ok_or(COPY)?;
      if let Some(file) = super::receipts::open_any(&from, catalogues.binding(id))? {
         if file.legacy {
            let _ = catalogues.recognise_release(id);
         }
         if catalogues.candidate(&peer, id) && catalogues.compatible(&peer, id) {
            catalogue_ids.insert(id.to_owned());
         }
         copies.push((file, to));
      }
   }
   Ok((copies, catalogue_ids))
}

fn copy_tree_missing(
   from_dir: &Path,
   to_dir: &Path,
   allow_file: impl Fn(&str) -> bool + Copy,
) -> Result<usize> {
   if !plain(from_dir, true)? {
      return Ok(0);
   }
   let _from_guard = crate::directory_guard(from_dir).map_err(|_| COPY)?;
   let mut copied = 0;
   for entry in fs::read_dir(from_dir).map_err(|_| COPY)? {
      let entry = entry.map_err(|_| COPY)?;
      let Some(file_name) = entry.file_name().to_str().map(str::to_owned) else {
         continue;
      };
      if is_backup_or_temp(&file_name) {
         continue;
      }
      let from = entry.path();
      let to = to_dir.join(&file_name);
      let file_type = entry.file_type().map_err(|_| COPY)?;
      if file_type.is_dir() {
         if !plain(&from, true)? {
            continue;
         }
         directory(to_dir)?;
         copied += copy_tree_missing(&from, &to, allow_file)?;
      } else if file_type.is_file() {
         if !allow_file(&file_name) || !plain(&from, false)? || plain(&to, false)? {
            continue;
         }
         directory(to_dir)?;
         let mut input = crate::file_guard(&from).map_err(|_| COPY)?.ok_or(COPY)?;
         let before = input.metadata().map_err(|_| COPY)?;
         publish_package(&to, |out| {
            let written = io::copy(&mut input, out)?;
            if written != before.len() {
               return Err(io::Error::other("file changed during copy"));
            }
            Ok(())
         })?;
         copied += 1;
      }
   }
   Ok(copied)
}

fn merge_native_grants(local: &mut Value, incoming: &Value) -> bool {
   if incoming.is_null() {
      return false;
   }
   let Some(obj) = local.as_object_mut() else {
      return false;
   };
   match obj.get_mut("native") {
      None => {
         obj.insert("native".into(), incoming.clone());
         true
      },
      Some(existing) if existing.is_null() => {
         *existing = incoming.clone();
         true
      },
      Some(Value::Array(dest_arr)) => {
         let Some(src_arr) = incoming.as_array() else {
            return false;
         };
         let mut changed = false;
         for item in src_arr {
            if !dest_arr.contains(item) {
               dest_arr.push(item.clone());
               changed = true;
            }
         }
         changed
      },
      Some(Value::Object(dest_map)) => {
         let Some(src_map) = incoming.as_object() else {
            return false;
         };
         let mut changed = false;
         for (k, v) in src_map {
            if let Entry::Vacant(slot) = dest_map.entry(k.clone()) {
               slot.insert(v.clone());
               changed = true;
            }
         }
         changed
      },
      _ => false,
   }
}

fn write_full_plugins(
   dest: &Path,
   added: &BTreeSet<&str>,
   settings: PluginSettings,
) -> Result<()> {
   let PluginSettings {
      source,
      mut local,
      before,
   } = settings;
   let output = dest.join("plugins.json");
   let main = Switches::read(&source)?;
   let incoming = full_plugin_settings(&source);
   let source_has_content = source.as_object().is_some_and(|m| !m.is_empty());

   if before.is_none() {
      if !source_has_content && added.is_empty() {
         return Ok(());
      }
      let enabled: Vec<_> = main
         .on
         .iter()
         .copied()
         .filter(|&id| name(id) && main.incoming(id) == Some(true))
         .collect();
      let mut disabled: BTreeSet<_> = main.off.iter().copied().filter(|id| name(id)).collect();
      if added.contains(DECK) || main.saved(DECK).is_some() {
         disabled.insert(DECK);
      }
      let mut out = serde_json::Map::new();
      out.insert("enabled".into(), json!(enabled));
      out.insert("disabled".into(), json!(disabled));
      out.insert("settings".into(), incoming);
      if let Some(native) = source.get("native")
         && !native.is_null()
      {
         out.insert("native".into(), native.clone());
      }
      if let Some(staff) = source.get("staff").and_then(Value::as_bool) {
         out.insert("staff".into(), Value::Bool(staff));
      }
      if let Some(remote_shell) = source.get("remote_shell").and_then(Value::as_bool) {
         out.insert("remote_shell".into(), Value::Bool(remote_shell));
      }
      return save(
         &output,
         &serde_json::to_vec_pretty(&Value::Object(out)).map_err(|_| COPY)?,
      );
   }

   let mut changed = fill_plugin_settings(&mut local, incoming)?;
   let peer = Switches::read(&local)?;
   let mut all_ids: BTreeSet<&str> = BTreeSet::new();
   all_ids.extend(main.on.iter().copied());
   all_ids.extend(main.off.iter().copied());
   all_ids.extend(added.iter().copied());

   let mut enable = Vec::new();
   let mut disable = Vec::new();
   for id in all_ids {
      if !name(id) || peer.saved(id).is_some() {
         continue;
      }
      match main.incoming(id) {
         Some(true) => enable.push(Value::from(id)),
         Some(false) => disable.push(Value::from(id)),
         None => (),
      }
   }
   for (key, extra) in [("enabled", enable), ("disabled", disable)] {
      if !extra.is_empty() {
         if local.get(key).is_none() {
            local[key] = json!([]);
         }
         local[key].as_array_mut().ok_or(BAD_SETTINGS)?.extend(extra);
         changed = true;
      }
   }
   if let Some(native) = source.get("native")
      && merge_native_grants(&mut local, native)
   {
      changed = true;
   }
   if let Some(staff) = source.get("staff").and_then(Value::as_bool)
      && local.get("staff").is_none()
   {
      local["staff"] = Value::Bool(staff);
      changed = true;
   }
   if let Some(remote_shell) = source.get("remote_shell").and_then(Value::as_bool)
      && local.get("remote_shell").is_none()
   {
      local["remote_shell"] = Value::Bool(remote_shell);
      changed = true;
   }
   if !changed {
      return Ok(());
   }
   let after = serde_json::to_vec_pretty(&local).map_err(|_| COPY)?;
   update_seed_file(&output, before.as_deref().unwrap_or_default(), &after)
}

fn package_ids(packages: &Copies) -> BTreeSet<&str> {
   packages
      .iter()
      .filter_map(|(_, path)| path.file_stem()?.to_str())
      .collect()
}

fn publish_plugins(copies: Copies) -> Result<()> {
   for (mut copy, to) in copies {
      copy.save_record(&to)?;
      publish_package(&to, |output| copy.write_to(output))?;
   }
   Ok(())
}

struct PluginSettings {
   source: Value,
   local:  Value,
   before: Option<Vec<u8>>,
}

impl PluginSettings {
   fn read(source: &Path, dest: &Path) -> Result<Self> {
      let bytes = super::with_saved(source, || current(&source.join(PARTS[0])))?;
      Self::from_bytes(bytes.as_deref(), dest)
   }

   fn from_bytes(source: Option<&[u8]>, dest: &Path) -> Result<Self> {
      let before = current(&dest.join("plugins.json"))?;
      Ok(Self {
         source: object(source.unwrap_or(b"{}"))?,
         local: object(before.as_deref().unwrap_or(b"{}"))?,
         before,
      })
   }
}

struct Switches<'a> {
   on:  BTreeSet<&'a str>,
   off: BTreeSet<&'a str>,
}

impl<'a> Switches<'a> {
   fn read(settings: &'a Value) -> Result<Self> {
      Ok(Self {
         on:  choices(settings, "enabled")?,
         off: choices(settings, "disabled")?,
      })
   }

   fn saved(&self, id: &str) -> Option<bool> {
      if self.off.contains(id) {
         Some(false)
      } else {
         self.on.contains(id).then_some(true)
      }
   }

   // Only the main window owns the physical Deck unless the peer opts in.
   fn incoming(&self, id: &str) -> Option<bool> {
      if id == DECK {
         Some(false)
      } else {
         self.saved(id)
      }
   }
}

fn write_plugins(
   dest: &Path,
   added: &BTreeSet<&str>,
   missing_only: bool,
   settings: PluginSettings,
   local_defaults: &BTreeMap<String, bool>,
) -> Result<()> {
   let PluginSettings {
      source,
      mut local,
      before,
   } = settings;
   let output = dest.join("plugins.json");
   let main = Switches::read(&source)?;
   let mut display = plugin_settings(&source);
   if missing_only {
      display
         .as_object_mut()
         .ok_or(BAD_SETTINGS)?
         .retain(|id, _| added.contains(id.as_str()));
   }
   if !missing_only && before.is_none() {
      let enabled: Vec<_> = main
         .on
         .iter()
         .copied()
         .filter(|&id| added.contains(id) && main.incoming(id) == Some(true))
         .collect();
      let mut disabled: BTreeSet<_> = main.off.iter().copied().filter(|id| name(id)).collect();
      if added.contains(DECK) {
         disabled.insert(DECK);
      }
      let filtered = json!({"enabled":enabled,"disabled":disabled,"settings":display});
      return save(
         &output,
         &serde_json::to_vec_pretty(&filtered).map_err(|_| COPY)?,
      );
   }
   if added.is_empty() && display.as_object().is_some_and(serde_json::Map::is_empty) {
      return Ok(());
   }
   let mut changed = fill_plugin_settings(&mut local, display)?;
   if !added.is_empty() {
      let peer = Switches::read(&local)?;
      let mut enable = Vec::new();
      let mut disable = Vec::new();
      for &id in added {
         if peer.saved(id).is_some() {
            continue;
         }
         // An unset choice follows the same catalogue file's default. Pausing a
         // plugin for one launch must never persist an Off switch on the copy.
         match main
            .incoming(id)
            .or_else(|| local_defaults.get(id).copied())
         {
            Some(true) => enable.push(Value::from(id)),
            Some(false) => disable.push(Value::from(id)),
            None => (),
         }
      }
      for (key, extra) in [("enabled", enable), ("disabled", disable)] {
         if !extra.is_empty() {
            if local.get(key).is_none() {
               local[key] = json!([]);
            }
            local[key].as_array_mut().ok_or(BAD_SETTINGS)?.extend(extra);
            changed = true;
         }
      }
   }
   if !changed {
      return Ok(());
   }
   let after = serde_json::to_vec_pretty(&local).map_err(|_| COPY)?;
   before.as_deref().map_or_else(
      || save(&output, &after),
      |before| update_seed_file(&output, before, &after),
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

fn account_button_key(line: &str) -> Option<&str> {
   let (key, _) = line.split_once('=')?;
   let key = key.trim();
   matches!(key, "above" | "chevrons" | "order" | "inline").then_some(key)
}

fn buttons(source: &[u8], local: &[u8], fill_missing: bool) -> Result<Vec<u8>> {
   let source = std::str::from_utf8(source).map_err(|_| BAD_SETTINGS)?;
   let local = std::str::from_utf8(local).map_err(|_| BAD_SETTINGS)?;
   let mut existing = BTreeSet::new();
   let mut updated = if fill_missing {
      existing.extend(local.lines().filter_map(account_button_key));
      local.to_owned()
   } else {
      // A recognised local key can shadow an incoming setting even when
      // its value is invalid. Keep the other lines byte for byte.
      local
         .split_inclusive('\n')
         .filter(|line| account_button_key(line).is_none())
         .collect()
   };
   for line in source.lines().filter(|line| allowed_line(true, line)) {
      if account_button_key(line).is_some_and(|key| !existing.insert(key)) {
         continue;
      }
      if !updated.is_empty() && !updated.ends_with('\n') {
         updated.push('\n');
      }
      updated.push_str(line);
      updated.push('\n');
   }
   Ok(updated.into_bytes())
}

/// The manual command never installs code, enables plugins, or copies
/// account-specific settings. It can safely be repeated after a layout edit.
// Exports can be sparse. Keep all options the user did not export, including
// controls from newer versions and locally chosen enablement.
pub(super) fn import_panel(
   dest: &Path,
   incoming: &serde_json::Map<String, Value>,
   source: &Value,
) -> Result<()> {
   let path = dest.join("plugins.json");
   let before = current(&path)?;
   let mut local = object(before.as_deref().unwrap_or(b"{}"))?;
   let settings = local
      .as_object_mut()
      .ok_or(BAD_SETTINGS)?
      .entry("settings")
      .or_insert_with(|| json!({}))
      .as_object_mut()
      .ok_or(BAD_SETTINGS)?;
   let mut changed = false;
   for (plugin, choices) in incoming {
      let local_choices = settings
         .entry(plugin)
         .or_insert_with(|| json!({}))
         .as_object_mut()
         .ok_or(BAD_SETTINGS)?;
      let mut merged = local_choices.clone();
      if plugin == "hc-panel-layout" {
         // A sparse export edits named buttons only. Preserve the user's
         // remaining overrides, including those for other plugins.
         super::testcord::apply_buttons(source, &mut merged);
      }
      for (key, value) in choices.as_object().ok_or(BAD_SETTINGS)? {
         if plugin != "hc-panel-layout"
            || !matches!(
               key.as_str(),
               "buttonOrder"
                  | "hiddenButtons"
                  | "colorfulButtons"
                  | "buttonActiveColors"
                  | "buttonInactiveColors"
                  | "buttonShortcuts"
            )
         {
            merged.insert(key.clone(), value.clone());
         }
      }
      if *local_choices != merged {
         *local_choices = merged;
         changed = true;
      }
   }
   if !changed {
      return Ok(());
   }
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
   let panel = super::with_saved(&home, || {
      Ok([current(&home.join(PARTS[0]))?, current(&home.join(PARTS[1]))?])
   })?;
   recover(dest)?;
   let mut changes = Vec::new();
   let mut flags = [0u8; 2];
   for (i, name) in PARTS.into_iter().enumerate() {
      let path = dest.join(name);
      let default: &[u8] = if i == 0 { b"{}" } else { b"" };
      let source = &panel[i];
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
         buttons(source, before, false)?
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

struct DisplaySettings {
   plugins:      Option<Vec<u8>>,
   buttons:      Option<Vec<u8>>,
   theme:        Option<Vec<u8>>,
   window:       Option<Vec<u8>>,
   launcher:     Option<Vec<u8>>,
   native_json:  Option<Vec<u8>>,
   stereo_conf:  Option<Vec<u8>>,
   stereo_media: Option<Vec<u8>>,
}

impl DisplaySettings {
   fn read(home: &Path) -> Result<Self> {
      super::with_saved(home, || {
         Ok(Self {
            plugins:      current(&home.join(PARTS[0]))?,
            buttons:      current(&home.join(PARTS[1]))?,
            theme:        current(&home.join("themes.json"))?,
            window:       current(&home.join("window.conf"))?,
            launcher:     current(&home.join("launcher.conf"))?,
            native_json:  current(&home.join("native.json"))?,
            stereo_conf:  current(&home.join("stereo.conf"))?,
            stereo_media: current(&home.join("stereo-media.txt"))?,
         })
      })
   }
}

fn launcher_line_allowed(line: &str) -> bool {
   if line.len() > 4096 || line.contains(|c: char| c.is_control() && c != '\t') {
      return false;
   }
   let trimmed = line.trim();
   if trimmed.is_empty() || trimmed.starts_with('#') {
      return false;
   }
   let Some((key, _)) = trimmed.split_once('=') else {
      return false;
   };
   let key = key.trim();
   !key.is_empty() && !key.eq_ignore_ascii_case("debug_shell")
}

fn merge_key_value_lines(
   source: &[u8],
   local: &[u8],
   allow: impl Fn(&str) -> bool,
) -> Result<Vec<u8>> {
   let source = std::str::from_utf8(source).map_err(|_| BAD_SETTINGS)?;
   let local = std::str::from_utf8(local).map_err(|_| BAD_SETTINGS)?;
   let mut existing: BTreeSet<String> = local
      .lines()
      .filter_map(|line| {
         let (key, _) = line.trim().split_once('=')?;
         Some(key.trim().to_ascii_lowercase())
      })
      .collect();
   let mut updated = local.to_owned();
   for line in source.lines().filter(|line| allow(line)) {
      let Some((key, _)) = line.trim().split_once('=') else {
         continue;
      };
      if !existing.insert(key.trim().to_ascii_lowercase()) {
         continue;
      }
      if !updated.is_empty() && !updated.ends_with('\n') {
         updated.push('\n');
      }
      updated.push_str(line);
      updated.push('\n');
   }
   Ok(updated.into_bytes())
}

fn seed_themes_json(input: &[u8], dest: &Path) -> Result<()> {
   let src = object(input)?;
   let incoming = theme_settings(&src, dest)?;
   let Some(incoming_obj) = incoming.as_object() else {
      return Ok(());
   };
   if incoming_obj.is_empty() {
      return Ok(());
   }
   let path = dest.join("themes.json");
   let before = current(&path)?;
   let Some(before_bytes) = before else {
      return save(
         &path,
         &serde_json::to_vec_pretty(&incoming).map_err(|_| COPY)?,
      );
   };
   let mut local = object(&before_bytes)?;
   let Some(local_obj) = local.as_object_mut() else {
      return Ok(());
   };
   let mut changed = false;
   for (key, value) in incoming_obj {
      if key == "settings" {
         if let Some(src_settings) = value.as_object() {
            let dest_settings = local_obj
               .entry("settings")
               .or_insert_with(|| json!({}))
               .as_object_mut();
            if let Some(dest_settings) = dest_settings {
               for (theme_name, theme_vals) in src_settings {
                  if let Entry::Vacant(slot) = dest_settings.entry(theme_name.clone()) {
                     slot.insert(theme_vals.clone());
                     changed = true;
                  }
               }
            }
         }
         continue;
      }
      if let Entry::Vacant(slot) = local_obj.entry(key.clone()) {
         slot.insert(value.clone());
         changed = true;
      }
   }
   if !changed {
      return Ok(());
   }
   let after = serde_json::to_vec_pretty(&local).map_err(|_| COPY)?;
   update_seed_file(&path, &before_bytes, &after)
}

fn seed_conf_file(
   incoming: &[u8],
   dest: &Path,
   name: &str,
   allow: impl Fn(&str) -> bool,
) -> Result<()> {
   let path = dest.join(name);
   let before = current(&path)?;
   let local = before.as_deref().unwrap_or_default();
   let after = merge_key_value_lines(incoming, local, allow)?;
   if after == local {
      return Ok(());
   }
   if before.is_none() && after.is_empty() {
      return Ok(());
   }
   if before.is_some() {
      update_seed_file(&path, local, &after)
   } else {
      save(&path, &after)
   }
}

fn copy_preferences(source: &DisplaySettings, dest: &Path) -> Result<()> {
   if let Some(input) = &source.theme {
      seed_themes_json(input, dest)?;
   }
   if let Some(incoming) = &source.buttons {
      seed_buttons(incoming, dest)?;
   }
   if let Some(input) = &source.window {
      seed_conf_file(input, dest, "window.conf", |line| allowed_line(false, line))?;
   }
   if let Some(input) = &source.launcher {
      seed_conf_file(input, dest, "launcher.conf", launcher_line_allowed)?;
   }
   if let Some(input) = &source.native_json {
      save(&dest.join("native.json"), input)?;
   }
   if let Some(input) = &source.stereo_conf {
      save(&dest.join("stereo.conf"), input)?;
   }
   if let Some(input) = &source.stereo_media {
      save(&dest.join("stereo-media.txt"), input)?;
   }
   Ok(())
}

fn seed_buttons(incoming: &[u8], dest: &Path) -> Result<()> {
   let path = dest.join(PARTS[1]);
   let before = current(&path)?;
   let local = before.as_deref().unwrap_or_default();
   let after = buttons(incoming, local, true)?;
   if after == local {
      return Ok(());
   }
   if before.is_some() {
      update_seed_file(&path, local, &after)
   } else {
      save(&path, &after)
   }
}

fn allow_native_or_icon_file(file_name: &str) -> bool {
   !is_backup_or_temp(file_name)
      && !Path::new(file_name)
         .extension()
         .and_then(|e| e.to_str())
         .is_some_and(|e| e.eq_ignore_ascii_case("log"))
}

fn sync_from_home(home: &Path, dest: &Path) -> Result<(usize, usize)> {
   let display = DisplaySettings::read(home)?;
   let settings = PluginSettings::from_bytes(display.plugins.as_deref(), dest)?;
   // Validate plugin switch schemas up front before copying any files.
   Switches::read(&settings.source)?;
   Switches::read(&settings.local)?;
   let mut catalogues = super::sources::Catalogues::read(home)?;
   let userplugins_copied = copy_tree_missing(
      &home.join("userplugins"),
      &dest.join("userplugins"),
      |file_name| !is_backup_or_temp(file_name),
   )?;
   let (plugins, catalogue_ids) = all_plugins(home, dest, &mut catalogues)?;
   let themes = pending(home, dest, "themes", |_| true)?;
   let pending_ids = package_ids(&plugins);
   let cat_refs: BTreeSet<&str> = catalogue_ids.iter().map(String::as_str).collect();
   catalogues.prepare(dest, &cat_refs)?;
   let _theme_dirs = (
      crate::directory_guard(&home.join("themes")).map_err(|_| COPY)?,
      crate::directory_guard(&dest.join("themes"))
         .map_err(|_| COPY)?
         .ok_or(COPY)?,
   );
   let themes_copied = themes.len();
   for (from, to) in themes {
      let mut input = crate::file_guard(&from).map_err(|_| COPY)?.ok_or(COPY)?;
      let before = input.metadata().map_err(|_| COPY)?;
      publish_package(&to, |out| {
         let written = io::copy(&mut input, out)?;
         if written == 0
            || written != before.len()
            || before.modified()? != input.metadata()?.modified()?
         {
            return Err(io::Error::other("Theme changed during copy"));
         }
         Ok(())
      })?;
   }
   copy_tree_missing(
      &home.join("native"),
      &dest.join("native"),
      allow_native_or_icon_file,
   )?;
   copy_tree_missing(
      &home.join("icons"),
      &dest.join("icons"),
      allow_native_or_icon_file,
   )?;
   copy_preferences(&display, dest)?;
   write_full_plugins(dest, &pending_ids, settings)?;
   let plugins_copied = plugins.len() + userplugins_copied;
   publish_plugins(plugins)?;
   Ok((plugins_copied, themes_copied))
}

pub(super) fn seed(original: &Path, dest: &Path) -> Result<()> {
   let marker = dest.join(SEEDED);
   // Missing choices after an earlier seed can be deliberate resets.
   if plain(&marker, false)? {
      return Ok(());
   }
   for name in [crate::DATA, crate::LEGACY_DATA] {
      plain(&original.join(name), true)?;
   }
   let home = crate::data_dir(original);
   if !plain(&home, true)? {
      // An empty main profile is still a completed first launch. Later
      // additions must go through Copy from main, never a silent re-seed.
      return save(&marker, b"1\n");
   }
   sync_from_home(&home, dest)?;
   save(&marker, b"1\n")
}

// The Windows publish helper fails if a destination appeared while staging.
// An interruption leaves only a non-loadable staging file to discard on retry.
fn publish_package(to: &Path, write: impl FnOnce(&mut File) -> io::Result<()>) -> Result<()> {
   let staging = to.with_added_extension("package-copy-next");
   let had_staging = crate::file_guard(&staging).map_err(|_| COPY)?.is_some();
   if had_staging {
      fs::remove_file(&staging).map_err(|_| COPY)?;
   }
   let mut file = File::create_new(&staging).map_err(|_| COPY)?;
   write(&mut file).map_err(|_| COPY)?;
   file.sync_all().map_err(|_| COPY)?;
   drop(file);
   crate::publish_new(&staging, to).map_err(|_| COPY)
}

/// Sync missing plugins, userplugins, themes, native modules, icons, and
/// settings from the main client to a closed peer profile. Returns
/// `(plugins_added, themes_added)`.
pub(super) fn copy_missing_packages(original: &Path, dest: &Path) -> Result<(usize, usize)> {
   let _original = crate::directory_guard(original)
      .map_err(|_| COPY)?
      .ok_or(COPY)?;
   let _dest = crate::directory_guard(dest)
      .map_err(|_| COPY)?
      .ok_or(COPY)?;
   for name in [crate::DATA, crate::LEGACY_DATA] {
      plain(&original.join(name), true)?;
   }
   let home = crate::data_dir(original);
   let Some(_home) = crate::directory_guard(&home).map_err(|_| COPY)? else {
      return Ok((0, 0));
   };
   super::require_saved(&home)?;
   sync_from_home(&home, dest)
}

#[cfg(test)]
mod tests {
   use super::*;
   use crate::second_client::{
      prepare,
      tests::Fixture,
   };

   const OFFICIAL: &str =
      "https://raw.githubusercontent.com/DavidHiFi/HaloCord-Discord-Phoenix/catalog/index.json";

   fn late_packages(fixture: &Fixture) -> (PathBuf, PathBuf, PathBuf) {
      let original = fixture.0.join("DiscordPhoenix");
      let source = original.join(crate::DATA);
      let peer = fixture.0.join("package-copy-peer");
      fs::create_dir_all(source.join("plugins")).unwrap();
      fs::create_dir(&peer).unwrap();
      seed(&original, &peer).unwrap();
      fs::create_dir(source.join("themes")).unwrap();
      fs::write(source.join("repos.json"), json!([OFFICIAL]).to_string()).unwrap();
      (original, source, peer)
   }

   fn add_receipt(package: &Path, repo: Option<&str>) {
      let bytes = fs::read(package).unwrap();
      fs::write(
         crate::plugin_receipt::path(package),
         crate::plugin_receipt::record(package, repo, &bytes).unwrap(),
      )
      .unwrap();
   }

   fn late_source_plugins(source: &Path) {
      let third_party = "https://example.invalid/catalog.json";
      let unregistered =
         "https://raw.githubusercontent.com/DavidHiFi/HaloCord-Sunbird/catalog/index.json";
      fs::write(
         source.join("plugin-sources.json"),
         json!({
            "hc-panel-layout": OFFICIAL,
            "hc-fake-voice": OFFICIAL,
            "hc-deck": OFFICIAL,
            "peer-off": OFFICIAL,
            "local-folder": OFFICIAL,
            "third-party": third_party,
            "unregistered": unregistered
         })
         .to_string(),
      )
      .unwrap();
      fs::write(
         source.join("repos.json"),
         json!([OFFICIAL, third_party]).to_string(),
      )
      .unwrap();
      for id in [
         "hc-panel-layout",
         "hc-fake-voice",
         "hc-deck",
         "peer-off",
         "hc-halo-clips",
         "third-party",
         "unregistered",
      ] {
         fs::write(source.join(format!("plugins/{id}.wasm")), b"package").unwrap();
         add_receipt(&source.join(format!("plugins/{id}.wasm")), Some(OFFICIAL));
      }
      fs::create_dir(source.join("userplugins")).unwrap();
      fs::write(source.join("userplugins/local-folder.js"), b"local plugin").unwrap();
      fs::create_dir(source.join("storage")).unwrap();
      fs::write(source.join("storage/deck.json"), b"private actions").unwrap();
      for file in [
         "native.json",
         "session.json",
         "window.conf",
         "account-buttons.conf",
      ] {
         fs::write(source.join(file), b"private or unrelated").unwrap();
      }
   }

   fn late_button_choices(source: &Path, peer: &Path) {
      fs::write(
         source.join("plugins.json"),
         json!({
            "enabled": ["hc-panel-layout", "hc-deck", "peer-off", "hc-halo-clips"],
            "disabled": ["hc-fake-voice"],
            "settings": {
               "hc-panel-layout": {"iconSize": 24, "buttonGap": 8, "credential": "private"},
               "hc-fake-voice": {"muteButton": true},
               "hc-halo-clips": {"showClip": true},
               "hc-deck": {"actions": ["private"]}
            },
            "native": ["hc-panel-layout"],
            "js_debug": true
         })
         .to_string(),
      )
      .unwrap();
      fs::write(
         peer.join("plugins.json"),
         json!({
            "enabled": ["hc-fake-voice"],
            "disabled": ["peer-off"],
            "settings": {"hc-panel-layout": {"iconSize": 18}, "local": {"saved": true}}
         })
         .to_string(),
      )
      .unwrap();
   }

   #[test]
   #[allow(clippy::too_many_lines)]
   fn missing_packages_sync_all_plugins_themes_and_configs_keeping_peer_choices() {
      let f = Fixture::new();
      let (original, source, peer) = late_packages(&f);
      late_source_plugins(&source);
      fs::write(peer.join("plugins/hc-fake-voice.js"), b"keep peer plugin").unwrap();
      let theme = "MochaCord.theme.css";
      let css = ":root { --accent: #cba6f7; }";
      let existing_theme = "Existing.theme.css";
      let edited_theme = "Edited.theme.css";
      fs::write(source.join("themes").join(theme), css).unwrap();
      fs::write(source.join("themes").join(existing_theme), b"main existing").unwrap();
      fs::write(source.join("themes").join(edited_theme), b"edited").unwrap();
      fs::write(source.join("themes/custom.theme.css"), b"custom import").unwrap();
      fs::write(source.join("themes/custom.theme.css.bak-1"), b"backup").unwrap();
      fs::write(peer.join("themes").join(existing_theme), b"keep peer theme").unwrap();
      fs::write(
         source.join("themes.json"),
         json!({"active":theme,"quick_css":"main","params":{"blur":8}}).to_string(),
      )
      .unwrap();
      let peer_theme =
         json!({"active":existing_theme,"quick_css":"peer","quick_css_on":false}).to_string();
      fs::write(peer.join("themes.json"), &peer_theme).unwrap();
      let peer_repos = json!([]).to_string();
      fs::write(peer.join("repos.json"), &peer_repos).unwrap();

      late_button_choices(&source, &peer);

      // 6 plugins (all except hc-fake-voice which peer already has as .js) + 1 userplugin = 7,
      // 3 themes (theme, edited_theme, custom.theme.css; existing_theme kept, .bak-1 skipped).
      assert_eq!(copy_missing_packages(&original, &peer), Ok((7, 3)));
      let installed = current(&peer.join("plugins.json")).unwrap().unwrap();
      assert_eq!(
         object(&installed).unwrap(),
         json!({
            "enabled": ["hc-fake-voice", "hc-halo-clips", "hc-panel-layout"],
            "disabled": ["peer-off", "hc-deck"],
            "native": ["hc-panel-layout"],
            "settings": {
               "hc-panel-layout": {"iconSize": 18, "buttonGap": 8},
               "hc-fake-voice": {"muteButton": true},
               "hc-halo-clips": {"showClip": true},
               "hc-deck": {"actions": ["private"]},
               "local": {"saved": true}
            }
         })
      );
      for id in [
         "hc-panel-layout",
         "hc-deck",
         "peer-off",
         "hc-halo-clips",
         "third-party",
         "unregistered",
      ] {
         assert_eq!(
            fs::read(peer.join(format!("plugins/{id}.wasm"))).unwrap(),
            b"package"
         );
      }
      assert!(!peer.join("plugins/hc-fake-voice.wasm").exists());
      assert_eq!(
         fs::read(peer.join("plugins/hc-fake-voice.js")).unwrap(),
         b"keep peer plugin"
      );
      assert_eq!(
         fs::read(peer.join("userplugins/local-folder.js")).unwrap(),
         b"local plugin"
      );
      assert_eq!(
         fs::read(peer.join("native.json")).unwrap(),
         b"private or unrelated"
      );
      for file in ["session.json", "storage"] {
         assert!(!peer.join(file).exists(), "{file}");
      }
      assert_eq!(
         fs::read(peer.join("themes").join(theme)).unwrap(),
         css.as_bytes()
      );
      assert_eq!(
         fs::read(peer.join("themes").join(existing_theme)).unwrap(),
         b"keep peer theme"
      );
      assert_eq!(
         fs::read(peer.join("themes").join(edited_theme)).unwrap(),
         b"edited"
      );
      assert_eq!(
         fs::read(peer.join("themes/custom.theme.css")).unwrap(),
         b"custom import"
      );
      assert!(!peer.join("themes/custom.theme.css.bak-1").exists());
      let merged_theme = object(&fs::read(peer.join("themes.json")).unwrap()).unwrap();
      assert_eq!(merged_theme["active"], existing_theme);
      assert_eq!(merged_theme["quick_css"], "peer");
      assert_eq!(merged_theme["quick_css_on"], false);
      assert_eq!(merged_theme["params"], json!({"blur": 8}));
      assert_eq!(
         fs::read_to_string(peer.join("repos.json")).unwrap(),
         peer_repos
      );
      let bindings = current(&peer.join("plugin-sources.json")).unwrap().unwrap();
      assert_eq!(
         object(&bindings).unwrap(),
         json!({
            "hc-panel-layout": OFFICIAL, "hc-deck": OFFICIAL, "peer-off": OFFICIAL
         })
      );

      assert_eq!(copy_missing_packages(&original, &peer), Ok((0, 0)));
      assert_eq!(fs::read(peer.join("plugins.json")).unwrap(), installed);
      fs::remove_file(peer.join("plugins/hc-panel-layout.wasm")).unwrap();
      fs::remove_file(peer.join("themes").join(theme)).unwrap();
      seed(&original, &peer).unwrap();
      assert!(!peer.join("plugins/hc-panel-layout.wasm").exists());
      assert!(!peer.join("themes").join(theme).exists());
   }

   #[test]
   fn reviewed_files_use_saved_switches_then_the_reviewed_bytes() {
      fn defaults(_: &str, bytes: &[u8]) -> Option<bool> {
         match bytes {
            b"default on" => Some(true),
            b"default off" => Some(false),
            b"unrecognised" => None,
            _ => panic!("explicit settings do not need metadata"),
         }
      }
      let f = Fixture::new();
      let (original, source, peer) = late_packages(&f);
      for (name, contents) in [
         ("a.js", "default on"),
         ("b.wasm", "default off"),
         ("c.js", "unrecognised"),
         ("paused.wasm", "not inspected"),
         ("stopped.js", "not inspected"),
         ("hc-deck.js", "not inspected"),
      ] {
         fs::write(source.join("plugins").join(name), contents).unwrap();
      }
      fs::write(
         source.join("plugins.json"),
         br#"{"enabled":["paused","stopped"],"disabled":["stopped"]}"#,
      )
      .unwrap();
      fs::write(peer.join("plugins.json"), br#"{"enabled":["hc-deck"]}"#).unwrap();
      let plan = local_plugins::review(&original, &peer, 7, defaults).unwrap();
      assert_eq!(plan.files().collect::<Vec<_>>(), [
         ("a.js", true),
         ("b.wasm", false),
         ("c.js", false),
         ("hc-deck.js", true),
         ("paused.wasm", true),
         ("stopped.js", false),
      ]);
      assert_eq!(
         local_plugins::apply(&original, &peer, &plan, defaults),
         Ok(6)
      );
      let config = object(&fs::read(peer.join("plugins.json")).unwrap()).unwrap();
      assert_eq!(config["enabled"], json!(["hc-deck", "a", "paused"]));
      assert_eq!(config["disabled"], json!(["b", "c", "stopped"]));
      assert_eq!(fs::read(peer.join("plugins/a.js")).unwrap(), b"default on");
   }

   #[test]
   fn local_review_rechecks_bytes_choices_and_target_before_copy() {
      let f = Fixture::new();
      let (original, source, peer) = late_packages(&f);
      for name in [
         "hc-panel-layout.wasm",
         "hc-deck.js",
         "paused.js",
         "same.js",
         "foreign.js",
         "site.js",
      ] {
         fs::write(source.join("plugins").join(name), b"initial").unwrap();
      }
      add_receipt(&source.join("plugins/site.js"), None);
      fs::write(
         source.join("plugin-sources.json"),
         br#"{"foreign":"private"}"#,
      )
      .unwrap();
      fs::write(
         source.join("plugins.json"),
         br#"{"enabled":["hc-panel-layout","paused","hc-deck"],"settings":{"other":{"session":"ignore"}}}"#,
      )
      .unwrap();
      fs::write(peer.join("plugins.json"), br#"{"disabled":["paused"]}"#).unwrap();
      fs::create_dir_all(peer.join("userplugins/same")).unwrap();
      let review = || local_plugins::review(&original, &peer, 23, |_, _| None).unwrap();
      let plan = review();
      assert_eq!(plan.number(), 23);
      assert_eq!(plan.files().collect::<Vec<_>>(), [
         ("hc-deck.js", false),
         ("hc-panel-layout.wasm", true),
         ("paused.js", false)
      ]);
      let apply = || local_plugins::apply(&original, &peer, &plan, |_, _| None);
      let panel = source.join("plugins/hc-panel-layout.wasm");
      fs::write(&panel, b"changed").unwrap();
      assert!(apply().is_err());
      fs::write(&panel, b"initial").unwrap();
      let saved = fs::read(source.join("plugins.json")).unwrap();
      fs::write(source.join("plugins.json"), b"{}").unwrap();
      assert!(apply().is_err());
      fs::write(source.join("plugins.json"), saved).unwrap();
      assert!(!peer.join("plugin-sources.json").exists());
      assert!(!peer.join("plugins/hc-deck.js").exists());
      assert_eq!(apply(), Ok(3));
      assert!(apply().is_err());
      assert_eq!(review().files().len(), 0);
      let choices = object(&fs::read(peer.join("plugins.json")).unwrap()).unwrap();
      assert_eq!(choices["enabled"], json!(["hc-panel-layout"]));
      assert_eq!(choices["disabled"], json!(["paused", "hc-deck"]));
      assert!(choices["settings"]["other"].is_null());
      assert_eq!(
         fs::read(peer.join("plugins/hc-panel-layout.wasm")).unwrap(),
         b"initial"
      );
      assert!(!peer.join("plugins/hc-panel-layout.wasm.catalogue").exists());
      assert_eq!(
         object(&fs::read(peer.join("plugin-sources.json")).unwrap()).unwrap()["hc-panel-layout"],
         ""
      );
      assert!(!peer.join("plugins/foreign.js").exists());
      assert!(!peer.join("plugins/site.js").exists());
   }

   fn mixed_packages(source: &Path, packages: &[PathBuf], modified: usize) -> BTreeSet<String> {
      let mut names = BTreeSet::new();
      for (index, package) in packages.iter().enumerate() {
         let target = source.join("plugins").join(package.file_name().unwrap());
         if index < modified {
            fs::write(target, b"test-only locally edited version").unwrap();
         } else {
            fs::copy(package, target).unwrap();
         }
         let name = package.file_stem().unwrap().to_str().unwrap();
         assert!(names.insert(name.to_owned()));
      }
      for i in 0..120 {
         let name = format!("local-sample-{i}");
         fs::write(
            source.join("plugins").join(format!("{name}.js")),
            b"// local fixture",
         )
         .unwrap();
         assert!(names.insert(name));
      }
      names
   }

   #[test]
   #[ignore = "scripts/generate_legacy_catalogue.py --check --exercise-copy provides the released \
               packages"]
   fn copy_full_published_catalogue() {
      let path = PathBuf::from(std::env::var_os("HALOCORD_TEST_CATALOGUE").unwrap());
      let mut packages: Vec<_> = fs::read_dir(path)
         .unwrap()
         .map(|entry| entry.unwrap().path())
         .collect();
      packages.sort();
      assert!(packages.len() > 400);
      for modified in [0, 95] {
         let f = Fixture::new();
         let (original, source, peer) = late_packages(&f);
         let names = mixed_packages(&source, &packages, modified);
         let saved_on = names
            .iter()
            .filter(|v| v.as_str() != DECK)
            .step_by(3)
            .cloned()
            .collect::<BTreeSet<_>>();
         let saved_off: Vec<_> = names.difference(&saved_on).collect();
         fs::write(
            source.join("plugins.json"),
            json!({"enabled":saved_on, "disabled":saved_off}).to_string(),
         )
         .unwrap();
         let start = std::time::Instant::now();
         let verified = packages.len() - modified;
         // Model an interruption after writing the peer's source map but
         // before publishing a legacy file. The original has no sidecars.
         let first = packages[modified].file_stem().unwrap().to_str().unwrap();
         fs::write(
            peer.join("plugin-sources.json"),
            json!({(first): OFFICIAL}).to_string(),
         )
         .unwrap();
         assert_eq!(copy_missing_packages(&original, &peer), Ok((verified, 0)));
         let auto = start.elapsed();
         let start = std::time::Instant::now();
         let plan = local_plugins::review(&original, &peer, 2, |_, _| None).unwrap();
         assert_eq!(plan.files().len(), 120 + modified);
         assert_eq!(
            local_plugins::apply(&original, &peer, &plan, |_, _| None),
            Ok(120 + modified)
         );
         let manual = start.elapsed();
         let start = std::time::Instant::now();
         assert_eq!(copy_missing_packages(&original, &peer), Ok((0, 0)));
         assert_eq!(
            local_plugins::review(&original, &peer, 2, |_, _| None)
               .unwrap()
               .files()
               .len(),
            0
         );
         let retry = start.elapsed();
         let choices_json = object(&fs::read(peer.join("plugins.json")).unwrap()).unwrap();
         let enabled = choices(&choices_json, "enabled").unwrap();
         let disabled = choices(&choices_json, "disabled").unwrap();
         let bindings: BTreeMap<String, String> =
            serde_json::from_slice(&fs::read(peer.join("plugin-sources.json")).unwrap()).unwrap();
         assert_eq!(bindings.len(), names.len());
         assert_eq!(
            bindings.values().filter(|url| !url.is_empty()).count(),
            verified
         );
         for name in &names {
            assert_eq!(
               enabled.contains(name.as_str()),
               saved_on.contains(name),
               "{name}"
            );
            assert_eq!(
               disabled.contains(name.as_str()),
               !saved_on.contains(name),
               "{name}"
            );
         }
         for item in fs::read_dir(source.join("plugins")).unwrap() {
            let file = item.unwrap();
            assert_eq!(
               fs::read(file.path()).unwrap(),
               fs::read(peer.join("plugins").join(file.file_name())).unwrap()
            );
         }
         eprintln!(
            "{} plugins, {verified} verified, {modified} changed. Auto {auto:?}, review + apply \
             {manual:?}, retry {retry:?}",
            names.len()
         );
      }
   }

   #[test]
   fn mixed_plugin_formats_prefer_wasm_and_inherit_unset_switches() {
      let f = Fixture::new();
      let (original, source, peer) = late_packages(&f);
      for name in ["same.js", "same.wasm", "other.js", "stale.js", "stale.wasm"] {
         let file = source.join("plugins").join(name);
         fs::write(&file, name).unwrap();
         if name != "stale.wasm" {
            add_receipt(&file, None);
         }
      }
      fs::write(source.join("plugins.json"), br#"{"enabled":["same"]}"#).unwrap();
      assert_eq!(copy_missing_packages(&original, &peer), Ok((3, 0)));
      assert!(!peer.join("plugins/same.js").exists());
      assert!(!peer.join("plugins/stale.js").exists());
      assert!(peer.join("plugins/same.wasm").exists());
      assert!(peer.join("plugins/stale.wasm").exists());
      assert!(!peer.join("plugins/stale.wasm.catalogue").exists());
      assert!(peer.join("plugins/other.js").is_file());
      let choices = object(&fs::read(peer.join("plugins.json")).unwrap()).unwrap();
      assert_eq!(choices["enabled"], json!(["same"]));
      let switches = Switches::read(&choices).unwrap();
      assert!(switches.off.is_empty());
      assert_eq!(switches.saved("other"), None);
   }

   #[test]
   fn copy_respects_user_plugins_and_preserves_valid_receipts_only() {
      let f = Fixture::new();
      let (original, source, peer) = late_packages(&f);
      fs::create_dir_all(peer.join("userplugins/Tool")).unwrap();
      fs::write(peer.join("userplugins/Tool/index.wasm"), b"local").unwrap();
      fs::write(peer.join("userplugins/OTHER.wasm"), b"private").unwrap();
      for name in ["tool", "other", "site", "renamed", "changed", "missing"] {
         let plugin = source.join(format!("plugins/{name}.js"));
         fs::write(&plugin, b"original").unwrap();
         if name != "missing" {
            add_receipt(&plugin, None);
         }
      }
      fs::write(source.join("plugins/changed.js"), b"modified").unwrap();
      fs::copy(
         source.join("plugins/site.js.catalogue"),
         source.join("plugins/renamed.js.catalogue"),
      )
      .unwrap();
      assert_eq!(copy_missing_packages(&original, &peer), Ok((4, 0)));
      assert_eq!(fs::read(peer.join("plugins/site.js")).unwrap(), b"original");
      assert!(peer.join("plugins/site.js.catalogue").is_file());
      for name in ["renamed", "changed", "missing"] {
         assert!(peer.join(format!("plugins/{name}.js")).is_file());
         assert!(!peer.join(format!("plugins/{name}.js.catalogue")).exists());
      }
      for name in ["tool", "other"] {
         assert!(!peer.join(format!("plugins/{name}.js")).exists());
      }
      assert_eq!(
         fs::read(peer.join("userplugins/Tool/index.wasm")).unwrap(),
         b"local"
      );
      assert_eq!(
         fs::read(peer.join("userplugins/OTHER.wasm")).unwrap(),
         b"private"
      );
      assert!(!peer.join("plugin-sources.json").exists());
      assert_eq!(copy_missing_packages(&original, &peer), Ok((0, 0)));
   }

   #[test]
   fn retry_after_catalogue_rename_leaves_private_bindings_alone() {
      let f = Fixture::new();
      let (original, source, peer) = late_packages(&f);
      let old = crate::plugin_receipt::CATALOGUES[1];
      let private = "https://example.invalid/private";
      for name in ["moved", "mine", "third"] {
         let path = source.join(format!("plugins/{name}.wasm"));
         fs::write(&path, b"package").unwrap();
         add_receipt(&path, Some(OFFICIAL));
      }
      fs::write(
         peer.join("plugin-sources.json"),
         json!({"moved":old,"mine":private}).to_string(),
      )
      .unwrap();
      fs::write(
         source.join("plugin-sources.json"),
         json!({"moved":OFFICIAL,"mine":OFFICIAL,"third":OFFICIAL}).to_string(),
      )
      .unwrap();
      assert_eq!(copy_missing_packages(&original, &peer), Ok((3, 0)));
      let local = object(&fs::read(peer.join("plugin-sources.json")).unwrap()).unwrap();
      assert_eq!(local["moved"], OFFICIAL);
      assert_eq!(local["mine"], private);
      assert!(peer.join("plugins/mine.wasm").is_file());
      assert!(peer.join("plugins/third.wasm").is_file());
   }

   #[test]
   fn missing_packages_retry_after_partial_install_keeps_choices_and_finished_files() {
      let f = Fixture::new();
      let (original, source, peer) = late_packages(&f);
      fs::write(
         source.join("plugin-sources.json"),
         json!({"hc-panel-layout": OFFICIAL}).to_string(),
      )
      .unwrap();
      fs::write(source.join("plugins/hc-panel-layout.wasm"), b"full package").unwrap();
      add_receipt(&source.join("plugins/hc-panel-layout.wasm"), Some(OFFICIAL));
      fs::write(
         source.join("plugins.json"),
         json!({"enabled":["hc-panel-layout"], "settings":{"hc-panel-layout":{"iconSize":24}}})
            .to_string(),
      )
      .unwrap();
      let theme = "MochaCord.theme.css";
      let css = ":root { --accent: #cba6f7; }";
      fs::write(source.join("themes").join(theme), css).unwrap();
      let file = peer.join("plugins/hc-panel-layout.wasm");
      let staging = file.with_added_extension("package-copy-next");
      fs::create_dir(&staging).unwrap();

      assert_eq!(copy_missing_packages(&original, &peer), Err(COPY));
      assert!(!file.exists());
      assert_eq!(
         fs::read(peer.join("themes").join(theme)).unwrap(),
         css.as_bytes()
      );
      let before = current(&peer.join("plugins.json")).unwrap().unwrap();
      assert_eq!(
         object(&before).unwrap()["settings"]["hc-panel-layout"]["iconSize"],
         24
      );
      let choices =
         br#"{"disabled":["hc-panel-layout"],"settings":{"hc-panel-layout":{"iconSize":18}}}"#;
      fs::write(peer.join("plugins.json"), choices).unwrap();
      fs::write(
         peer.join("themes").join(theme),
         b"peer edit after interruption",
      )
      .unwrap();
      fs::remove_dir(&staging).unwrap();
      fs::write(&staging, b"incomplete write").unwrap();

      assert_eq!(copy_missing_packages(&original, &peer), Ok((1, 0)));
      assert_eq!(fs::read(&file).unwrap(), b"full package");
      assert!(!staging.exists());
      assert_eq!(fs::read(peer.join("plugins.json")).unwrap(), choices);
      assert_eq!(
         fs::read(peer.join("themes").join(theme)).unwrap(),
         b"peer edit after interruption"
      );
   }

   #[test]
   fn missing_packages_refuse_shared_files_and_never_replace_a_late_destination() {
      let f = Fixture::new();
      let (original, source, peer) = late_packages(&f);
      fs::write(
         source.join("plugin-sources.json"),
         json!({"managed": OFFICIAL}).to_string(),
      )
      .unwrap();
      let shared = f.0.join("shared");
      fs::write(&shared, b"outside package folders").unwrap();
      let main_file = source.join("plugins/managed.wasm");
      fs::hard_link(&shared, &main_file).unwrap();
      assert_eq!(copy_missing_packages(&original, &peer), Err(COPY));
      assert!(!peer.join("plugin-sources.json").exists());
      assert!(!peer.join("plugins/managed.wasm").exists());
      fs::remove_file(&main_file).unwrap();

      match std::os::windows::fs::symlink_file(&shared, &main_file) {
         Ok(()) => {
            assert_eq!(copy_missing_packages(&original, &peer), Ok((0, 0)));
            assert!(!peer.join("plugin-sources.json").exists());
            fs::remove_file(&main_file).unwrap();
         },
         // Windows runners may lack permission to create symlinks.
         Err(err) if err.raw_os_error() == Some(1314) => {},
         Err(err) => panic!("creating package symlink: {err}"),
      }

      let file = peer.join("plugins/managed.wasm");
      let staging = file.with_added_extension("package-copy-next");
      fs::hard_link(&shared, &staging).unwrap();
      assert_eq!(
         publish_package(&file, |out| io::Write::write_all(out, b"new")),
         Err(COPY)
      );
      assert!(!file.exists());
      assert_eq!(fs::read(&shared).unwrap(), b"outside package folders");
      fs::remove_file(&staging).unwrap();

      fs::write(&file, b"arrived while preparing").unwrap();
      assert_eq!(
         publish_package(&file, |out| io::Write::write_all(out, b"new")),
         Err(COPY)
      );
      assert_eq!(fs::read(&file).unwrap(), b"arrived while preparing");
   }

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
      for name in ["a", "b"] {
         add_receipt(&source.join(format!("plugins/{name}.wasm")), Some(OFFICIAL));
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
   fn empty_first_launch_never_imports_settings_on_a_later_open() {
      let f = Fixture::new();
      let home = prepare(&f.0).unwrap().data.join(crate::DATA);
      assert!(home.join(SEEDED).is_file());
      let settings = home.join("plugins.json");
      let before = br#"{"settings":{"hc-panel-layout":{"buttonGap":3}}}"#;
      fs::write(&settings, before).unwrap();
      let main = f.0.join("DiscordPhoenix/halocord");
      fs::create_dir_all(&main).unwrap();
      fs::write(
         main.join("plugins.json"),
         br#"{"settings":{"hc-panel-layout":{"iconSize":22}}}"#,
      )
      .unwrap();
      drop(prepare(&f.0).unwrap());
      assert_eq!(fs::read(settings).unwrap(), before);
   }

   #[test]
   fn first_seed_copies_all_plugins_and_carries_valid_receipts_only() {
      let f = Fixture::new();
      let root = f.0.join("DiscordPhoenix");
      let home = root.join("halocord");
      let peer = f.0.join("first-peer");
      fs::create_dir_all(home.join("plugins")).unwrap();
      fs::create_dir(&peer).unwrap();
      for name in ["trusted", "local", "edited"] {
         let file = home.join(format!("plugins/{name}.js"));
         fs::write(&file, b"catalogue").unwrap();
         if name != "local" {
            add_receipt(&file, None);
         }
      }
      fs::write(home.join("plugins/edited.js"), b"user edit").unwrap();
      fs::write(
         home.join("plugins.json"),
         br#"{"enabled":["local","edited","trusted"]}"#,
      )
      .unwrap();
      seed(&root, &peer).unwrap();
      assert_eq!(fs::read(peer.join("plugins/local.js")).unwrap(), b"catalogue");
      assert_eq!(fs::read(peer.join("plugins/edited.js")).unwrap(), b"user edit");
      assert!(!peer.join("plugins/local.js.catalogue").exists());
      assert!(!peer.join("plugins/edited.js.catalogue").exists());
      assert!(
         super::super::receipts::verified(&peer.join("plugins/trusted.js"), None)
            .unwrap()
            .is_some()
      );
      let config = object(&fs::read(peer.join("plugins.json")).unwrap()).unwrap();
      assert_eq!(
         choices(&config, "enabled").unwrap(),
         BTreeSet::from(["local", "edited", "trusted"])
      );
   }

   #[test]
   fn a_local_theme_created_during_first_copy_wins() {
      let f = Fixture::new();
      let to = f.0.join("Mocha.theme.css");
      let result = publish_package(&to, |out| {
         io::Write::write_all(out, b"main")?;
         fs::write(&to, b"my edit")
      });
      assert!(result.is_err());
      assert_eq!(fs::read(&to).unwrap(), b"my edit");
   }

   #[test]
   #[allow(clippy::too_many_lines)]
   fn seeds_full_parity_and_keeps_local_changes() {
      let f = Fixture::new();
      let source = f.0.join("DiscordPhoenix/sunbird");
      for group in ["plugins", "themes", "storage", "native", "userplugins", "icons"] {
         fs::create_dir_all(source.join(group)).unwrap();
      }
      for name in [
         "plugins/a.wasm",
         "plugins/b.js",
         "themes/Mocha.theme.css",
         "plugins/a.wasm.bak",
         "storage/voice.json",
         "native/phoenix_stereo_hook.dll",
         "native/phoenix_stereo.ini",
         "native/hook.log",
         "userplugins/c.js",
         "icons/app.ico",
      ] {
         fs::write(source.join(name), b"test").unwrap();
      }
      for file in ["plugins/a.wasm", "plugins/b.js"] {
         add_receipt(&source.join(file), None);
      }
      fs::write(source.join("native.json"), br#"{"allowed":["stereo"]}"#).unwrap();
      fs::write(source.join("stereo.conf"), b"bitrate=510\n").unwrap();
      fs::write(source.join("stereo-media.txt"), b"default\n").unwrap();
      fs::write(
         source.join("launcher.conf"),
         "patch_build_expiry=true\nhold_discord_at_pin=true\nnative_auto_allow=true\ndebug_shell=true\n",
      )
      .unwrap();
      fs::write(
         source.join("themes.json"),
         br#"{"active":"Mocha.theme.css","quick_css":".x{}","quick_css_on":true,"params":{"r":8}}"#,
      )
      .unwrap();
      fs::write(source.join("plugins.json"), br#"{"enabled":["a","b","hc-deck"],"disabled":["e"],"native":["stereo"],"staff":true,"remote_shell":true,"settings":{"hc-panel-layout":{"iconSize":22,"custom":"keep"},"hc-fake-voice":{"fakeMute":true},"other":{"password":"private","flag":true}}}"#).unwrap();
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
      for name in [
         "plugins/a.wasm",
         "plugins/b.js",
         "themes/Mocha.theme.css",
         "native/phoenix_stereo_hook.dll",
         "native/phoenix_stereo.ini",
         "userplugins/c.js",
         "icons/app.ico",
      ] {
         assert_eq!(fs::read(home.join(name)).unwrap(), b"test", "{name}");
      }
      for name in ["plugins/a.wasm.bak", "storage", "native/hook.log"] {
         assert!(!home.join(name).exists(), "{name}");
      }
      assert_eq!(fs::read(home.join("native.json")).unwrap(), br#"{"allowed":["stereo"]}"#);
      assert_eq!(fs::read(home.join("stereo.conf")).unwrap(), b"bitrate=510\n");
      assert_eq!(fs::read(home.join("stereo-media.txt")).unwrap(), b"default\n");
      let launcher = fs::read_to_string(home.join("launcher.conf")).unwrap();
      assert!(launcher.contains("patch_build_expiry=true"));
      assert!(launcher.contains("hold_discord_at_pin=true"));
      assert!(launcher.contains("native_auto_allow=true"));
      assert!(!launcher.contains("debug_shell"));
      let settings: Value =
         serde_json::from_slice(&fs::read(home.join("plugins.json")).unwrap()).unwrap();
      assert_eq!(
         settings,
         serde_json::json!({
            "enabled":["a","b"],
            "disabled":["e","hc-deck"],
            "native":["stereo"],
            "staff":true,
            "remote_shell":true,
            "settings":{
               "hc-panel-layout":{"iconSize":22,"custom":"keep"},
               "hc-fake-voice":{"fakeMute":true},
               "other":{"flag":true}
            }
         })
      );
      assert_eq!(
         fs::read_to_string(home.join("window.conf")).unwrap(),
         "glass=frosted\n"
      );
      assert_eq!(
         fs::read_to_string(home.join("account-buttons.conf")).unwrap(),
         "above=1\nchevrons=hide\n"
      );
      let theme: Value =
         serde_json::from_slice(&fs::read(home.join("themes.json")).unwrap()).unwrap();
      assert_eq!(
         theme,
         json!({"active":"Mocha.theme.css","quick_css":".x{}","quick_css_on":true,"params":{"r":8}})
      );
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
   fn sparse_shortcuts_preserve_the_other_buttons_and_both_sides_of_a_swap() {
      let f = Fixture::new();
      let path = f.0.join("plugins.json");
      let saved = "hc-random-voice=Alt+R, hc-stereo-loader=Alt+T";
      fs::write(
         &path,
         json!({"settings":{"hc-panel-layout":{"buttonShortcuts":saved}}}).to_string(),
      )
      .unwrap();
      let apply = |buttons: Value| {
         let source = json!({"dataStore":[["panel-layout-configs", buttons]]});
         if let Some(values) = super::super::testcord::supported(&source) {
            import_panel(&f.0, &values, &source).unwrap();
         }
         object(&fs::read(&path).unwrap()).unwrap()["settings"]["hc-panel-layout"]
            ["buttonShortcuts"]
            .clone()
      };
      for invalid in [
         json!({"keybind":"Alt+T"}),
         json!({"keybind":"Ctrl+C"}),
         json!({"order":1}),
      ] {
         assert_eq!(apply(json!({"Random Voice":invalid})), saved);
      }
      assert_eq!(
         apply(
            json!({"Random Voice":{"keybind":"alt+t"},"Disable Stereo Mode":{"keybind":"Alt+R"}})
         ),
         "hc-random-voice=Alt+T, hc-stereo-loader=Alt+R"
      );
      assert_eq!(
         apply(json!({"Random Voice":{"keybind":null}})),
         "hc-stereo-loader=Alt+R"
      );
      assert_eq!(apply(json!({"Stereo Mode":{"keybind":" "}})), "");
      assert_eq!(
         apply(
            json!({"Fake Screen Share":{"keybind":"shift+control+l"},"Fake Voice Menu":{"keybind":"Alt+4"}})
         ),
         "hc-fake-voice.menu=Alt+4, hc-fake-voice.stream=Ctrl+Shift+L"
      );
   }

   #[test]
   fn a_sparse_export_edits_only_the_named_buttons_and_keeps_the_backup_on_retry() {
      let f = Fixture::new();
      let path = f.0.join("plugins.json");
      let before=br#"{"settings":{"hc-panel-layout":{"hiddenButtons":"hc-fake-voice.mute, other","custom":true}}}"#;
      fs::write(&path, before).unwrap();
      let source = json!({"dataStore":[["panel-layout-configs", {"Fake Mute":{"hidden":false}}]],"settings":{"plugins":{"PanelLayout":{"iconSize":22}}}});
      let values = super::super::testcord::supported(&source).unwrap();
      for _ in 0..2 {
         import_panel(&f.0, &values, &source).unwrap();
         let saved = object(&fs::read(&path).unwrap()).unwrap();
         let layout = &saved["settings"]["hc-panel-layout"];
         assert_eq!(layout["hiddenButtons"], "other");
         assert_eq!(layout["iconSize"].as_f64(), Some(22.0));
         assert_eq!(layout["custom"], true);
         assert_eq!(
            fs::read(path.with_added_extension("bak-before-testcord")).unwrap(),
            before
         );
      }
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
         "inline=\nabove=1\norder=two,one\nprivate=hidden\n",
      )
      .unwrap();
      fs::write(source.join("plugins.json"),br#"{"enabled":["new"],"settings":{"hc-panel-layout":{"iconSize":24},"hc-fake-voice":{"muteButton":false,"fakeMute":true},"hc-mocha-look":{"radius":2}}}"#).unwrap();
      let local=br#"{"enabled":["mine"],"settings":{"hc-fake-voice":{"muteButton":true,"fakeMute":false},"other":{"foo":42}}}"#;
      fs::write(home.join("plugins.json"), local).unwrap();
      fs::write(
         home.join("account-buttons.conf"),
         "inline=../old\norder=../old\nprivate=mine\n",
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
         "private=mine\ninline=\nabove=1\norder=two,one\n"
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
         buttons(b"", b"above=1\nprivate=keep", false).unwrap(),
         b"private=keep"
      );
      assert_eq!(
         buttons(b"order=one,two,\n", b"", false).unwrap(),
         b"order=one,two,\n"
      );
      assert_eq!(buttons(b"inline=../skip,\n", b"", false).unwrap(), b"");
   }

   // Reproduce a registered client created before appearance seeding existed.
   // Running prepare first would mark the profile as already initialised.
   fn prior_profile(f: &Fixture, folder: &str) -> PathBuf {
      let (root, _reservation) = crate::second_client::profiles::claim(&f.0, Some(2)).unwrap();
      let data = root.join("Local/DiscordPhoenix");
      fs::create_dir_all(data.join(folder)).unwrap();
      data
   }

   #[test]
   fn existing_profiles_keep_choices_and_import_before_install() {
      let f = Fixture::new();
      let local = prior_profile(&f, crate::DATA).join(crate::DATA);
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
         add_receipt(&src.join(format!("plugins/{id}.js")), None);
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
         BTreeSet::from(["local-off", "master-off", "hc-deck"])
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
   fn first_seed_fills_missing_keys_in_existing_plugin_files() {
      let f = Fixture::new();
      let original = f.0.join("DiscordPhoenix");
      let source = original.join("halocord");
      fs::create_dir_all(&source).unwrap();
      let main = json!({
         "enabled": ["main"],
         "disabled": ["other"],
         "remote_shell": true,
         "native": {"main": true},
         "settings": {
            "hc-panel-layout": {"iconSize": 24, "buttonGap": 6, "buttonRadius": -1},
            "hc-fake-voice": {"muteButton": true, "fakeMute": true},
            "hc-stereo-loader": {"showStereoModeButton": true},
            "other": {"custom": "main"},
         },
      });
      fs::write(source.join(PARTS[0]), main.to_string()).unwrap();
      let partial = json!({
         "enabled": ["mine"],
         "disabled": ["main"],
         "remote_shell": false,
         "native": {"local": true},
         "settings": {
            "hc-panel-layout": {"iconSize": 18},
            "hc-fake-voice": {"muteButton": false, "fakeMute": false},
            "hc-stereo-loader": null,
            "other": {"custom": "peer"},
         },
      });
      let mut filled = partial.clone();
      filled["disabled"] = json!(["main", "other"]);
      filled["native"] = json!({"local": true, "main": true});
      filled["settings"]["hc-panel-layout"]["buttonGap"] = json!(6);
      filled["settings"]["hc-panel-layout"]["buttonRadius"] = json!(-1);
      let fresh = json!({
         "enabled": ["main"],
         "disabled": ["other"],
         "remote_shell": true,
         "native": {"main": true},
         "settings": {
            "hc-panel-layout": {"iconSize": 24, "buttonGap": 6, "buttonRadius": -1},
            "hc-fake-voice": {"muteButton": true, "fakeMute": true},
            "hc-stereo-loader": {"showStereoModeButton": true},
            "other": {"custom": "main"},
         },
      });
      for (profile, before, expected) in [("empty", json!({}), fresh), ("partial", partial, filled)]
      {
         let dest = f.0.join(profile);
         fs::create_dir(&dest).unwrap();
         let path = dest.join(PARTS[0]);
         let before = before.to_string();
         fs::write(&path, before.as_bytes()).unwrap();
         seed(&original, &dest).unwrap();
         assert_eq!(object(&fs::read(&path).unwrap()).unwrap(), expected);
         assert_eq!(
            fs::read(path.with_added_extension("bak-before-profile-import")).unwrap(),
            before.as_bytes()
         );
      }
   }

   #[test]
   fn first_seed_fills_only_missing_account_button_keys() {
      let f = Fixture::new();
      let original = f.0.join("DiscordPhoenix");
      let source = original.join("halocord");
      let dest = f.0.join("peer");
      fs::create_dir_all(&source).unwrap();
      fs::create_dir(&dest).unwrap();
      fs::write(
         source.join(PARTS[1]),
         b"above=1\ninline=one\norder=../invalid\norder=two,one\nchevrons=invalid\nprivate=main\n",
      )
      .unwrap();
      let path = dest.join(PARTS[1]);
      let before = b"above=0\r\ninline=\r\nprivate=peer";
      fs::write(&path, before).unwrap();
      seed(&original, &dest).unwrap();
      assert_eq!(
         fs::read(&path).unwrap(),
         b"above=0\r\ninline=\r\nprivate=peer\norder=two,one\n"
      );
      assert_eq!(
         fs::read(path.with_added_extension("bak-before-profile-import")).unwrap(),
         before
      );
   }

   #[test]
   fn covered_choices_and_previously_seeded_resets_need_no_write() {
      let f = Fixture::new();
      let original = f.0.join("DiscordPhoenix");
      let source = original.join("halocord");
      let dest = f.0.join("peer");
      fs::create_dir_all(&source).unwrap();
      fs::create_dir(&dest).unwrap();
      fs::write(
         source.join(PARTS[0]),
         br#"{"settings":{"hc-panel-layout":{"iconSize":24}}}"#,
      )
      .unwrap();
      fs::write(source.join(PARTS[1]), b"above=1\n").unwrap();
      let settings = dest.join(PARTS[0]);
      let buttons = dest.join(PARTS[1]);
      let local = br#"{ "settings": { "hc-panel-layout": { "iconSize": 18 } } }"#;
      fs::write(&settings, local).unwrap();
      fs::write(&buttons, b"above=0").unwrap();
      seed(&original, &dest).unwrap();
      assert_eq!(fs::read(&settings).unwrap(), local);
      assert_eq!(fs::read(&buttons).unwrap(), b"above=0");
      assert!(
         !settings
            .with_added_extension("bak-before-profile-import")
            .exists()
      );
      assert!(
         !buttons
            .with_added_extension("bak-before-profile-import")
            .exists()
      );

      fs::write(&settings, b"{}").unwrap();
      fs::remove_file(&buttons).unwrap();
      seed(&original, &dest).unwrap();
      assert_eq!(fs::read(&settings).unwrap(), b"{}");
      assert!(!buttons.exists());
   }

   #[test]
   fn bad_local_choices_leave_the_package_uninstalled() {
      let f = Fixture::new();
      let local = prior_profile(&f, crate::DATA).join(crate::DATA);
      let src = f.0.join("DiscordPhoenix/halocord/plugins");
      fs::create_dir_all(&src).unwrap();
      fs::write(src.join("a.js"), b"// only after choices").unwrap();
      add_receipt(&src.join("a.js"), None);
      fs::write(local.join("plugins.json"), br#"{"disabled":"bad"}"#).unwrap();
      assert_eq!(prepare(&f.0).err(), Some(BAD_SETTINGS));
      assert!(!local.join("plugins/a.js").exists());
      assert!(!local.join(SEEDED).exists());
   }

   #[test]
   fn legacy_profile_migrates_before_any_import() {
      let f = Fixture::new();
      let data = prior_profile(&f, crate::LEGACY_DATA);
      fs::write(
         data.join("sunbird/plugins.json"),
         br#"{"enabled":["mine"]}"#,
      )
      .unwrap();
      let src = f.0.join("DiscordPhoenix/halocord/plugins");
      fs::create_dir_all(&src).unwrap();
      fs::write(src.join("new.js"), b"// test").unwrap();
      add_receipt(&src.join("new.js"), None);
      fs::write(
         src.with_file_name("plugins.json"),
         br#"{"settings":{"hc-panel-layout":{"iconSize":24}}}"#,
      )
      .unwrap();
      drop(prepare(&f.0).unwrap());
      assert!(data.join("halocord/plugins.json").exists());
      assert!(data.join("halocord/appearance-v2").exists());
      assert_eq!(
         fs::read(data.join("halocord/plugins/new.js")).unwrap(),
         b"// test"
      );
      assert_eq!(crate::data_dir(&data), data.join("halocord"));
      drop(prepare(&f.0).unwrap());
      let local = object(&fs::read(data.join("halocord/plugins.json")).unwrap()).unwrap();
      assert_eq!(local["enabled"], json!(["mine"]));
      assert!(!choices(&local, "disabled").unwrap().contains("new"));
      assert_eq!(local["settings"]["hc-panel-layout"]["iconSize"], 24);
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
      fs::create_dir_all(home.join("plugins")).unwrap();
      fs::write(home.join("plugins/a.wasm"), b"custom build").unwrap();
      fs::write(source.join("plugins.json"), b"{}").unwrap();
      drop(prepare(&f.0).unwrap());
      assert_eq!(
         fs::read(home.join("plugins/a.wasm")).unwrap(),
         b"custom build"
      );
      assert!(home.join(SEEDED).is_file());
   }

   #[test]
   #[allow(clippy::too_many_lines)]
   fn v2_backfill_upgrades_v1_profile_without_touching_account_state() {
      let f = Fixture::new();
      let data = prior_profile(&f, crate::DATA);
      let peer = data.join(crate::DATA);
      fs::write(peer.join("appearance-v1"), b"1\n").unwrap();
      for dir in ["accounts", "store", "cache", "webview", "voice-data", "logs"] {
         fs::create_dir_all(data.join(dir)).unwrap();
         fs::write(data.join(dir).join("keep.dat"), b"isolated").unwrap();
      }
      for file in ["accounts.json", "session.json", "device_prefs.json"] {
         fs::write(data.join(file), b"isolated-account").unwrap();
      }

      let main = f.0.join("DiscordPhoenix/sunbird");
      for dir in ["plugins", "userplugins/my-custom", "themes", "native", "icons"] {
         fs::create_dir_all(main.join(dir)).unwrap();
      }
      fs::write(main.join("plugins/unreceipted.wasm"), b"wasm-bytes").unwrap();
      fs::write(main.join("plugins/local.js"), b"js-bytes").unwrap();
      fs::write(main.join("plugins/local.js.bak-1"), b"backup").unwrap();
      fs::write(main.join("userplugins/my-custom/index.js"), b"user-plugin").unwrap();
      fs::write(main.join("themes/MochaCord.theme.css"), b":root {}").unwrap();
      fs::write(main.join("themes/MochaCord.theme.css.bak-1"), b"old").unwrap();
      fs::write(
         main.join("themes.json"),
         json!({
            "active": "MochaCord.theme.css",
            "quick_css": "body { color: pink; }",
            "quick_css_on": true,
            "params": {"blur": 16}
         })
         .to_string(),
      )
      .unwrap();
      fs::write(main.join("native/phoenix_stereo_hook.dll"), b"dll").unwrap();
      fs::write(main.join("native/phoenix_stereo.ini"), b"mode=stereo\n").unwrap();
      fs::write(main.join("native/phoenix_stereo.log"), b"log").unwrap();
      fs::write(main.join("native.json"), br#"{"grants":["stereo"]}"#).unwrap();
      fs::write(main.join("stereo.conf"), b"enabled=1\n").unwrap();
      fs::write(main.join("stereo-media.txt"), b"media\n").unwrap();
      fs::write(main.join("icons/tray.png"), b"png").unwrap();
      fs::write(main.join("account-buttons.conf"), b"above=1\n").unwrap();
      fs::write(main.join("window.conf"), b"glass=frosted\n").unwrap();
      fs::write(
         main.join("launcher.conf"),
         b"patch_build_expiry=true\nhold_discord_at_pin=true\nnative_auto_allow=true\ndebug_shell=true\n",
      )
      .unwrap();
      fs::write(
         main.join("plugins.json"),
         json!({
            "enabled": ["unreceipted", "local", "hc-deck"],
            "disabled": ["other-off"],
            "native": ["phoenix_stereo_hook"],
            "staff": true,
            "remote_shell": true,
            "settings": {
               "unreceipted": {"quality": "lossless", "bitrate": 510},
               "hc-panel-layout": {"iconSize": 22}
            }
         })
         .to_string(),
      )
      .unwrap();

      drop(prepare(&f.0).unwrap());

      assert!(peer.join("appearance-v2").is_file());
      assert_eq!(fs::read(peer.join("plugins/unreceipted.wasm")).unwrap(), b"wasm-bytes");
      assert_eq!(fs::read(peer.join("plugins/local.js")).unwrap(), b"js-bytes");
      assert!(!peer.join("plugins/local.js.bak-1").exists());
      assert_eq!(
         fs::read(peer.join("userplugins/my-custom/index.js")).unwrap(),
         b"user-plugin"
      );
      assert_eq!(fs::read(peer.join("themes/MochaCord.theme.css")).unwrap(), b":root {}");
      assert!(!peer.join("themes/MochaCord.theme.css.bak-1").exists());
      assert_eq!(fs::read(peer.join("native/phoenix_stereo_hook.dll")).unwrap(), b"dll");
      assert_eq!(fs::read(peer.join("native/phoenix_stereo.ini")).unwrap(), b"mode=stereo\n");
      assert!(!peer.join("native/phoenix_stereo.log").exists());
      assert_eq!(fs::read(peer.join("native.json")).unwrap(), br#"{"grants":["stereo"]}"#);
      assert_eq!(fs::read(peer.join("stereo.conf")).unwrap(), b"enabled=1\n");
      assert_eq!(fs::read(peer.join("stereo-media.txt")).unwrap(), b"media\n");
      assert_eq!(fs::read(peer.join("icons/tray.png")).unwrap(), b"png");
      assert_eq!(fs::read(peer.join("account-buttons.conf")).unwrap(), b"above=1\n");
      assert_eq!(fs::read(peer.join("window.conf")).unwrap(), b"glass=frosted\n");
      let launcher = fs::read_to_string(peer.join("launcher.conf")).unwrap();
      assert!(launcher.contains("patch_build_expiry=true"));
      assert!(launcher.contains("hold_discord_at_pin=true"));
      assert!(launcher.contains("native_auto_allow=true"));
      assert!(!launcher.contains("debug_shell"));

      let plugins_json = object(&fs::read(peer.join("plugins.json")).unwrap()).unwrap();
      assert_eq!(
         choices(&plugins_json, "enabled").unwrap(),
         BTreeSet::from(["local", "unreceipted"])
      );
      assert_eq!(
         choices(&plugins_json, "disabled").unwrap(),
         BTreeSet::from(["hc-deck", "other-off"])
      );
      assert_eq!(plugins_json["native"], json!(["phoenix_stereo_hook"]));
      assert_eq!(plugins_json["staff"], true);
      assert_eq!(plugins_json["remote_shell"], true);
      assert_eq!(plugins_json["settings"]["unreceipted"]["quality"], "lossless");
      assert_eq!(plugins_json["settings"]["unreceipted"]["bitrate"], 510);

      let themes_json = object(&fs::read(peer.join("themes.json")).unwrap()).unwrap();
      assert_eq!(themes_json["active"], "MochaCord.theme.css");
      assert_eq!(themes_json["quick_css"], "body { color: pink; }");
      assert_eq!(themes_json["quick_css_on"], true);
      assert_eq!(themes_json["params"], json!({"blur": 16}));

      // Account / session / cache / logs remained completely isolated and untouched.
      for dir in ["accounts", "store", "cache", "webview", "voice-data", "logs"] {
         assert_eq!(fs::read(data.join(dir).join("keep.dat")).unwrap(), b"isolated");
      }
      for file in ["accounts.json", "session.json", "device_prefs.json"] {
         assert_eq!(fs::read(data.join(file)).unwrap(), b"isolated-account");
      }
   }
}
