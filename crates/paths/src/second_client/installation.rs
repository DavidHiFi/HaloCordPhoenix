//! A closed profile's client and runtime are a single release. Stage changes
//! under its existing launch and write locks. A restart never consumes a
//! partial release, even if the machine stops between two renames.

use std::{
   collections::{
      BTreeMap,
      BTreeSet,
   },
   fs::{
      self,
      File,
   },
   io::{
      Read,
      Write,
   },
   path::{
      Path,
      PathBuf,
   },
};

use sha2::{
   Digest as _,
   Sha256,
};

use super::{
   CLIENT_NAMES,
   COPY,
   HOME,
   INSTALL,
   LAUNCHER,
   PACKAGING,
   PROFILE,
   Result,
   is_client_name,
   plain,
};

const UPDATE: &str = "release-refresh-v1";
const RECORD: &str = "release-files-v1.json";
const PLAN: &str = "pending.json";
const DONE: &str = "published.json";
const WRITING: &str = "staging.json";
const RUNTIME: [&str; 3] = [LAUNCHER, "phoenix.dll", "version.txt"];
const MAX_RECORD: u64 = 4 * 1024 * 1024;
const MAX_FILES: usize = 8192;
const INTERRUPTED: &str = "Open this profile again from Clients to finish a pending update.";

type Hash = [u8; 32];
type Inventory = BTreeMap<String, Hash>;
type Plan = BTreeMap<String, (Option<Hash>, Option<Hash>)>;

fn package_leaf(name: &str) -> bool {
   name.eq_ignore_ascii_case(PACKAGING)
      || name == "ThirdPartyNotices.html"
      || name.rsplit_once('.').is_some_and(|(_, ext)| {
         ["exe", "dll", "kef", "ico"]
            .iter()
            .any(|allowed| ext.eq_ignore_ascii_case(allowed))
      })
}

fn permitted(part: &str) -> bool {
   !part.is_empty()
      && !part.ends_with([' ', '.'])
      && !part.contains(['\\', ':', '/', '\0', '?', '*', '"', '<', '>', '|'])
      && !part.chars().any(char::is_control)
      && match part
         .split('.')
         .next()
         .unwrap_or_default()
         .to_ascii_uppercase()
         .as_str()
      {
         "NUL" | "AUX" | "PRN" | "CON" | "CONIN$" | "CONOUT$" => false,
         stem => !(stem.starts_with("COM") || stem.starts_with("LPT")) || stem.len() != 4,
      }
}

// The journal never supplies an absolute destination. Even a corrupt record
// can address only program files, the fixed runtime trio or our own receipt.
fn target(root: &Path, name: &str) -> Result<PathBuf> {
   if name == RECORD {
      return Ok(root.join(RECORD));
   }
   if let Some(leaf) = name.strip_prefix("runtime/") {
      if RUNTIME.contains(&leaf) {
         return Ok(root.join("Local").join(HOME).join(leaf));
      }
      return Err(PROFILE);
   }
   let relative = name.strip_prefix("app/").ok_or(PROFILE)?;
   if relative.len() > 2048
      || !relative.split('/').all(permitted)
      || relative.split('/').count() > 7
      || (relative.contains('/') && !relative.starts_with("modules/"))
      || !package_leaf(relative.rsplit('/').next().ok_or(PROFILE)?)
   {
      return Err(PROFILE);
   }
   Ok(root.join("Local/DiscordPhoenix/client").join(relative))
}

fn read_hash(path: &Path) -> Result<Option<Hash>> {
   let Some(mut file) = crate::file_guard(path).map_err(|_| PROFILE)? else {
      return Ok(None);
   };
   let mut buffer = vec![0_u8; 128 * 1024];
   let mut hash = Sha256::new();
   loop {
      let count = file.read(&mut buffer).map_err(|_| COPY)?;
      if count == 0 {
         return Ok(Some(hash.finalize().into()));
      }
      hash.update(&buffer[..count]);
   }
}

