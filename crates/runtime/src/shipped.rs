//! The HaloCord plugins that come with the app.
//!
//! Setup puts one pack beside the loader: the catalogue's `index.json` and
//! every component it lists. The first start with a new pack writes the
//! plugins into the plugin folder, and later starts only compare the pack's
//! index with the last one. `shipped-plugins.json` records each plugin once
//! offered, so one the user removed stays removed, and one they replaced with
//! another copy is left alone.
//!
//! Between app updates [`follow`] adds plugins the catalogue gained, and the
//! update check offers newer copies of the installed ones.
//!
//! The pack is `HCPACK1\n`, the plugin count and index length as `u32`, the
//! index, then for each entry in index order a `u32` length and the component.
//! Numbers are little endian. `scripts/pack-plugins.py` writes it.

use std::{
   collections::BTreeMap,
   fs::{
      self,
      File,
   },
   io::{
      self,
      BufReader,
      ErrorKind,
      Read,
   },
   path::{
      Path,
      PathBuf,
   },
};

use crate::{
   initial_plugins::{
      file_lock,
      present,
   },
   repos::{
      self,
      HALOCORD,
      PluginMeta,
      Sources,
   },
   update::{
      Format,
      Listed,
   },
};

/// The pack's file name beside the loader.
pub const PACK: &str = "plugins.pack";
const MAGIC: &[u8; 8] = b"HCPACK1\n";
const RECORD: &str = "shipped-plugins.json";
/// The largest component today is under 1 MiB.
const COMPONENT_LIMIT: usize = 32 << 20;

#[derive(Debug, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
struct Record {
   /// The SHA-256 of the last pack's index.
   stamp:   String,
   /// Every plugin offered once, with the SHA-256 of the copy that came with
   /// the app.
   offered: BTreeMap<String, String>,
}

fn number(reader: &mut impl Read) -> io::Result<usize> {
   let mut bytes = [0; 4];
   reader.read_exact(&mut bytes)?;
   usize::try_from(u32::from_le_bytes(bytes)).map_err(io::Error::other)
}

fn bytes(reader: &mut impl Read, limit: usize) -> io::Result<Vec<u8>> {
   let len = number(reader)?;
   if len > limit {
      return Err(io::Error::new(ErrorKind::InvalidData, "an entry is too large"));
   }
   let mut bytes = vec![0; len];
   reader.read_exact(&mut bytes)?;
   Ok(bytes)
}

struct Pack<R> {
   stamp:  String,
   listed: Vec<Listed>,
   rest:   R,
}

impl<R: Read> Pack<R> {
   fn open(mut reader: R) -> Result<Self, String> {
      let mut magic = [0; MAGIC.len()];
      reader
         .read_exact(&mut magic)
         .map_err(|err| err.to_string())?;
      if magic != *MAGIC {
         return Err("not a plugin pack".to_owned());
      }
      let count = number(&mut reader).map_err(|err| err.to_string())?;
      let index = bytes(&mut reader, repos::INDEX_LIMIT).map_err(|err| err.to_string())?;
      let listed = repos::parse_index(HALOCORD, &index)?;
      // The components follow in index order, so an entry the parser dropped
      // would shift every one after it.
      if listed.len() != count {
         return Err(format!("the index has {} of {count} plugins", listed.len()));
      }
      Ok(Self {
         stamp: repos::sha256(&index),
         listed,
         rest: reader,
      })
   }
}

/// What the disk has for one plugin of the pack.
#[derive(Debug, PartialEq, Eq)]
enum Step {
   Write,
   /// The user's own copy, or one they removed.
   Leave,
   /// The pack's copy is already there.
   Same,
}

fn step(offered: Option<&String>, installed: Option<&str>, packed: &str) -> Step {
   match (offered, installed) {
      (_, Some(sha)) if sha == packed => Step::Same,
      (Some(offered), Some(sha)) if sha == offered => Step::Write,
      (None, None) => Step::Write,
      _ => Step::Leave,
   }
}

