//! Select the main Phoenix installation without accepting a data directory
//! from peer settings or from Phoenix's per-process data overrides.

use std::{
   env,
   fs,
   io::Read as _,
   path::{
      Component,
      Components,
      Path,
      PathBuf,
      Prefix,
   },
};

use super::{
   INSTALL,
   PACKAGING,
   PROFILE,
   Result,
   allowed_client_name,
   source_client_name,
};
use crate::{
   PathGuard,
   directory_guard,
   file_guard,
   guard_parents,
};

#[path = "../../../inject/src/channel.rs"] mod channel;

/// Set by peer preparation after clearing the parent's environment overrides.
pub(super) const MAIN_APP: &str = "HALOCORD_MAIN_APP";
const DISCORD: &str = "DiscordPhoenix";
const MAX_SELECTION: u64 = 64 * 1024;
const MAX_MANIFEST: u64 = 1024 * 1024;

pub(super) struct Origin {
   pub(super) app:    PathBuf,
   pub(super) data:   PathBuf,
   pub(super) client: &'static str,
   _guards:           Vec<PathGuard>,
}

fn disk_path(path: &Path) -> Option<(u8, Components<'_>)> {
   let mut parts = path.components();
   let Component::Prefix(prefix) = parts.next()? else {
      return None;
   };
   let (Prefix::Disk(drive) | Prefix::VerbatimDisk(drive)) = prefix.kind() else {
      return None;
   };
   if parts.next()? != Component::RootDir
      || !parts.clone().all(|part| {
         matches!(part, Component::Normal(name) if {
            let bytes = name.as_encoded_bytes();
            !bytes.contains(&b':') && !matches!(bytes.last(), Some(b'.' | b' '))
         })
      })
   {
      return None;
   }
   Some((drive, parts))
}

fn below<'a>(path: &'a Path, base: &Path) -> Option<Components<'a>> {
   let (drive, mut path) = disk_path(path)?;
   let (base_drive, mut base) = disk_path(base)?;
   (drive.eq_ignore_ascii_case(&base_drive)
      && base.all(|part| {
         path
            .next()
            .is_some_and(|next| part.as_os_str().eq_ignore_ascii_case(next.as_os_str()))
      }))
   .then_some(path)
}

fn same(left: &Path, right: &Path) -> bool {
   below(left, right).is_some_and(|mut rest| rest.next().is_none())
}

fn main_path(path: &Path) -> bool {
   disk_path(path).is_some_and(|(_, mut parts)| {
      !parts.any(|part| {
         part
            .as_os_str()
            .eq_ignore_ascii_case(super::profiles::PROFILES)
      })
   })
}

fn directory(path: &Path) -> Result<(PathBuf, Vec<PathGuard>)> {
   if !main_path(path) {
      return Err(INSTALL);
   }
   let mut guards = guard_parents(path, false).map_err(|_| INSTALL)?;
   guards.push(directory_guard(path).map_err(|_| INSTALL)?.ok_or(INSTALL)?);
   let path = path.canonicalize().map_err(|_| INSTALL)?;
   if !main_path(&path) {
      return Err(INSTALL);
   }
   Ok((path, guards))
}

fn installed(local: &Path, app: &Path, image_name: Option<&str>) -> Result<Origin> {
   let (app, mut guards) = directory(app)?;
   if app
      .file_name()
      .and_then(|name| name.to_str())
      .is_some_and(|name| {
         name
            .strip_prefix("app-")
            .is_some_and(|suffix| suffix.split('.').all(|part| part.parse::<u32>().is_ok()))
      })
      || file_guard(&app.join("Update.exe"))
         .map_err(|_| INSTALL)?
         .is_some()
   {
      return Err(INSTALL);
   }
   let media = file_guard(&app.join("discord_media.exe")).map_err(|_| INSTALL)?;
   let manifest = file_guard(&app.join(PACKAGING)).map_err(|_| INSTALL)?;
   if media.is_none() && manifest.is_none() {
      return Err(INSTALL);
   }
   if let Some(file) = &manifest
      && file.metadata().map_err(|_| INSTALL)?.len() > MAX_MANIFEST
   {
      return Err(INSTALL);
   }
   // A channel build and its data directory have a common, checked parent.
   // Check the updater itself before using the launcher's shared layout rules.
   let channel_data = if app
      .file_name()
      .and_then(|name| name.to_str())
      .and_then(channel::build_version)
      .is_some()
   {
      let root = app.parent().ok_or(INSTALL)?;
      file_guard(&root.join("Update.exe"))
         .map_err(|_| INSTALL)?
         .and_then(|updater| {
            guards.push(updater);
            channel::data_dir(&app)
         })
   } else {
      None
   };
   let data = channel_data.unwrap_or_else(|| local.join(DISCORD));
   if below(&data, &app).is_some()
      || (below(&app, &data).is_some() && !same(&app, &data.join("app")))
   {
      return Err(INSTALL);
   }
   // A newly installed channel can have no data until its first start.
   guards.extend(guard_parents(&data, false).map_err(|_| PROFILE)?);
   guards.extend(directory_guard(&data).map_err(|_| PROFILE)?);
   let client = source_client_name(&app)?;
   if image_name.is_some_and(|image| !image.eq_ignore_ascii_case(client)) {
      return Err(INSTALL);
   }
   guards.push(
      file_guard(&app.join(client))
         .map_err(|_| INSTALL)?
         .ok_or(INSTALL)?,
   );
   guards.extend(media);
   guards.extend(manifest);
   Ok(Origin {
      app,
      data,
      client,
      _guards: guards,
   })
}