fn read_record(path: &Path) -> Result<Option<Vec<u8>>> {
   let Some(file) = crate::file_guard(path).map_err(|_| PROFILE)? else {
      return Ok(None);
   };
   let mut data = Vec::new();
   file
      .take(MAX_RECORD + 1)
      .read_to_end(&mut data)
      .map_err(|_| COPY)?;
   if data.len() as u64 > MAX_RECORD {
      return Err(PROFILE);
   }
   Ok(Some(data))
}

fn write(path: &Path, bytes: &[u8]) -> Result<()> {
   if bytes.len() as u64 > MAX_RECORD {
      return Err(COPY);
   }
   let mut file = File::create_new(path).map_err(|_| COPY)?;
   file
      .write_all(bytes)
      .and_then(|()| file.sync_all())
      .map_err(|_| COPY)
}

fn copy(from: &Path, staged: &Path) -> Result<()> {
   let mut input = crate::file_guard(from)
      .map_err(|_| INSTALL)?
      .ok_or(INSTALL)?;
   let info = input.metadata().map_err(|_| INSTALL)?;
   let mut output = File::create_new(staged).map_err(|_| COPY)?;
   if info.len() == 0 || std::io::copy(&mut input, &mut output).map_err(|_| COPY)? != info.len() {
      return Err(COPY);
   }
   output
      .set_modified(info.modified().map_err(|_| COPY)?)
      .map_err(|_| COPY)?;
   output.sync_all().map_err(|_| COPY)
}

fn sources(
   files: &mut BTreeMap<String, PathBuf>,
   from: &Path,
   prefix: &str,
   client: &str,
   depth: u8,
) -> Result<()> {
   if depth > 6 {
      return Err(INSTALL);
   }
   let _source = crate::open_entry(from, true).map_err(|_| INSTALL)?;
   for item in fs::read_dir(from).map_err(|_| INSTALL)? {
      let item = item.map_err(|_| INSTALL)?;
      let leaf = item.file_name().into_string().map_err(|_| INSTALL)?;
      if !permitted(&leaf) {
         return Err(INSTALL);
      }
      if item.file_type().map_err(|_| INSTALL)?.is_dir() {
         if depth > 0 || leaf == "modules" {
            sources(
               files,
               &item.path(),
               &format!("{prefix}{leaf}/"),
               client,
               depth + 1,
            )?;
         }
      } else if package_leaf(&leaf)
         && !(depth == 0 && is_client_name(leaf.as_ref()) && !leaf.eq_ignore_ascii_case(client))
      {
         if files.len() >= MAX_FILES {
            return Err(INSTALL);
         }
         files.insert(format!("{prefix}{leaf}"), item.path());
      }
   }
   Ok(())
}

fn collect(app: &Path, runtime: &Path, client: &str) -> Result<BTreeMap<String, PathBuf>> {
   let mut files = BTreeMap::new();
   let image = format!("app/{client}");
   sources(&mut files, app, "app/", client, 0)?;
   if !files.keys().any(|key| key.eq_ignore_ascii_case(&image)) {
      return Err(INSTALL);
   }
   for leaf in RUNTIME {
      let path = runtime.join(leaf);
      if leaf != "version.txt" || plain(&path, false)? {
         files.insert(format!("runtime/{leaf}"), path);
      }
   }
   Ok(files)
}