/// The installed copy's file and SHA-256. The component wins over a script of
/// the same name, as it does when the plugins load.
fn installed(dir: &Path, name: &str) -> Result<Option<(PathBuf, String)>, String> {
   for format in [Format::Wasm, Format::Js] {
      let path = dir.join(format!("{name}.{}", format.extension()));
      match fs::read(&path) {
         Ok(bytes) => return Ok(Some((path, repos::sha256(&bytes)))),
         Err(err) if err.kind() == ErrorKind::NotFound => {},
         Err(err) => return Err(format!("{}: {err}", path.display())),
      }
   }
   Ok(None)
}

/// Writes `bytes` whole or not at all. The record is saved after every plugin,
/// so one interrupted start repeats the work and needs no flush per file.
fn write_component(path: &Path, bytes: &[u8]) -> io::Result<()> {
   let pending = path.with_extension("pending");
   fs::write(&pending, bytes)?;
   fs::rename(&pending, path).inspect_err(|_| {
      let _ = fs::remove_file(&pending);
   })
}

/// Puts the plugins from `pack` into `home`. Call it before either engine
/// scans the plugin folder. Returns how many it wrote.
pub fn seed(home: &Path, pack: &Path) -> Result<usize, String> {
   let file = match File::open(pack) {
      Ok(file) => file,
      // A loader built without a pack, as development builds are.
      Err(err) if err.kind() == ErrorKind::NotFound => return Ok(0),
      Err(err) => return Err(format!("{}: {err}", pack.display())),
   };
   seed_from(home, BufReader::with_capacity(1 << 20, file))
      .map_err(|err| format!("{}: {err}", pack.display()))
}

fn seed_from(home: &Path, reader: impl Read) -> Result<usize, String> {
   let mut pack = Pack::open(reader)?;
   let _guard = file_lock();
   let record_path = home.join(RECORD);
   let mut record = repos::read_json::<Record>(&record_path);
   if record.stamp == pack.stamp {
      return Ok(0);
   }
   let dir = home.join("plugins");
   fs::create_dir_all(&dir).map_err(|err| format!("{}: {err}", dir.display()))?;
   let sources_path = home.join(repos::SOURCES_FILE);
   let mut sources = repos::read_json::<Sources>(&sources_path);
   let mut written = 0;
   for item in &pack.listed {
      let component = bytes(&mut pack.rest, COMPONENT_LIMIT)
         .map_err(|err| format!("{}: {err}", item.name))?;
      if !item.platform.supported() {
         continue;
      }
      let packed = repos::sha256(&component);
      if item
         .download
         .as_ref()
         .and_then(|download| download.sha256.as_ref())
         != Some(&packed)
      {
         return Err(format!("{} does not match the index", item.name));
      }
      let path = dir.join(format!("{}.{}", item.name, item.format.extension()));
      let installed = installed(&dir, &item.name)?;
      let step = step(
         record.offered.get(&item.name),
         installed.as_ref().map(|(_, sha256)| sha256.as_str()),
         &packed,
      );
      if step == Step::Write {
         write_component(&path, &component).map_err(|err| format!("{}: {err}", path.display()))?;
         // The plugin changed between a script and a component.
         if let Some((old, _)) = installed.filter(|(old, _)| *old != path) {
            fs::remove_file(&old).map_err(|err| format!("{}: {err}", old.display()))?;
         }
         written += 1;
      }
      if step != Step::Leave {
         sources.insert(item.name.clone(), HALOCORD.to_owned());
      }
      record.offered.insert(item.name.clone(), packed);
   }
   repos::write_json(&sources_path, &sources).map_err(|err| err.to_string())?;
   let meta_path = home.join(repos::META_FILE);
   let mut meta = repos::read_json::<BTreeMap<String, PluginMeta>>(&meta_path);
   if repos::merge_meta(&mut meta, &pack.listed) {
      repos::write_json(&meta_path, &meta).map_err(|err| err.to_string())?;
   }
   record.stamp = pack.stamp;
   repos::write_json(&record_path, &record).map_err(|err| err.to_string())?;
   Ok(written)
}