// Launcher choices on disk are a fallback for the standalone CLI and older
// peers. They may select a local install, never a path outside the launcher's
// discovery roots. A custom install comes from the running main image instead.
fn in_discovery_root(local: &Path, path: &Path) -> bool {
   let Some(mut parts) = below(path, local) else {
      return false;
   };
   let Some(root) = parts.next() else {
      return false;
   };
   if root.as_os_str().eq_ignore_ascii_case("Programs") && parts.next().is_none() {
      return false;
   }
   let Some(child) = parts.next() else {
      return true;
   };
   parts.next().is_none()
      && (child.as_os_str().eq_ignore_ascii_case("app")
         || child
            .as_os_str()
            .to_str()
            .and_then(channel::build_version)
            .is_some())
}

fn newest_build(local: &Path, root: &Path, discovery: bool) -> Result<Origin> {
   let mut newest = None;
   for entry in fs::read_dir(root).map_err(|_| INSTALL)?.flatten() {
      let app = entry.path();
      let Some(version) = entry.file_name().to_str().and_then(channel::build_version) else {
         continue;
      };
      if (!discovery || in_discovery_root(local, &app))
         && newest.as_ref().is_none_or(|(old, _)| version > *old)
         && let Ok(origin) = installed(local, &app, None)
      {
         newest = Some((version, origin));
      }
   }
   newest.map(|(_, origin)| origin).ok_or(INSTALL)
}

/// A process can keep using the channel data even after its build was
/// superseded. Check the image path, not the remaining files on disk.
pub(super) fn shares_channel(main: &Origin, build: &Path) -> bool {
   let Some(root) = main.app.parent() else {
      return false;
   };
   same(&main.data, &root.join("phoenix"))
      && build.parent().is_some_and(|parent| same(root, parent))
      && build
         .file_name()
         .and_then(|name| name.to_str())
         .and_then(channel::build_version)
         .is_some()
}

/// The updater can install a newer build before the running one closes.
/// Inventory and Show follow that window. Never change the source chosen
/// for a fresh launch or search a different channel or a peer's directory.
pub(super) fn observed(
   local: &Path,
   main: Origin,
   window: impl Fn(&Path) -> Option<&'static str>,
) -> Origin {
   if window(&main.app) == Some(main.client) {
      return main;
   }
   let Some(root) = channel::root(&main.app) else {
      return main;
   };
   if !same(&main.data, &root.join("phoenix")) {
      return main;
   }
   let Ok(entries) = fs::read_dir(root) else {
      return main;
   };
   entries
      .flatten()
      .filter_map(|entry| {
         let version = channel::build_version(entry.file_name().to_str()?)?;
         let path = entry.path();
         let live = installed(local, &path, Some(window(&path)?)).ok()?;
         (same(&main.data, &live.data) && same(&path, &live.app)).then_some((version, live))
      })
      .max_by(|(left, _), (right, _)| left.cmp(right))
      .map_or(main, |(_, origin)| origin)
}

// A peer can outlive the build its parent opened. Re-resolve only within
// that channel, even when its updater has already removed the old folder.
fn updated_channel(local: &Path, old: &Path, discovery: bool) -> Result<Option<Origin>> {
   if old
      .file_name()
      .and_then(|s| s.to_str())
      .and_then(channel::build_version)
      .is_none()
   {
      return Ok(None);
   }
   let (root, _guards) = directory(old.parent().ok_or(INSTALL)?)?;
   if discovery && !in_discovery_root(local, &root) {
      return Err(INSTALL);
   }
   let Some(_updater) = file_guard(&root.join("Update.exe")).map_err(|_| INSTALL)? else {
      return Ok(None);
   };
   newest_build(local, &root, discovery).map(Some)
}