fn prepare(root: &Path, sources: &BTreeMap<String, PathBuf>) -> Result<(Plan, Vec<u8>)> {
   let receipt = root.join(RECORD);
   let previous = read_record(&receipt)?;
   let old: Inventory = previous
      .as_ref()
      .map(|bytes| serde_json::from_slice(bytes))
      .transpose()
      .map_err(|_| PROFILE)?
      .unwrap_or_default();
   let mut files = Inventory::new();
   let mut plan = Plan::new();
   let mut keys = BTreeSet::new();
   for (name, path) in sources {
      if !keys.insert(name.to_lowercase()) {
         return Err(INSTALL);
      }
      let dest = target(root, name)?;
      let _from = crate::guard_parents(path, false).map_err(|_| INSTALL)?;
      let next = read_hash(path)?.ok_or(INSTALL)?;
      let _to = crate::guard_parents(&dest, true).map_err(|_| PROFILE)?;
      let before = read_hash(&dest)?;
      if before != Some(next) {
         plan.insert(name.clone(), (before, Some(next)));
      }
      files.insert(name.clone(), next);
   }
   // Older profiles have no receipt. Only retire known launcher choices
   // and the optionally absent release file on their first managed update.
   let mut retire = old.keys().cloned().collect::<Vec<_>>();
   retire.extend(CLIENT_NAMES.iter().map(|name| format!("app/{name}")));
   retire.push(format!("app/{PACKAGING}"));
   retire.push("runtime/version.txt".to_owned());
   for name in retire {
      // The inventory spelling goes first, so a Windows case alias can
      // neither retire the same file twice nor skip its recorded hash.
      if !keys.insert(name.to_lowercase()) {
         continue;
      }
      if name == RECORD {
         return Err(PROFILE);
      }
      let path = target(root, &name)?;
      let _parents = crate::guard_parents(&path, false).map_err(|_| PROFILE)?;
      if let Some(before) = read_hash(&path)? {
         // Don't discard a user's replacement for an obsolete module.
         if old.get(&name).is_some_and(|expected| *expected != before) {
            return Err(PROFILE);
         }
         plan.insert(name, (Some(before), None));
      }
   }
   let data = serde_json::to_vec(&files).map_err(|_| COPY)?;
   let before = previous.map(|bytes| Sha256::digest(bytes).into());
   let next = Some(Sha256::digest(&data).into());
   if before != next {
      plan.insert(RECORD.into(), (before, next));
   }
   Ok((plan, data))
}

fn stage(
   dir: &Path,
   plan: &Plan,
   sources: &BTreeMap<String, PathBuf>,
   receipt: &[u8],
) -> Result<()> {
   let journal = serde_json::to_vec(plan).map_err(|_| COPY)?;
   write(&dir.join(WRITING), &journal)?;
   for (index, (name, (_, after))) in plan.iter().enumerate() {
      let Some(expected) = after else { continue };
      let file = dir.join(format!("{index}.new"));
      if name == RECORD {
         write(&file, receipt)?;
      } else {
         let source = sources.get(name).ok_or(COPY)?;
         let _parents = crate::guard_parents(source, false).map_err(|_| INSTALL)?;
         copy(source, &file)?;
      }
      if read_hash(&file)? != Some(*expected) {
         return Err(COPY);
      }
   }
   fs::rename(dir.join(WRITING), dir.join(PLAN)).map_err(|_| COPY)
}

fn publish_one(
   root: &Path,
   dir: &Path,
   index: usize,
   name: &str,
   before: Option<Hash>,
   after: Option<Hash>,
) -> Result<()> {
   let path = target(root, name)?;
   let _parents = crate::guard_parents(&path, false).map_err(|_| PROFILE)?;
   let backup = dir.join(format!("{index}.old"));
   if read_hash(&path)? != before || plain(&backup, false)? {
      return Err(COPY);
   }
   if before.is_some() {
      fs::rename(&path, &backup).map_err(|_| COPY)?;
   }
   if after.is_some() {
      fs::rename(dir.join(format!("{index}.new")), &path).map_err(|_| COPY)?;
   }
   if read_hash(&path)? != after {
      return Err(COPY);
   }
   Ok(())
}

fn publish(root: &Path, dir: &Path, plan: &Plan) -> Result<()> {
   for (index, (name, &(before, after))) in plan.iter().enumerate() {
      publish_one(root, dir, index, name, before, after)?;
   }
   fs::rename(dir.join(PLAN), dir.join(DONE)).map_err(|_| COPY)
}

