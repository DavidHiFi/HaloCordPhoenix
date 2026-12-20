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
const CATALOGUES: [&str; 2] = [
   "https://raw.githubusercontent.com/DavidHiFi/HaloCord-Discord-Phoenix/catalog/index.json",
   "https://raw.githubusercontent.com/DavidHiFi/HaloCord-Sunbird/catalog/index.json",
];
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
}

impl Catalogues {
   pub(super) fn read(home: &Path) -> Result<Self> {
      Ok(Self {
         bindings:   read(&home.join(SOURCES), |bytes| serde_json::from_slice(&bytes))?
            .unwrap_or_default(),
         registered: read(&home.join(REPOS), |bytes| serde_json::from_slice(&bytes))?
            .unwrap_or_default(),
      })
   }

   fn allowed(&self, url: &str) -> bool {
      CATALOGUES.contains(&url) && self.registered.iter().any(|listed| listed == url)
   }

   pub(super) fn manages(&self, id: &str) -> bool {
      self.bindings.get(id).is_some_and(|url| self.allowed(url))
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
      let local_list: Option<Vec<String>> =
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
         if let Some(previous) = local.get(id) {
            if source != Some(previous.as_str()) {
               return Err(CONFLICT);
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

pub(super) fn prepare(home: &Path, dest: &Path, pending: &BTreeSet<&str>) -> Result<()> {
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
