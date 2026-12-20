//! Review missing local packages from the main profile. This path is only
//! reachable from an explicit confirmation. No account files or permissions
//! are part of a plan and a plan never carries open handles between clicks.
use std::{
   collections::BTreeMap,
   path::Path,
};

use super::{
   super::{
      receipts,
      sources::Catalogues,
   },
   COPY,
   Copies,
   PluginSettings,
   Result,
   Switches,
   package_ids,
   pending,
   plain,
   publish_package,
   write_plugins,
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
   inspect_default: fn(&str, &[u8]) -> Option<bool>,
) -> Result<LocalPlan> {
   inspect(original, dest, number, inspect_default, None)
}

pub(in crate::second_client) fn apply(
   original: &Path,
   dest: &Path,
   plan: &LocalPlan,
   inspect_default: fn(&str, &[u8]) -> Option<bool>,
) -> Result<usize> {
   inspect(original, dest, plan.number, inspect_default, Some(plan))
      .map(|copied| copied.entries.len())
}

// Keep the validated directories and files open from the final comparison
// through publication. Refuse substitutions or additions since review.
fn inspect(
   original: &Path,
   dest: &Path,
   number: u32,
   inspect_default: fn(&str, &[u8]) -> Option<bool>,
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
   crate::second_client::require_saved(&home)?;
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
   let settings = PluginSettings::read(&home, dest)?;
   let peer_choices = Switches::read(&settings.local)?;
   let main_choices = Switches::read(&settings.source)?;
   let mut defaults = BTreeMap::new();
   let mut copies = Copies::new();
   for (from, to) in candidates {
      let file = from.file_name().and_then(|s| s.to_str()).ok_or(COPY)?;
      let id = from.file_stem().and_then(|s| s.to_str()).ok_or(COPY)?;
      let Some(mut package) = receipts::local(&from, source.binding(id))? else {
         continue;
      };
      let on = match peer_choices.saved(id).or_else(|| main_choices.incoming(id)) {
         Some(choice) => choice,
         None => {
            let default = package.local_default(file, inspect_default)?;
            defaults.insert(id.to_owned(), default);
            default
         }
      };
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
      write_plugins(dest, &ids, true, settings, &defaults)?;
      for (mut package, to) in copies {
         // Deliberately do not mint a catalogue receipt for a local build.
         publish_package(&to, |output| package.write_to(output))?;
      }
   }
   Ok(plan)
}