fn restore(root: &Path, dir: &Path, plan: &Plan) -> Result<()> {
   // Work backwards. If recovery itself was interrupted, an already
   // restored file or a file we did not reach requires no work.
   for (index, (name, &(before, after))) in plan.iter().enumerate().rev() {
      let dest = target(root, name)?;
      let _parents = crate::guard_parents(&dest, false).map_err(|_| PROFILE)?;
      let backup = dir.join(format!("{index}.old"));
      let expected = read_hash(&backup)?;
      if expected.is_none() && before.is_some() {
         // No backup only means "not touched" or "already restored" if
         // the destination really is the original. Keep all other evidence.
         if read_hash(&dest)? != before {
            return Err(INTERRUPTED);
         }
         continue;
      }
      if expected != before {
         return Err(INTERRUPTED);
      }
      let now = read_hash(&dest)?;
      if now.is_some() {
         if now != after || plain(&dir.join(format!("{index}.new")), false)? {
            return Err(INTERRUPTED);
         }
         fs::remove_file(&dest).map_err(|_| INTERRUPTED)?;
      }
      if before.is_some() {
         fs::rename(backup, dest).map_err(|_| INTERRUPTED)?;
      }
   }
   Ok(())
}

// Only remove the staged names we allocated. Never recursively delete
// anything under a profile, including an unexpected entry in this directory.
fn clean(dir: &Path, plan: &Plan, finished: bool) -> Result<()> {
   for index in 0..plan.len() {
      for suffix in ["new", "old"]
         .into_iter()
         .take(if finished { 2 } else { 1 })
      {
         let file = dir.join(format!("{index}.{suffix}"));
         if crate::file_guard(&file).map_err(|_| PROFILE)?.is_some() {
            fs::remove_file(file).map_err(|_| COPY)?;
         }
      }
   }
   for leaf in [WRITING, PLAN, DONE] {
      let file = dir.join(leaf);
      if crate::file_guard(&file).map_err(|_| PROFILE)?.is_some() {
         fs::remove_file(file).map_err(|_| COPY)?;
      }
   }
   Ok(())
}

pub(super) fn require_complete(root: &Path) -> Result<()> {
   let dir = root.join(UPDATE);
   if plain(&dir, true)? && plain(&dir.join(PLAN), false)? {
      return Err(INTERRUPTED);
   }
   Ok(())
}

pub(super) fn recover(root: &Path) -> Result<()> {
   let dir = root.join(UPDATE);
   let Some(guard) = crate::directory_guard(&dir).map_err(|_| PROFILE)? else {
      return Ok(());
   };
   let mut record = None;
   for leaf in [WRITING, PLAN, DONE] {
      if let Some(bytes) = read_record(&dir.join(leaf))? {
         if record.is_some() {
            return Err(PROFILE);
         }
         let plan: Plan = match serde_json::from_slice(&bytes) {
            Ok(plan) => plan,
            // No staged files exist until the initial write finishes.
            Err(_) if leaf == WRITING => Plan::new(),
            Err(_) => return Err(INTERRUPTED),
         };
         if plan.len() > MAX_FILES * 2 + 10 {
            return Err(PROFILE);
         }
         let mut seen = BTreeSet::new();
         for key in plan.keys() {
            if !seen.insert(key.to_lowercase()) {
               return Err(PROFILE);
            }
            target(root, key)?;
         }
         record = Some((leaf, plan));
      }
   }
   if let Some((status, plan)) = record {
      if status == PLAN {
         restore(root, &dir, &plan)?;
      }
      clean(&dir, &plan, status == DONE)?;
   }
   drop(guard);
   fs::remove_dir(dir).map_err(|_| COPY)
}

pub(super) fn refresh(root: &Path, app: &Path, runtime: &Path, client: &str) -> Result<()> {
   let source = collect(app, runtime, client)?;
   let (plan, receipt) = prepare(root, &source)?;
   if plan.is_empty() {
      return Ok(());
   }
   let dir = root.join(UPDATE);
   fs::create_dir(&dir).map_err(|_| COPY)?;
   let guard = crate::open_entry(&dir, true).map_err(|_| PROFILE)?;
   let result = stage(&dir, &plan, &source, &receipt).and_then(|()| publish(root, &dir, &plan));
   drop(guard);
   recover(root)?;
   result
}

#[cfg(test)]
mod tests {
   use super::*;
   use crate::second_client::{
      prepare as prepare_profile,
      tests::Fixture,
   };

   const EXE: &str = "DiscordDevelopment.exe";