fn selected(local: &Path, selection: &Path) -> Result<Origin> {
   if let Some(origin) = updated_channel(local, selection, true)? {
      return Ok(origin);
   }
   // Normalize the directory first so saved DOS short names compare to the
   // same discovery root. No package or settings files are opened until then.
   let (selection, _guards) = directory(selection)?;
   if !in_discovery_root(local, &selection) {
      return Err(INSTALL);
   }
   for candidate in [selection.join("app"), selection.clone()] {
      if in_discovery_root(local, &candidate)
         && let Ok(origin) = installed(local, &candidate, None)
      {
         return Ok(origin);
      }
   }
   newest_build(local, &selection, true)
}

fn saved(home: &Path) -> Result<Option<PathBuf>> {
   let Some(_guard) = directory_guard(home).map_err(|_| INSTALL)? else {
      return Ok(None);
   };
   let Some(file) = file_guard(&home.join("discord.txt")).map_err(|_| INSTALL)? else {
      return Ok(None);
   };
   let mut value = String::new();
   file
      .take(MAX_SELECTION + 1)
      .read_to_string(&mut value)
      .map_err(|_| INSTALL)?;
   if value.len() as u64 > MAX_SELECTION {
      return Err(INSTALL);
   }
   // Never resolve an old relative setting against the manager's working
   // directory. A single discoverable Phoenix is still usable in this case.
   let path = PathBuf::from(value.trim());
   Ok(path.is_absolute().then_some(path))
}

fn discover(local: &Path) -> Result<Origin> {
   let mut found = None;
   for root in [local.to_owned(), local.join("Programs")] {
      let Some(_guard) = directory_guard(&root).map_err(|_| INSTALL)? else {
         continue;
      };
      for entry in fs::read_dir(root).map_err(|_| INSTALL)?.flatten() {
         if entry.file_type().is_ok_and(|kind| kind.is_dir())
            && let Ok(origin) = selected(local, &entry.path())
         {
            if found.is_some() {
               // Only the main launcher can decide between several installs.
               return Err(INSTALL);
            }
            found = Some(origin);
         }
      }
   }
   found.ok_or(INSTALL)
}

fn resolve_from(
   local: &Path,
   current: u32,
   image: Option<&Path>,
   inherited: Option<&Path>,
   requested: Option<&Path>,
) -> Result<Origin> {
   let (local, _guards) = directory(local).map_err(|_| PROFILE)?;
   if current == 1 {
      if let Some(image) = image
         && let Some(name) = image.file_name().and_then(allowed_client_name)
      {
         return installed(&local, image.parent().ok_or(INSTALL)?, Some(name));
      }
      if let Some(requested) = requested {
         return selected(&local, requested);
      }
   } else if let Some(inherited) = inherited {
      if let Some(origin) = updated_channel(&local, inherited, false)? {
         return Ok(origin);
      }
      return installed(&local, inherited, None);
   }
   for home in [crate::home(&local), crate::legacy_home(&local)] {
      if let Some(saved) = saved(&home)? {
         return selected(&local, &saved);
      }
   }
   discover(&local)
}

pub(super) fn resolve(local: &Path, current: u32) -> Result<Origin> {
   let image = env::current_exe().ok();
   let inherited = (current != 1).then(|| env::var_os(MAIN_APP)).flatten();
   let requested = (current == 1)
      .then(|| env::var_os("SUNBIRD_DISCORD").filter(|path| !path.is_empty()))
      .flatten();
   resolve_from(
      local,
      current,
      image.as_deref(),
      inherited.as_deref().map(Path::new),
      requested.as_deref().map(Path::new),
   )
}

#[cfg(test)]
pub(super) fn resolve_for_test(local: &Path) -> Result<Origin> {
   resolve_from(local, 1, None, None, None)
}

#[cfg(test)]
mod tests {
   use super::*;
   use crate::second_client::tests::Fixture;

   fn native(app: &Path, name: &str) -> PathBuf {
      fs::create_dir_all(app).unwrap();
      fs::write(app.join("discord_media.exe"), b"fixture").unwrap();
      let image = app.join(name);
      fs::write(&image, b"fixture").unwrap();
      image
   }

