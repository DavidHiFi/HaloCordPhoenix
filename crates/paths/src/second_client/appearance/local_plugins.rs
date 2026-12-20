//! Review missing local packages from the main profile. This path is only
//! reachable from an explicit confirmation. No account files or permissions
//! are part of a plan and a plan never carries open handles between clicks.
use std::{
   collections::BTreeSet,
   path::Path,
};

use super::{
   super::{
      receipts,
      sources::Catalogues,
   },
   COPY,
   Copies,
   DECK,
   Result,
   choices,
   current,
   object,
   package_ids,
   pending,
   plain,
   prepare_plugins,
   publish_package,
};

const CHANGED: &str = "The plugin list or its switches changed. Review the list again.";

#[derive(Clone, Eq, PartialEq)]
struct Entry {
   file:        String,
   fingerprint: String,
   on:          bool,
}

#[derive(Clone, Eq, PartialEq)]
pub struct LocalPlan {
   number:  u32,
   entries: Vec<Entry>,
}

impl LocalPlan {
   #[must_use]
   pub const fn number(&self) -> u32 {
      self.number
   }

   pub fn files(&self) -> impl ExactSizeIterator<Item = (&str, bool)> + '_ {
      self
         .entries
         .iter()
         .map(|item| (item.file.as_str(), item.on))
   }
}

pub(in crate::second_client) fn review(
   original: &Path,
   dest: &Path,
   number: u32,
   running: &BTreeSet<String>,
) -> Result<LocalPlan> {
   inspect(original, dest, number, running, None)
}

pub(in crate::second_client) fn apply(
   original: &Path,
   dest: &Path,
   plan: &LocalPlan,
   running: &BTreeSet<String>,
) -> Result<usize> {
   inspect(original, dest, plan.number, running, Some(plan)).map(|copied| copied.entries.len())
}

// Keep the validated directories and files open from the final comparison
// through publication. Refuse substitutions or additions since review.
fn inspect(
   original: &Path,
   dest: &Path,
   number: u32,
   running: &BTreeSet<String>,
   approved: Option<&LocalPlan>,
) -> Result<LocalPlan> {
   let guard = |path: &Path| crate::directory_guard(path).map_err(|_| COPY)?.ok_or(COPY);
   let _original = guard(original)?;
   let _dest = guard(dest)?;
   for name in [crate::DATA, crate::LEGACY_DATA] {
      plain(&original.join(name), true)?;
   }
   let home = crate::data_dir(original);
   let _home = guard(&home)?;
   let mut source = Catalogues::read(&home)?;
   let peer = Catalogues::read(dest)?;
   let candidates = pending(&home, dest, "plugins", |id| {
      source.may_import_local(&peer, id)
   })?;
   let mut plan = LocalPlan {
      number,
      entries: Vec::new(),
   };
   if candidates.is_empty() {
      return if approved.is_some_and(|other| other != &plan) {
         Err(CHANGED)
      } else {
         Ok(plan)
      };
   }
   let _source_plugins = guard(&home.join("plugins"))?;
   let _peer_plugins = guard(&dest.join("plugins"))?;
   let local = object(
      current(&dest.join("plugins.json"))?
         .as_deref()
         .unwrap_or(b"{}"),
   )?;
   let main = object(
      current(&home.join("plugins.json"))?
         .as_deref()
         .unwrap_or(b"{}"),
   )?;
   let enabled = choices(&local, "enabled")?;
   let disabled = choices(&local, "disabled")?;
   let off = choices(&main, "disabled")?;
   let mut copies = Copies::new();
   for (from, to) in candidates {
      let file = from.file_name().and_then(|s| s.to_str()).ok_or(COPY)?;
      let id = from.file_stem().and_then(|s| s.to_str()).ok_or(COPY)?;
      if receipts::verified(&from, source.binding(id))?.is_some() {
         continue;
      }
      let package = receipts::local(&from)?;
      let on = !disabled.contains(id)
         && (enabled.contains(id) || (id != DECK && running.contains(id) && !off.contains(id)));
      plan.entries.push(Entry {
         file: file.to_owned(),
         fingerprint: package.fingerprint().to_owned(),
         on,
      });
      source.hold_local(id);
      copies.push((package, to));
   }
   if let Some(approved) = approved {
      if *approved != plan {
         return Err(CHANGED);
      }
      let ids = package_ids(&copies);
      source.prepare(dest, &ids)?;
      prepare_plugins(&home, dest, &ids, true, Some(running))?;
      for (mut package, to) in copies {
         // Deliberately do not mint a catalogue receipt for a local build.
         publish_package(&to, |output| package.write_to(output))?;
      }
   }
   Ok(plan)
}