   fn source(f: &Fixture) -> PathBuf {
      f.0.join("DiscordPhoenix/app")
   }

   fn peer(f: &Fixture) -> PathBuf {
      let prepared = prepare_profile(&f.0).unwrap();
      prepared.data.ancestors().nth(2).unwrap().to_owned()
   }

   fn changed(f: &Fixture) {
      fs::write(source(f).join(EXE), b"client B").unwrap();
      fs::write(f.0.join(HOME).join(LAUNCHER), b"launcher B").unwrap();
      fs::write(f.0.join(HOME).join("phoenix.dll"), b"runtime B").unwrap();
      fs::write(f.0.join(HOME).join("version.txt"), b"B").unwrap();
   }

   #[test]
   fn replacing_a_file_with_identical_size_and_time_does_not_fool_refresh() {
      let fixture = Fixture::new();
      let root = peer(&fixture);
      let path = source(&fixture).join(EXE);
      let time = fs::metadata(&path).unwrap().modified().unwrap();
      fs::write(&path, b"changed").unwrap();
      File::options()
         .write(true)
         .open(path)
         .unwrap()
         .set_modified(time)
         .unwrap();
      drop(prepare_profile(&fixture.0).unwrap());
      assert_eq!(
         fs::read(root.join("Local/DiscordPhoenix/client").join(EXE)).unwrap(),
         b"changed"
      );
      assert!(!root.join(UPDATE).exists());
   }

   #[test]
   fn retirement_prefers_inventory_spelling_to_case_aliases() {
      let f = Fixture::new();
      let root = peer(&f);
      let receipt = root.join(RECORD);
      let mut inventory: Inventory = serde_json::from_slice(&fs::read(&receipt).unwrap()).unwrap();
      let hash = inventory.remove(&format!("app/{EXE}")).unwrap();
      inventory.insert(format!("app/{EXE}").to_lowercase(), hash);
      fs::write(&receipt, serde_json::to_vec(&inventory).unwrap()).unwrap();
      let app = source(&f);
      fs::rename(app.join(EXE), app.join("Discord.exe")).unwrap();
      fs::write(
         app.join(PACKAGING),
         br#"{"runtime_executable":"Discord.exe"}"#,
      )
      .unwrap();
      let next = prepare_profile(&f.0).unwrap();
      assert!(next.image.ends_with("Discord.exe"));
      assert!(!next.image.with_file_name(EXE).exists());
      assert_eq!(fs::read(next.image).unwrap(), b"program");
   }

   #[test]
   fn missing_backup_preserves_journal_until_original_bytes_are_restored() {
      for published in [false, true] {
         let f = Fixture::new();
         let root = peer(&f);
         changed(&f);
         let sources = collect(&source(&f), &f.0.join(HOME), EXE).unwrap();
         let (plan, receipt) = prepare(&root, &sources).unwrap();
         let dir = root.join(UPDATE);
         fs::create_dir(&dir).unwrap();
         stage(&dir, &plan, &sources, &receipt).unwrap();
         let (index, (name, _)) = plan
            .iter()
            .enumerate()
            .find(|(_, (name, _))| *name == "runtime/phoenix.dll")
            .unwrap();
         let dest = target(&root, name).unwrap();
         let saved = root.join("fixture-parked.dll");
         fs::rename(&dest, &saved).unwrap();
         if published {
            fs::rename(dir.join(format!("{index}.new")), &dest).unwrap();
         }
         assert_eq!(recover(&root), Err(INTERRUPTED));
         assert_eq!(require_complete(&root), Err(INTERRUPTED));
         assert!(dir.join(PLAN).is_file());
         fs::rename(saved, dir.join(format!("{index}.old"))).unwrap();
         recover(&root).unwrap();
         assert_eq!(fs::read(dest).unwrap(), b"halocord");
         assert_eq!(require_complete(&root), Ok(()));
      }
   }

