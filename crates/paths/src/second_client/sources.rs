//! Preserve update provenance for packages copied into a peer profile.
use std::collections::{
   BTreeMap,
   BTreeSet,
};

use super::{
   COPY,
   Path,
   Result,
   appearance::replace,
   fs,
};

// The on-disk types used by runtime/src/repos.rs.
type Sources = BTreeMap<String, String>;
const SOURCES: &str = "plugin-sources.json";
const REPOS: &str = "repos.json";
use crate::plugin_receipt::CATALOGUES;
const BAD_SOURCES: &str = "Couldn't read the plugin update sources for the new window.";
const CONFLICT: &str = "The plugin update sources for the new window don't match.";

fn read<T>(path: &Path, parse: impl FnOnce(Vec<u8>) -> serde_json::Result<T>) -> Result<Option<T>> {
   let Some(_guard) = crate::file_guard(path).map_err(|_| BAD_SOURCES)? else {
      return Ok(None);
   };
   let bytes = fs::read(path).map_err(|_| BAD_SOURCES)?;
   parse(bytes).map(Some).map_err(|_| BAD_SOURCES)
}

pub(super) struct Catalogues {
   bindings:   Sources,
   registered: Vec<String>,
   explicit:   bool,
}

impl Catalogues {
   pub(super) fn read(home: &Path) -> Result<Self> {
      let repositories: Option<Vec<String>> =
         read(&home.join(REPOS), |bytes| serde_json::from_slice(&bytes))?;
      Ok(Self {
         bindings:   read(&home.join(SOURCES), |bytes| serde_json::from_slice(&bytes))?
            .unwrap_or_default(),
         explicit:   repositories.is_some(),
         registered: repositories.unwrap_or_default(),
      })
   }

   /// Only after comparing a package with the pinned public release. A
   /// user-managed repository list takes priority, including an empty one.
   pub(super) fn recognise_release(&mut self, id: &str) -> bool {
      if let Some(url) = self.binding(id) {
         return self.allowed(url);
      }
      let public = CATALOGUES[0];
      if self.explicit && !self.allowed(public) {
         return false;
      }
      if !self.allowed(public) {
         self.registered.push(public.into());
      }
      self.bindings.insert(id.into(), public.into());
      true
   }

   /// Keep a manually imported plugin out of the site updater. This is
   /// the same empty binding used for an unregistered source.
   pub(super) fn hold_local(&mut self, id: &str) {
      self.bindings.insert(id.into(), String::new());
   }

   pub(super) fn may_import_local(&self, peer: &Self, id: &str) -> bool {
      [self, peer].into_iter().all(|catalogue| {
         catalogue.binding(id).is_none_or(str::is_empty)
            && !catalogue
               .bindings
               .keys()
               .any(|key| key != id && key.eq_ignore_ascii_case(id))
      })
   }

   fn allowed(&self, url: &str) -> bool {
      CATALOGUES.contains(&url) && self.registered.iter().any(|listed| listed == url)
   }

   pub(super) fn binding(&self, id: &str) -> Option<&str> {
      self.bindings.get(id).map(String::as_str)
   }

   /// A missing binding may be a site plugin. It still needs a site receipt.
   /// Skip a private peer binding instead of failing every unrelated copy.
   pub(super) fn candidate(&self, peer: &Self, id: &str) -> bool {
      self.binding(id).is_none_or(|url| self.allowed(url))
         && peer
            .binding(id)
            .is_none_or(|previous| CATALOGUES.contains(&previous))
         && !self
            .bindings
            .keys()
            .chain(peer.bindings.keys())
            .any(|key| key != id && key.eq_ignore_ascii_case(id))
   }

   /// Check the peer after the source of a legacy package has been identified.
   /// A site receipt must never take over an existing catalogue binding.
   pub(super) fn compatible(&self, peer: &Self, id: &str) -> bool {
      peer.binding(id).is_none() || self.binding(id).is_some_and(|url| self.allowed(url))
   }