   #[test]
   fn an_observed_custom_app_wins_over_the_saved_default_and_survives_a_peer() {
      let fixture = Fixture::new();
      let local = fixture.0.join("Local");
      let default = local.join(DISCORD).join("app");
      native(&default, "DiscordDevelopment.exe");
      fs::create_dir(crate::home(&local)).unwrap();
      fs::write(
         crate::home(&local).join("discord.txt"),
         default.to_str().unwrap(),
      )
      .unwrap();
      let custom = fixture.0.join("Custom install");
      let image = native(&custom, "Discord.exe");
      let main = resolve_from(&local, 1, Some(&image), None, Some(&default)).unwrap();
      assert!(same(&main.app, &custom.canonicalize().unwrap()));
      assert!(same(
         &main.data,
         &local.canonicalize().unwrap().join(DISCORD)
      ));
      assert_eq!(main.client, "Discord.exe");

      let private = local
         .join(super::super::profiles::PROFILES)
         .join("Native")
         .join("Local")
         .join(DISCORD)
         .join("client");
      let peer_image = native(&private, "DiscordPTB.exe");
      let peer = resolve_from(
         &local,
         2,
         Some(&peer_image),
         Some(&main.app),
         Some(&private),
      )
      .unwrap();
      assert!(same(&peer.app, &main.app));
      assert!(same(&peer.data, &main.data));
      assert_eq!(peer.client, main.client);
   }

   #[test]
   fn a_saved_channel_chooses_the_numeric_build_and_uses_its_own_data_root() {
      let fixture = Fixture::new();
      let channel = fixture.0.join("Programs").join("DiscordCanary");
      native(&channel.join("phoenix-2.0.9"), "DiscordCanary.exe");
      let chosen = channel.join("phoenix-2.0.10");
      let image = native(&chosen, "DiscordCanary.exe");
      fs::write(channel.join("Update.exe"), b"fixture").unwrap();
      fs::write(
         crate::home(&fixture.0).join("discord.txt"),
         channel.to_str().unwrap(),
      )
      .unwrap();

      let origin = resolve_for_test(&fixture.0).unwrap();
      let main = resolve_from(&fixture.0, 1, Some(&image), None, None).unwrap();
      let peer = resolve_from(&fixture.0, 2, None, Some(&main.app), None).unwrap();
      let chosen = chosen.canonicalize().unwrap();
      let channel_data = channel.canonicalize().unwrap().join("phoenix");
      for selected in [origin, main, peer] {
         assert!(same(&selected.app, &chosen));
         assert!(same(&selected.data, &channel_data));
      }
   }

   #[test]
   fn inventory_follows_a_running_build_only_in_the_selected_channel() {
      let fixture = Fixture::new();
      let channel = fixture.0.join("Programs/DiscordCanary");
      let current = channel.join("phoenix-2.0.10");
      let earlier = channel.join("phoenix-2.0.9");
      let wrong = channel.join("phoenix-2.0.8");
      let foreign = fixture.0.join("Programs/Discord/phoenix-2.0.7");
      native(&current, "DiscordCanary.exe");
      native(&earlier, "DiscordDevelopment.exe");
      native(&wrong, "Discord.exe");
      native(&foreign, "Discord.exe");
      fs::write(channel.join("Update.exe"), b"fixture").unwrap();
      let now = current.canonicalize().unwrap();
      let old = earlier.canonicalize().unwrap();
      let lost = wrong.canonicalize().unwrap();
      let foreign = foreign.canonicalize().unwrap();
      let choose = |active: &[&Path]| {
         let selected = resolve_from(&fixture.0, 2, None, Some(&earlier), None).unwrap();
         assert!(same(&selected.app, &now));
         assert!(shares_channel(&selected, &old));
         let starting = crate::second_client::windows::Snapshot::with_client(
            old.join("DiscordDevelopment.exe"),
            crate::second_client::ClientState::Starting,
         );
         assert!(starting.uses_main(&selected));
         let other = crate::second_client::windows::Snapshot::with_client(
            foreign.join("Discord.exe"),
            crate::second_client::ClientState::Open,
         );
         assert!(!other.uses_main(&selected));
         assert!(shares_channel(
            &selected,
            &channel.canonicalize().unwrap().join("phoenix-2.0.5")
         ));
         assert!(!shares_channel(&selected, &foreign));
         assert!(!shares_channel(
            &selected,
            &channel.canonicalize().unwrap().join("app-1.1.1")
         ));
         observed(&fixture.0, selected, |app| {
            let expected = if same(&old, app) {
               "DiscordDevelopment.exe"
            } else {
               "DiscordCanary.exe"
            };
            active
               .iter()
               .any(|path| same(path, app))
               .then_some(expected)
         })
         .app
      };
      assert_eq!(choose(&[&old]), old);
      assert_eq!(choose(&[&old, &now]), now);
      assert_eq!(choose(&[&lost, &foreign]), now);
      assert_eq!(choose(&[]), now);
   }