   #[test]
   fn interrupted_refresh_recovers_all_three_payloads_and_leaves_private_data() {
      for stopping_point in 0..=5 {
         let f = Fixture::new();
         let root = peer(&f);
         let local = root.join("Local");
         let private = local.join("DiscordPhoenix/accounts.json");
         fs::write(&private, b"private fixture").unwrap();
         let unknown = local.join("DiscordPhoenix/client/custom.dll");
         fs::write(&unknown, b"local").unwrap();
         let record = fs::read(root.join(RECORD)).unwrap();
         changed(&f);
         let sources = collect(&source(&f), &f.0.join(HOME), EXE).unwrap();
         let (plan, receipt) = prepare(&root, &sources).unwrap();
         assert_eq!(plan.len(), 5);
         let dir = root.join(UPDATE);
         fs::create_dir(&dir).unwrap();
         stage(&dir, &plan, &sources, &receipt).unwrap();
         for (index, (name, &(before, after))) in plan.iter().enumerate().take(stopping_point) {
            publish_one(&root, &dir, index, name, before, after).unwrap();
         }
         assert_eq!(require_complete(&root), Err(INTERRUPTED));
         recover(&root).unwrap();
         recover(&root).unwrap();
         assert_eq!(require_complete(&root), Ok(()));
         assert_eq!(
            fs::read(local.join("DiscordPhoenix/client").join(EXE)).unwrap(),
            b"program"
         );
         assert_eq!(
            fs::read(local.join(HOME).join("phoenix.dll")).unwrap(),
            b"halocord"
         );
         assert_eq!(
            fs::read(local.join(HOME).join(LAUNCHER)).unwrap(),
            b"halocord"
         );
         assert!(!local.join(HOME).join("version.txt").exists());
         assert_eq!(fs::read(root.join(RECORD)).unwrap(), record);
         assert_eq!(fs::read(private).unwrap(), b"private fixture");
         assert_eq!(fs::read(unknown).unwrap(), b"local");
      }
   }

   #[test]
   fn locked_runtime_restores_before_retry_and_retires_only_managed_modules() {
      let f = Fixture::new();
      let modules = source(&f).join("modules");
      fs::create_dir(&modules).unwrap();
      fs::write(modules.join("previous.dll"), b"old module").unwrap();
      fs::write(f.0.join(HOME).join("version.txt"), b"previous").unwrap();
      let root = peer(&f);
      let app = root.join("Local/DiscordPhoenix/client");
      let home = root.join("Local").join(HOME);
      let custom = app.join("modules/custom.dll");
      fs::write(&custom, b"keep").unwrap();
      changed(&f);
      fs::remove_file(modules.join("previous.dll")).unwrap();
      fs::remove_file(f.0.join(HOME).join("version.txt")).unwrap();
      let busy = crate::open_entry(&home.join("phoenix.dll"), false).unwrap();
      assert!(prepare_profile(&f.0).is_err());
      assert_eq!(fs::read(app.join(EXE)).unwrap(), b"program");
      assert_eq!(fs::read(home.join(LAUNCHER)).unwrap(), b"halocord");
      assert_eq!(
         fs::read(app.join("modules/previous.dll")).unwrap(),
         b"old module"
      );
      assert_eq!(fs::read(home.join("version.txt")).unwrap(), b"previous");
      drop(busy);
      drop(prepare_profile(&f.0).unwrap());
      assert_eq!(fs::read(app.join(EXE)).unwrap(), b"client B");
      assert_eq!(fs::read(home.join("phoenix.dll")).unwrap(), b"runtime B");
      assert!(!app.join("modules/previous.dll").exists());
      assert!(!home.join("version.txt").exists());
      assert_eq!(fs::read(custom).unwrap(), b"keep");
   }

   #[test]
   fn recovery_cannot_name_private_files_or_redirected_paths() {
      for bad in [
         "app/../../other.exe",
         "app/modules/../test.dll",
         "app/accounts.json",
         "app/modules/LPT1.dll",
         "app/modules/foo:bar.dll",
         "app/modules/dir./file.dll",
         "runtime/other.dll",
         "runtime/../phoenix.dll",
         "app/../version.txt",
         r"app/modules/test\file.dll",
         "app/cache/other.dll",
      ] {
         assert_eq!(target(Path::new("test"), bad), Err(PROFILE));
      }
   }
}
