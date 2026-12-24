//! No two offered plugins may claim the same slash command out of the box.
//!
//! Discord keeps the first plugin that asks for a name and refuses the second,
//! so a clash shows up as a command that never appears. A plugin this test
//! can't read fails it too: add how it names its commands to `ELSEWHERE`.

use std::{
   collections::{
      BTreeMap,
      BTreeSet,
   },
   fs,
   path::{
      Path,
      PathBuf,
   },
};

/// Plugins that name their commands through a helper or a table: the text that
/// comes right before each name.
const ELSEWHERE: [(&str, &[&str]); 6] = [
   ("hc-ghost-typing", &["in [\n      (", "      ),\n      ("]),
   ("hc-halo-fake-dms", &["match add("]),
   ("hc-more-commands", &["   spec(", "   face("]),
   ("hc-scheduled-messages", &["(SCHEDULE, ", "(LIST, ", "(SEND_NOW, "]),
   ("hc-spotify-share-commands", &["const NAMES: [&str; 3] = [", "\"track\", ", "\"album\", "]),
   ("hc-text-commands", &[", ANNOIL, ", ", CLAP, ", ", BOLD, "]),
];

fn plugins_dir() -> PathBuf {
   Path::new(env!("CARGO_MANIFEST_DIR")).join("../../plugins")
}

/// The names in `exclude`, which are never offered.
fn excluded(manifest: &str) -> BTreeSet<String> {
   let list = manifest.split_once("\nexclude").map_or("", |(_, rest)| rest);
   let list = list.split_once(']').map_or("", |(list, _)| list);
   list
      .lines()
      .map(|line| line.split('#').next().unwrap_or_default())
      .flat_map(quoted)
      .collect()
}

/// Every string literal in `text`, leaving escapes as they are.
fn quoted(text: &str) -> Vec<String> {
   let mut found = Vec::new();
   let mut rest = text;
   while let Some((_, after)) = rest.split_once('"') {
      let Some((literal, tail)) = literal(after) else { break };
      found.push(literal.to_owned());
      rest = tail;
   }
   found
}

/// Splits just past an opening quote into the literal and what follows it.
fn literal(text: &str) -> Option<(&str, &str)> {
   let mut escaped = false;
   for (at, byte) in text.bytes().enumerate() {
      match byte {
         _ if escaped => escaped = false,
         b'\\' => escaped = true,
         b'"' => return Some((&text[..at], &text[at + 1..])),
         _ => {},
      }
   }
   None
}

fn is_name(text: &str) -> bool {
   (1..=32).contains(&text.len())
      && text.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"-_".contains(&byte))
}

/// The string literal right after each `marker`.
fn after(source: &str, marker: &str) -> Vec<String> {
   source
      .match_indices(marker)
      .filter_map(|(at, _)| source[at + marker.len()..].trim_start().strip_prefix('"'))
      .filter_map(|rest| literal(rest))
      .map(|(name, _)| name.to_owned())
      .filter(|name| is_name(name))
      .collect()
}

/// The literal second argument of each `declare(tag, "name", ..)`, and the name
/// in each `Hook::Tag, "name"` table row.
fn declared(source: &str) -> BTreeSet<String> {
   let calls = ["declare(", "declare_command("];
   let rows = ["Hook::", "Tag::", "Command::", "Cmd::"];
   let second = |marker: &str| -> Vec<String> {
      source
         .match_indices(marker)
         .filter_map(|(at, _)| {
            let (first, rest) = source[at + marker.len()..].split_once(',')?;
            if first.contains(['"', ';', '{']) {
               return None;
            }
            literal(rest.trim_start().strip_prefix('"')?).map(|(name, _)| name.to_owned())
         })
         .filter(|name| is_name(name))
         .collect()
   };
   calls.iter().chain(&rows).flat_map(|marker| second(marker)).collect()
}

/// The defaults of the settings that rename a command.
fn renameable(source: &str) -> Vec<String> {
   source
      .split("#[setting(")
      .skip(1)
      .filter_map(|block| block.split_once(")]"))
      .filter(|(_, field)| field.split(',').next().is_some_and(|field| field.trim_end().ends_with(": String") || field.trim_end().ends_with(" String")))
      .filter_map(|(block, _)| {
         let words = quoted(block).join(" ").to_lowercase();
         let default = block.split_once("default")?.1.trim_start().strip_prefix('=')?;
         let (name, _) = literal(default.trim_start().strip_prefix('"')?)?;
         ((words.contains("command") || words.contains("slash")) && is_name(name)).then(|| name.to_owned())
      })
      .collect()
}

fn commands(plugin: &str, source: &str) -> BTreeSet<String> {
   let mut names: BTreeSet<String> = declared(source).into_iter().chain(renameable(source)).collect();
   if let Some((_, markers)) = ELSEWHERE.iter().find(|(name, _)| *name == plugin) {
      names.extend(markers.iter().flat_map(|marker| after(source, marker)));
   }
   names
}

#[test]
fn no_two_plugins_share_a_command() {
   let dir = plugins_dir();
   let excluded = excluded(&fs::read_to_string(dir.join("Cargo.toml")).expect("plugins/Cargo.toml"));
   let mut owners: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
   let mut unread = Vec::new();
   for entry in fs::read_dir(&dir).expect("plugins folder").flatten() {
      let plugin = entry.file_name().to_string_lossy().into_owned();
      let Ok(mut source) = fs::read_to_string(entry.path().join("src/lib.rs")) else { continue };
      if !plugin.starts_with("hc-") || excluded.contains(&plugin) {
         continue;
      }
      if !source.contains("declare(") && !source.contains("declare_command(") {
         continue;
      }
      source.push_str(&fs::read_to_string(entry.path().join("src/logic.rs")).unwrap_or_default());
      let names = commands(&plugin, &source);
      if names.is_empty() {
         unread.push(plugin.clone());
      }
      for name in names {
         owners.entry(name).or_default().insert(plugin.clone());
      }
   }
   assert!(owners.len() > 100, "only {} commands found, so the reader is broken", owners.len());
   assert!(unread.is_empty(), "add how these name their commands to ELSEWHERE: {unread:?}");
   let shared: Vec<_> = owners.iter().filter(|(_, plugins)| plugins.len() > 1).collect();
   assert!(shared.is_empty(), "more than one plugin claims these commands: {shared:?}");
}

fn set(names: &[&str]) -> BTreeSet<String> {
   names.iter().map(|&name| name.to_owned()).collect()
}

#[test]
fn reads_each_way_of_naming_a_command() {
   assert_eq!(declared("declare(Hook::Go.into(), \"go\", \"Goes\")"), set(&["go"]));
   assert_eq!(declared("declare_command(\n   0,\n   \"petpet\",\n   \"Pat\")"), set(&["petpet"]));
   assert_eq!(declared("for (tag, name) in [(Hook::Mute.into(), \"muteall\")]"), set(&["muteall"]));
   assert!(declared("fn declare() -> Result<(), String> { let a = [1, \"no\"]; }").is_empty());
   let setting = "#[setting(key = \"command\", title = \"Command name\", default = \"vcsearch\")]\n   command: String,\n";
   assert_eq!(renameable(setting), ["vcsearch"]);
   let other = "#[setting(key = \"tone\", title = \"Tone\", default = \"happy\")]\n   tone: String,\n";
   assert!(renameable(other).is_empty());
   assert_eq!(after("   spec(\"mock\", \"wRiTeS\")", "   spec("), ["mock"]);
   assert!(excluded("members = [\"hc-*\"]\nexclude  = [\n   \"hc-a\", # why\n]\n").contains("hc-a"));
}