   #[test]
   fn peers_follow_their_channel_after_an_upgrade_even_if_the_old_build_is_gone() {
      let fixture = Fixture::new();
      let channel = fixture.0.join("Programs").join("DiscordCanary");
      let old = channel.join("phoenix-2.0.9");
      let new = channel.join("phoenix-2.0.10");
      let old_image = native(&old, "DiscordCanary.exe");
      fs::write(channel.join("Update.exe"), b"fixture").unwrap();
      let inherited = resolve_from(&fixture.0, 1, Some(&old_image), None, None)
         .unwrap()
         .app;
      native(&new, "DiscordCanary.exe");
      fs::create_dir(channel.join("phoenix-2.0.11")).unwrap(); // incomplete download
      let check = || {
         for origin in [
            resolve_from(&fixture.0, 2, None, Some(&inherited), None).unwrap(),
            resolve_from(&fixture.0, 1, None, None, Some(&old)).unwrap(),
         ] {
            assert!(same(&origin.app, &new.canonicalize().unwrap()));
            assert!(same(
               &origin.data,
               &channel.canonicalize().unwrap().join("phoenix")
            ));
            assert_eq!(origin.client, "DiscordCanary.exe");
         }
      };
      check();
      fs::rename(&old, channel.join("removed")).unwrap();
      check();
   }

   #[test]
   fn an_unsaved_channel_can_be_the_only_install() {
      let fixture = Fixture::new();
      let local = fixture.0.join("Local");
      let channel = local.join("DiscordPTB");
      let app = channel.join("phoenix-2.0.10");
      fs::create_dir_all(&app).unwrap();
      fs::write(channel.join("Update.exe"), b"fixture").unwrap();
      fs::write(app.join("DiscordPTB.exe"), b"fixture").unwrap();
      fs::write(
         app.join(PACKAGING),
         br#"{"runtime_executable":"DiscordPTB.exe"}"#,
      )
      .unwrap();

      let main = resolve_for_test(&local).unwrap();
      assert!(same(&main.app, &app.canonicalize().unwrap()));
      assert!(same(
         &main.data,
         &channel.canonicalize().unwrap().join("phoenix")
      ));
      assert_eq!(main.client, "DiscordPTB.exe");
   }

   #[test]
   fn unobserved_custom_paths_and_private_peer_sources_are_refused() {
      let fixture = Fixture::new();
      let local = fixture.0.join("Local");
      fs::create_dir(&local).unwrap();
      fs::create_dir(crate::home(&local)).unwrap();
      let outside = fixture.0.join("Other install");
      native(&outside, "Discord.exe");
      fs::write(
         crate::home(&local).join("discord.txt"),
         outside.to_str().unwrap(),
      )
      .unwrap();
      assert_eq!(resolve_for_test(&local).err(), Some(INSTALL));

      let peer_app = local.join("hAlOcOrDpRoFiLeS/Native/Local/DiscordPhoenix/client");
      native(&peer_app, "Discord.exe");
      assert_eq!(
         resolve_from(&local, 2, None, Some(&peer_app), None).err(),
         Some(INSTALL)
      );
      assert_eq!(
         resolve_from(&local, 2, None, Some(&local.join("../Other install")), None).err(),
         Some(INSTALL)
      );
   }

   #[test]
   fn ambiguous_discovery_waits_for_a_choice_and_rejects_linked_executables() {
      let fixture = Fixture::new();
      let second = fixture.0.join("Other Phoenix");
      let image = native(&second, "Discord.exe");
      assert_eq!(resolve_for_test(&fixture.0).err(), Some(INSTALL));
      assert!(resolve_from(&fixture.0, 1, None, None, Some(&second)).is_ok());

      let alias = fixture.0.join("other file");
      fs::hard_link(&image, alias).unwrap();
      assert_eq!(
         resolve_from(&fixture.0, 1, Some(&image), None, None).err(),
         Some(INSTALL)
      );
   }
}