/// The plugins in `listed` this install was never offered.
fn unseen<'a>(
   offered: &BTreeMap<String, String>,
   listed: &'a [Listed],
) -> Vec<&'a Listed> {
   listed
      .iter()
      .filter(|item| item.platform.supported() && !offered.contains_key(&item.name))
      .collect()
}

/// Installs plugins the catalogue gained since the pack was built. It
/// downloads, so call it off Discord's UI thread. An install that never had a
/// pack is left as it is.
pub fn follow() -> Result<usize, String> {
   let Some(home) = crate::state().map(|state| state.home.clone()) else {
      return Ok(0);
   };
   let path = home.join(RECORD);
   if !path.is_file() {
      return Ok(0);
   }
   let mut record = repos::read_json::<Record>(&path);
   let listed = repos::fetch_index(HALOCORD)?;
   repos::record_meta(&listed);
   let mut added = 0;
   for item in unseen(&record.offered, &listed) {
      let Some(download) = &item.download else {
         continue;
      };
      let Some(sha256) = &download.sha256 else {
         continue;
      };
      if !present(&home, &item.name).map_err(|err| err.to_string())? {
         if let Err(err) = repos::install(HALOCORD, &item.name, download) {
            log::warn!("adding the new plugin {}: {err}", item.name);
            continue;
         }
         added += 1;
      }
      record.offered.insert(item.name.clone(), sha256.clone());
      // Saved per plugin, so closing Discord half way repeats nothing.
      repos::write_json(&path, &record).map_err(|err| err.to_string())?;
   }
   Ok(added)
}

#[cfg(test)]
mod tests {
   use std::sync::atomic::{
      AtomicU32,
      Ordering,
   };

   use super::*;

   struct Home(PathBuf);

   impl Home {
      fn new() -> Self {
         static NEXT: AtomicU32 = AtomicU32::new(0);
         let id = NEXT.fetch_add(1, Ordering::Relaxed);
         let path =
            std::env::temp_dir().join(format!("halocord-shipped-{}-{id}", std::process::id()));
         let _ = fs::remove_dir_all(&path);
         fs::create_dir_all(&path).unwrap();
         Self(path)
      }

      fn plugin(&self, name: &str) -> PathBuf {
         self.0.join("plugins").join(name)
      }

      fn read(&self, name: &str) -> Option<Vec<u8>> {
         fs::read(self.plugin(&format!("{name}.wasm"))).ok()
      }
   }

   impl Drop for Home {
      fn drop(&mut self) {
         let _ = fs::remove_dir_all(&self.0);
      }
   }

   fn length(bytes: &[u8]) -> [u8; 4] {
      u32::try_from(bytes.len()).unwrap().to_le_bytes()
   }

   fn pack(plugins: &[(&str, &[u8], &str)]) -> Vec<u8> {
      pack_as("wasm", plugins)
   }

   fn pack_as(format: &str, plugins: &[(&str, &[u8], &str)]) -> Vec<u8> {
      let index = plugins
         .iter()
         .map(|(name, bytes, platform)| {
            serde_json::json!({
               "name": name, "title": name.to_uppercase(), "description": "",
               "format": format, "url": format!("{name}.{format}"),
               "sha256": repos::sha256(bytes), "platform": [platform],
            })
         })
         .collect::<Vec<_>>();
      let index = serde_json::to_vec(&index).unwrap();
      let mut out = MAGIC.to_vec();
      out.extend(u32::try_from(plugins.len()).unwrap().to_le_bytes());
      out.extend(length(&index));
      out.extend(&index);
      for (_, bytes, _) in plugins {
         out.extend(length(bytes));
         out.extend(*bytes);
      }
      out
   }

   const HERE: &str = std::env::consts::OS;