   /// Prepare bindings before publishing packages. The caller holds the peer
   /// lock and passes exact runtime IDs for packages absent from that peer.
   pub(super) fn prepare(&self, dest: &Path, pending: &BTreeSet<&str>) -> Result<()> {
      if pending.is_empty() {
         return Ok(());
      }
      let sources_path = dest.join(SOURCES);
      let repos_path = dest.join(REPOS);
      let mut local: Sources =
         read(&sources_path, |bytes| serde_json::from_slice(&bytes))?.unwrap_or_default();
      let mut local_list: Option<Vec<String>> =
         read(&repos_path, |bytes| serde_json::from_slice(&bytes))?;

      let folded: BTreeMap<_, _> = pending
         .iter()
         .map(|&id| (id.to_ascii_lowercase(), id))
         .collect();
      if folded.len() != pending.len()
         || self.bindings.keys().chain(local.keys()).any(|id| {
            folded
               .get(&id.to_ascii_lowercase())
               .is_some_and(|&exact| exact != id.as_str())
         })
      {
         return Err(CONFLICT);
      }

      let mut changed = false;
      let mut repositories = BTreeSet::new();
      for &id in pending {
         let source = self.bindings.get(id).map(|url| {
            if self.allowed(url) {
               url.as_str()
            } else {
               // A source-map entry bypasses the site's same-name updates. The
               // runtime only fetches registered HTTPS repos, so an empty value
               // holds the copied package at its seeded version.
               ""
            }
         });
         if let Some(previous) = local.get_mut(id) {
            if source != Some(previous.as_str()) {
               // Only pending (absent) packages reach this point. An
               // interrupted copy may have used the pre-rename public URL.
               // Neither a removed binding nor a private one can be rebound.
               let Some(current) = source.filter(|url| CATALOGUES.contains(url)) else {
                  return Err(CONFLICT);
               };
               if !CATALOGUES.contains(&previous.as_str()) {
                  return Err(CONFLICT);
               }
               if local_list.as_ref().is_some_and(|listed| {
                  listed.contains(previous) && !listed.iter().any(|url| url == current)
               }) {
                  repositories.insert(current);
               }
               current.clone_into(previous);
               changed = true;
            }
         } else if let Some(source) = source {
            local.insert(id.to_owned(), source.to_owned());
            changed = true;
         }
         if local_list.is_none()
            && let Some(repo) = source.filter(|url| !url.is_empty())
         {
            repositories.insert(repo);
         }
      }
      // An established peer owns its repository list, including removals. On a
      // new peer, adding a repo must not reactivate older bindings either.
      for (id, url) in &local {
         if !pending.contains(id.as_str()) {
            repositories.remove(url.as_str());
         }
      }

      // For a renamed catalogue, add the successor before changing the old
      // binding. If writing the list fails, a retry still knows the old URL.
      // An explicit empty list stays empty. Keep the old URL for other users.
      if !repositories.is_empty()
         && let Some(listed) = &mut local_list
      {
         listed.extend(repositories.iter().copied().map(str::to_owned));
         replace(
            &repos_path,
            &serde_json::to_vec_pretty(listed).map_err(|_| COPY)?,
         )?;
         repositories.clear();
      }

      // A retry accepts an identical binding. Publish bindings first so even an
      // interrupted seed cannot leave a published package eligible for
      // fallback.
      if changed {
         replace(
            &sources_path,
            &serde_json::to_vec_pretty(&local).map_err(|_| COPY)?,
         )?;
      }
      if !repositories.is_empty() {
         replace(
            &repos_path,
            &serde_json::to_vec_pretty(&repositories).map_err(|_| COPY)?,
         )?;
      }
      Ok(())
   }
}

#[cfg(test)]
fn prepare(home: &Path, dest: &Path, pending: &BTreeSet<&str>) -> Result<()> {
   if pending.is_empty() {
      return Ok(());
   }
   Catalogues::read(home)?.prepare(dest, pending)
}

#[cfg(test)]
mod tests {
   use super::*;
   use crate::second_client::tests::Fixture;

   fn profiles(fixture: &Fixture) -> (std::path::PathBuf, std::path::PathBuf) {
      let home = fixture.0.join("source-metadata");
      let peer = fixture.0.join("peer-metadata");
      fs::create_dir(&home).unwrap();
      fs::create_dir(&peer).unwrap();
      (home, peer)
   }

   #[test]
   fn preserves_only_referenced_public_catalogues() {
      let fixture = Fixture::new();
      let (home, peer) = profiles(&fixture);
      let public = CATALOGUES[0];
      let unused = CATALOGUES[1];
      let private = "https://account.invalid/a/private-path/index.json?key=fake";
      let input = BTreeMap::from([("new", public), ("other", unused), ("private", private)]);
      fs::write(home.join(SOURCES), serde_json::to_vec(&input).unwrap()).unwrap();
      fs::write(
         home.join(REPOS),
         serde_json::to_vec(&[unused, private, public]).unwrap(),
      )
      .unwrap();
      let pending = BTreeSet::from(["new", "private", "bundled"]);

      prepare(&home, &peer, &pending).unwrap();
      let bindings = fs::read(peer.join(SOURCES)).unwrap();
      let expected = Sources::from([
         ("new".into(), public.into()),
         ("private".into(), String::new()),
      ]);
      assert_eq!(
         serde_json::from_slice::<Sources>(&bindings).unwrap(),
         expected
      );
      let repos = fs::read(peer.join(REPOS)).unwrap();
      assert_eq!(serde_json::from_slice::<Vec<String>>(&repos).unwrap(), [
         public
      ]);
      prepare(&home, &peer, &pending).unwrap();
      assert_eq!(fs::read(peer.join(SOURCES)).unwrap(), bindings);
      assert_eq!(fs::read(peer.join(REPOS)).unwrap(), repos);
   }

   #[test]
   fn interrupted_legacy_copy_resumes_only_with_the_inferred_catalogue() {
      let fixture = Fixture::new();
      let (home, peer) = profiles(&fixture);
      let mut source = Catalogues::read(&home).unwrap();
      assert!(source.recognise_release("old"));
      source.prepare(&peer, &BTreeSet::from(["old"])).unwrap();
      let dest = Catalogues::read(&peer).unwrap();
      let mut retry = Catalogues::read(&home).unwrap();
      assert!(retry.candidate(&dest, "old"));
      assert!(!retry.compatible(&dest, "old"));
      assert!(retry.recognise_release("old"));
      assert!(retry.compatible(&dest, "old"));
      fs::write(home.join(REPOS), b"[]").unwrap();
      let mut opted_out = Catalogues::read(&home).unwrap();
      assert!(!opted_out.recognise_release("old"));
      assert!(!opted_out.compatible(&dest, "old"));
   }

   #[test]
   fn respects_existing_and_removed_repository_choices() {
      let fixture = Fixture::new();
      let (home, peer) = profiles(&fixture);
      let active = CATALOGUES[0];
      let removed = CATALOGUES[1];
      let input = BTreeMap::from([("active", active), ("removed", removed)]);
      fs::write(home.join(SOURCES), serde_json::to_vec(&input).unwrap()).unwrap();
      fs::write(home.join(REPOS), serde_json::to_vec(&[active]).unwrap()).unwrap();
      let existing = b"{\"local\":\"https://example.invalid/index.json\"}";
      fs::write(peer.join(SOURCES), existing).unwrap();
      let listed = serde_json::to_vec(&[removed]).unwrap();
      fs::write(peer.join(REPOS), &listed).unwrap();

      let from = Catalogues::read(&home).unwrap();
      let to = Catalogues::read(&peer).unwrap();
      assert!(from.candidate(&to, "active"));
      assert!(!from.candidate(&to, "removed"));
      prepare(&home, &peer, &BTreeSet::from(["active", "removed"])).unwrap();
      let result: Sources = serde_json::from_slice(&fs::read(peer.join(SOURCES)).unwrap()).unwrap();
      assert_eq!(result["active"], active);
      assert_eq!(result["removed"], "");
      assert_eq!(result["local"], "https://example.invalid/index.json");
      assert_eq!(fs::read(peer.join(REPOS)).unwrap(), listed);
   }

   #[test]
   fn does_not_reactivate_an_existing_package_when_the_peer_list_is_missing() {
      let fixture = Fixture::new();
      let (home, peer) = profiles(&fixture);
      let public = CATALOGUES[0];
      let incoming = BTreeMap::from([("new", public)]);
      let local = BTreeMap::from([("existing", public)]);
      fs::write(home.join(SOURCES), serde_json::to_vec(&incoming).unwrap()).unwrap();
      fs::write(home.join(REPOS), serde_json::to_vec(&[public]).unwrap()).unwrap();
      fs::write(peer.join(SOURCES), serde_json::to_vec(&local).unwrap()).unwrap();

      prepare(&home, &peer, &BTreeSet::from(["new"])).unwrap();
      let result: Sources = serde_json::from_slice(&fs::read(peer.join(SOURCES)).unwrap()).unwrap();
      assert_eq!(result["new"], public);
      assert_eq!(result["existing"], public);
      assert!(!peer.join(REPOS).exists());
   }