   #[test]
   fn a_fresh_install_gets_every_supported_plugin_once() {
      let home = Home::new();
      let first = pack(&[("hc-a", b"a1", HERE), ("hc-b", b"b1", "ios"), ("hc-c", b"c1", HERE)]);
      assert_eq!(seed_from(&home.0, &first[..]), Ok(2));
      assert_eq!(home.read("hc-a").as_deref(), Some(&b"a1"[..]));
      assert_eq!(home.read("hc-b"), None);
      let sources = repos::read_json::<Sources>(&home.0.join(repos::SOURCES_FILE));
      assert_eq!(sources.get("hc-c").map(String::as_str), Some(HALOCORD));
      assert_eq!(sources.len(), 2);
      let meta = repos::read_json::<BTreeMap<String, PluginMeta>>(&home.0.join(repos::META_FILE));
      assert_eq!(meta["hc-a"].title.as_deref(), Some("HC-A"));
      // The same pack does nothing, whatever the folder holds.
      fs::remove_file(home.plugin("hc-a.wasm")).unwrap();
      assert_eq!(seed_from(&home.0, &first[..]), Ok(0));
      assert_eq!(home.read("hc-a"), None);
   }

   #[test]
   fn a_new_pack_updates_adds_and_respects_the_user() {
      let home = Home::new();
      let first = pack(&[
         ("hc-update", b"1", HERE),
         ("hc-removed", b"1", HERE),
         ("hc-edited", b"1", HERE),
      ]);
      assert_eq!(seed_from(&home.0, &first[..]), Ok(3));
      fs::remove_file(home.plugin("hc-removed.wasm")).unwrap();
      fs::write(home.plugin("hc-edited.wasm"), b"mine").unwrap();
      fs::write(home.plugin("hc-script.js"), b"mine").unwrap();
      let second = pack(&[
         ("hc-update", b"2", HERE),
         ("hc-removed", b"2", HERE),
         ("hc-edited", b"2", HERE),
         ("hc-script", b"2", HERE),
         ("hc-new", b"2", HERE),
      ]);
      assert_eq!(seed_from(&home.0, &second[..]), Ok(2));
      assert_eq!(home.read("hc-update").as_deref(), Some(&b"2"[..]));
      assert_eq!(home.read("hc-new").as_deref(), Some(&b"2"[..]));
      assert_eq!(home.read("hc-removed"), None);
      assert_eq!(home.read("hc-edited").as_deref(), Some(&b"mine"[..]));
      assert_eq!(home.read("hc-script"), None);
   }

   #[test]
   fn a_script_keeps_its_format_and_can_become_a_component() {
      let home = Home::new();
      let script = pack_as("js", &[("hc-script", b"// 1", HERE)]);
      assert_eq!(seed_from(&home.0, &script[..]), Ok(1));
      assert_eq!(fs::read(home.plugin("hc-script.js")).unwrap(), b"// 1");
      assert_eq!(home.read("hc-script"), None);
      let component = pack(&[("hc-script", b"2", HERE)]);
      assert_eq!(seed_from(&home.0, &component[..]), Ok(1));
      assert_eq!(home.read("hc-script").as_deref(), Some(&b"2"[..]));
      assert!(!home.plugin("hc-script.js").exists());
   }

   #[test]
   fn a_damaged_pack_is_refused_and_tried_again() {
      let home = Home::new();
      let good = pack(&[("hc-a", b"a1", HERE), ("hc-b", b"b1", HERE)]);
      assert!(seed_from(&home.0, &b"HCPACK9\n"[..]).is_err());
      assert!(seed_from(&home.0, &good[..good.len() - 1]).is_err());
      let mut changed = good.clone();
      *changed.last_mut().unwrap() ^= 1;
      assert!(seed_from(&home.0, &changed[..]).is_err());
      assert!(!home.0.join(RECORD).exists());
      assert_eq!(seed_from(&home.0, &good[..]), Ok(1));
      assert_eq!(home.read("hc-b").as_deref(), Some(&b"b1"[..]));
   }

   #[test]
   fn only_never_offered_plugins_are_followed() {
      let listed = repos::parse_index(
         HALOCORD,
         br#"[{"name": "hc-old"}, {"name": "hc-new"}, {"name": "hc-phone", "platform": "mobile"}]"#,
      )
      .unwrap();
      let offered = BTreeMap::from([("hc-old".to_owned(), String::new())]);
      let names = unseen(&offered, &listed)
         .iter()
         .map(|item| item.name.as_str())
         .collect::<Vec<_>>();
      assert_eq!(names, ["hc-new"]);
   }
}