   #[test]
   fn rejects_conflicting_bindings_and_case_aliases_without_writes() {
      let fixture = Fixture::new();
      let (home, peer) = profiles(&fixture);
      let input = BTreeMap::from([("copied", CATALOGUES[0])]);
      fs::write(home.join(SOURCES), serde_json::to_vec(&input).unwrap()).unwrap();
      fs::write(home.join(REPOS), serde_json::to_vec(&CATALOGUES).unwrap()).unwrap();
      for local in [
         br#"{"stale":"https://example.invalid/index.json"}"#.as_slice(),
         br#"{"Stale":""}"#,
      ] {
         fs::write(peer.join(SOURCES), local).unwrap();
         assert_eq!(
            prepare(&home, &peer, &BTreeSet::from(["copied", "stale"])),
            Err(CONFLICT)
         );
         assert_eq!(fs::read(peer.join(SOURCES)).unwrap(), local);
         assert!(!peer.join(REPOS).exists());
      }
   }

   #[test]
   fn rejects_malformed_metadata_before_writing() {
      let fixture = Fixture::new();
      let (home, peer) = profiles(&fixture);
      let input = BTreeMap::from([("plugin", CATALOGUES[0])]);
      fs::write(home.join(SOURCES), serde_json::to_vec(&input).unwrap()).unwrap();
      fs::write(home.join(REPOS), b"[{}]").unwrap();
      let pending = BTreeSet::from(["plugin"]);
      assert_eq!(prepare(&home, &peer, &pending), Err(BAD_SOURCES));
      assert!(!peer.join(SOURCES).exists());
      fs::write(home.join(REPOS), serde_json::to_vec(&CATALOGUES).unwrap()).unwrap();
      fs::write(peer.join(SOURCES), br#"{"plugin":null}"#).unwrap();
      assert_eq!(prepare(&home, &peer, &pending), Err(BAD_SOURCES));
      assert_eq!(fs::read(peer.join(SOURCES)).unwrap(), br#"{"plugin":null}"#);
      assert!(!peer.join(REPOS).exists());
   }

   #[test]
   fn retry_after_rename_keeps_enabled_and_removed_catalogues_distinct() {
      let [new, old] = CATALOGUES;
      for (initial, expected) in [(vec![old], vec![old, new]), (vec![], vec![])] {
         let fixture = Fixture::new();
         let (home, peer) = profiles(&fixture);
         for (dir, repo) in [(&home, new), (&peer, old)] {
            fs::write(
               dir.join(SOURCES),
               serde_json::to_vec(&BTreeMap::from([("a", repo)])).unwrap(),
            )
            .unwrap();
         }
         fs::write(home.join(REPOS), serde_json::to_vec(&[new]).unwrap()).unwrap();
         fs::write(peer.join(REPOS), serde_json::to_vec(&initial).unwrap()).unwrap();
         for _ in 0..2 {
            prepare(&home, &peer, &BTreeSet::from(["a"])).unwrap();
            let copied = Catalogues::read(&peer).unwrap();
            assert_eq!(copied.binding("a"), Some(new));
            assert_eq!(copied.registered, expected);
         }
      }
   }

   #[test]
   fn retries_after_repository_publication_fails() {
      let fixture = Fixture::new();
      let (home, peer) = profiles(&fixture);
      let input = BTreeMap::from([("plugin", CATALOGUES[0])]);
      fs::write(home.join(SOURCES), serde_json::to_vec(&input).unwrap()).unwrap();
      fs::write(home.join(REPOS), serde_json::to_vec(&CATALOGUES).unwrap()).unwrap();
      let pending = BTreeSet::from(["plugin"]);
      let blocked = peer.join(REPOS).with_added_extension("seed-next");
      fs::create_dir(&blocked).unwrap();
      assert!(prepare(&home, &peer, &pending).is_err());
      assert!(peer.join(SOURCES).is_file());
      assert!(!peer.join(REPOS).exists());
      fs::remove_dir(blocked).unwrap();
      prepare(&home, &peer, &pending).unwrap();
      assert!(peer.join(REPOS).is_file());
   }
}
