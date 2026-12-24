//! `cargo hcs parity`: compares every port with the source of the plugin it came from.
//!
//! It reads the settings, defaults, choices, slash commands, menu rows and buttons the
//! original declares and lists what the port lacks. It cannot prove that a port behaves
//! the same, only that nothing the original offers has gone missing unnoticed.

use std::{
   collections::{BTreeMap, BTreeSet},
   fmt::Write as _,
   fs,
   path::{Path, PathBuf},
};

use crate::{Result, name, plugin_folders, quiet, run, value};

const SOURCES: &str = "docs/parity/originals.tsv";
const BASELINE: &str = "docs/parity/baseline.tsv";
const RECORD: &str = "parity.tsv";

/// Where each project keeps its plugins, in the order a port's `source` prefers them.
const PLACES: &[(&str, &str)] = &[
   ("TestCord", "TestCord/src/testcordplugins"),
   ("Equicord", "Equicord/src/equicordplugins"),
   ("Vencord", "Vencord/src/plugins"),
   ("TestCord", "TestCord/src/equicordplugins"),
   ("TestCord", "TestCord/src/plugins"),
   ("Equicord", "Equicord/src/plugins"),
];

#[derive(Clone, Debug, Default, PartialEq)]
struct Setting {
   key: String,
   /// The default as plain text, or nothing when it is worked out while running.
   default: Option<String>,
   choices: Vec<String>,
   /// Set when a port's own words say the number is in seconds.
   seconds: bool,
}

#[derive(Debug, Default, PartialEq)]
struct Offer {
   settings: Vec<Setting>,
   commands: Vec<String>,
   rows: Vec<String>,
   buttons: Vec<&'static str>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Gap {
   kind: &'static str,
   item: String,
   detail: String,
}

struct Compared {
   plugin: String,
   original: Option<PathBuf>,
   gaps: Vec<Gap>,
   accepted: usize,
   stale: Vec<String>,
}

pub fn parity(root: &Path, args: &[String]) -> Result {
   let (mut check, mut write) = (false, false);
   let mut wanted = Vec::new();
   for arg in args {
      match arg.as_str() {
         "--check" => check = true,
         "--write" => write = true,
         flag if flag.starts_with("--") => return Err(format!("parity has no {flag}")),
         plugin => wanted.push(plugin.to_owned()),
      }
   }
   if (check || write) && !wanted.is_empty() {
      return Err("--check and --write cover every plugin, so name none".to_owned());
   }
   let originals = fetch(root)?;
   let known = catalogue(&originals);
   let mut compared = Vec::new();
   for (dir, manifest) in plugin_folders(root) {
      let plugin = name(&dir);
      if manifest.is_empty() || !(wanted.is_empty() || wanted.contains(&plugin)) {
         continue;
      }
      compared.push(compare_plugin(&dir, &manifest, &known));
   }
   if let Some(missing) = wanted
      .iter()
      .find(|want| !compared.iter().any(|one| &one.plugin == *want))
   {
      return Err(format!("no plugin called {missing}"));
   }
   if write {
      let path = root.join(BASELINE);
      fs::write(&path, baseline_text(&compared))
         .map_err(|err| format!("{}: {err}", path.display()))?;
      println!("hcs: wrote {BASELINE}");
   } else if !check {
      print!("{}", markdown(&compared, &originals));
   }
   if check {
      let text =
         fs::read_to_string(root.join(BASELINE)).map_err(|err| format!("{BASELINE}: {err}"))?;
      let worse = regressions(&compared, &baseline(&text));
      if !worse.is_empty() {
         return Err(format!(
            "these ports fell further behind their originals:\n{}",
            worse.join("\n")
         ));
      }
      println!("hcs: no port fell further behind its original");
   }
   Ok(())
}

/// Brings each project in `originals.tsv` to its pinned commit under `target/originals`.
fn fetch(root: &Path) -> Result<PathBuf> {
   let dir = root.join("target").join("originals");
   let text = fs::read_to_string(root.join(SOURCES)).map_err(|err| format!("{SOURCES}: {err}"))?;
   for row in rows(&text) {
      let [project, url, commit] = row[..] else {
         return Err(format!(
            "{SOURCES}: a row needs a name, an address and a commit"
         ));
      };
      let at = dir.join(project);
      let mark = dir.join(format!("{project}.commit"));
      if at.join("src").is_dir() && fs::read_to_string(&mark).is_ok_and(|had| had == commit) {
         continue;
      }
      fs::create_dir_all(&at).map_err(|err| format!("{}: {err}", at.display()))?;
      let git = |args: &[&str]| {
         run(
            quiet("git").arg("-C").arg(&at).args(args),
            &format!("git, for {project}"),
         )
      };
      if !at.join(".git").exists() {
         git(&["init", "--quiet"])?;
      }
      git(&[
         "-c",
         "http.lowSpeedLimit=100",
         "-c",
         "http.lowSpeedTime=30",
         "fetch",
         "--quiet",
         "--depth",
         "1",
         url,
         commit,
      ])?;
      git(&["checkout", "--quiet", "--force", "FETCH_HEAD"])?;
      fs::write(&mark, commit).map_err(|err| format!("{}: {err}", mark.display()))?;
   }
   Ok(dir)
}

/// The tab-separated rows of a file, without blank lines and `#` comments.
fn rows(text: &str) -> impl Iterator<Item = Vec<&str>> {
   text
      .lines()
      .filter(|line| !line.trim().is_empty() && !line.starts_with('#'))
      .map(|line| line.split('\t').map(str::trim).collect())
}

/// Letters and digits only, in lower case: `hc-better-invites` and `betterInvites` meet here.
fn plain_name(text: &str) -> String {
   text
      .chars()
      .filter(char::is_ascii_alphanumeric)
      .map(|ch| ch.to_ascii_lowercase())
      .collect()
}

/// Every original plugin, as its place in `PLACES`, its plain name and its path.
fn catalogue(originals: &Path) -> Vec<(usize, String, PathBuf)> {
   let mut found = Vec::new();
   for (place, (_, path)) in PLACES.iter().enumerate() {
      let Ok(entries) = fs::read_dir(originals.join(path)) else {
         continue;
      };
      for path in entries.flatten().map(|entry| entry.path()) {
         let file = name(&path);
         let stem = file.split('.').next().unwrap_or_default();
         if !stem.is_empty() && !stem.starts_with('_') {
            let called = plain_name(&declared_name(&path).unwrap_or_default());
            let folder = plain_name(stem);
            if !(called.is_empty() || called == folder) {
               found.push((place, called, path.clone()));
            }
            found.push((place, folder, path));
         }
      }
   }
   found.sort();
   found
}

/// The name an original gives itself, which is not always its folder's.
fn declared_name(path: &Path) -> Option<String> {
   let text = ["", "index.tsx", "index.ts"].iter().find_map(|file| {
      let file = if file.is_empty() {
         path.to_owned()
      } else {
         path.join(file)
      };
      fs::read_to_string(file).ok()
   })?;
   let start = after(&text, "definePlugin(").next()?;
   let open = start + text[start..].find('{')?;
   field(&fields(body(&text, open)?, ':'), "name").and_then(literal)
}

/// The original a port names with `original = "..."`, or the one that shares its name.
fn find_original(
   plugin: &str,
   manifest: &str,
   known: &[(usize, String, PathBuf)],
) -> Option<PathBuf> {
   let source = value(manifest, "source").unwrap_or_default();
   let short = plugin.strip_prefix("hc-").unwrap_or(plugin);
   let names = match value(manifest, "original") {
      Some(named) if named == "none" => return None,
      Some(named) => vec![plain_name(&named)],
      None => vec![
         plain_name(short),
         plain_name(short.strip_prefix("halo-").unwrap_or(short)),
      ],
   };
   names.iter().find_map(|want| {
      known
         .iter()
         .filter(|(_, have, _)| have == want)
         .min_by_key(|(place, ..)| (PLACES[*place].0 != source, *place))
         .map(|(.., path)| path.clone())
   })
}

fn compare_plugin(dir: &Path, manifest: &str, known: &[(usize, String, PathBuf)]) -> Compared {
   let plugin = name(dir);
   let record = fs::read_to_string(dir.join(RECORD)).unwrap_or_default();
   let Some(original) = find_original(&plugin, manifest, known) else {
      return Compared {
         plugin,
         original: None,
         gaps: Vec::new(),
         accepted: 0,
         stale: Vec::new(),
      };
   };
   let theirs = offered(&source_text(&original, &["ts", "tsx"]));
   let script = !dir.join("src").is_dir();
   let ours = if script {
      source_text(dir, &["js"])
   } else {
      source_text(&dir.join("src"), &["rs"])
   };
   let settings = if script {
      declared(&ours, "settings.define(")
   } else {
      rust_settings(&ours)
   };
   let (gaps, accepted, stale) = settle(gaps(&theirs, &settings, &ours, &record), &record);
   Compared {
      plugin,
      original: Some(original),
      gaps,
      accepted,
      stale,
   }
}

/// The text of every file with one of these endings, in name order.
fn source_text(path: &Path, endings: &[&str]) -> String {
   if path.is_file() {
      return fs::read_to_string(path).unwrap_or_default();
   }
   let Ok(entries) = fs::read_dir(path) else {
      return String::new();
   };
   let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
   paths.sort();
   let mut text = String::new();
   for path in paths {
      let wanted = path
         .extension()
         .is_some_and(|ending| endings.iter().any(|one| ending == *one));
      if path.is_dir() || wanted {
         text.push_str(&source_text(&path, endings));
         text.push('\n');
      }
   }
   text
}

/// The index after the string, comment or regular expression that starts at `at`.
fn skip(bytes: &[u8], at: usize) -> Option<usize> {
   let rest = &bytes[at..];
   if rest.starts_with(b"//") {
      return Some(
         at + rest
            .iter()
            .position(|&byte| byte == b'\n')
            .unwrap_or(rest.len()),
      );
   }
   if rest.starts_with(b"/*") {
      let end = rest.windows(2).skip(2).position(|pair| pair == b"*/");
      return Some(end.map_or(bytes.len(), |end| at + end + 4));
   }
   let quote = *rest.first()?;
   let before = bytes[..at].trim_ascii_end();
   let regex = quote == b'/'
      && (before.ends_with(b"=>")
         || before.ends_with(b"return")
         || before
            .last()
            .is_none_or(|byte| b"(,=:[!&|?{;".contains(byte)));
   if !(regex || matches!(quote, b'"' | b'\'' | b'`')) {
      return None;
   }
   let mut index = at + 1;
   let mut class = false;
   while index < bytes.len() {
      match bytes[index] {
         b'\\' => index += 1,
         // An apostrophe in JSX text opens no string, and only backticks span lines.
         b'\n' if quote != b'`' => return None,
         b'[' if regex => class = true,
         b']' if regex => class = false,
         byte if byte == quote && !class => return Some(index + 1),
         _ => {}
      }
      index += 1;
   }
   None
}

/// The body of the bracket that opens at `open`, without its brackets.
fn body(text: &str, open: usize) -> Option<&str> {
   let bytes = text.as_bytes();
   let (mut at, mut depth) = (open, 0_usize);
   while at < bytes.len() {
      if let Some(next) = skip(bytes, at) {
         at = next;
         continue;
      }
      match bytes[at] {
         b'{' | b'[' | b'(' => depth += 1,
         b'}' | b']' | b')' => {
            depth = depth.checked_sub(1)?;
            if depth == 0 {
               return text.get(open + 1..at);
            }
         }
         _ => {}
      }
      at += 1;
   }
   None
}

/// `text` cut at the commas that sit outside every bracket, comments dropped from each start.
fn parts(text: &str) -> Vec<&str> {
   let bytes = text.as_bytes();
   let (mut at, mut from, mut depth) = (0, 0, 0_usize);
   let mut found = Vec::new();
   while at < bytes.len() {
      if let Some(next) = skip(bytes, at) {
         at = next;
         continue;
      }
      match bytes[at] {
         b'{' | b'[' | b'(' => depth += 1,
         b'}' | b']' | b')' => depth = depth.saturating_sub(1),
         b',' if depth == 0 => {
            found.push(&text[from..at]);
            from = at + 1;
         }
         _ => {}
      }
      at += 1;
   }
   found.push(&text[from..]);
   found
      .into_iter()
      .map(uncomment)
      .filter(|part| !part.is_empty())
      .collect()
}

fn uncomment(mut text: &str) -> &str {
   loop {
      text = text.trim();
      if !(text.starts_with("//") || text.starts_with("/*")) {
         return text;
      }
      text = skip(text.as_bytes(), 0)
         .and_then(|end| text.get(end..))
         .unwrap_or_default();
   }
}

/// The named fields of an object or attribute body. `mark` divides a name from its value.
fn fields(text: &str, mark: char) -> Vec<(&str, &str)> {
   parts(text)
      .into_iter()
      .filter_map(|part| part.split_once(mark))
      .map(|(key, value)| (key.trim().trim_matches(['"', '\'']), uncomment(value)))
      .filter(|(key, _)| {
         !key.is_empty()
            && key
               .chars()
               .all(|ch| ch.is_ascii_alphanumeric() || "_$-".contains(ch))
      })
      .collect()
}

fn field<'text>(fields: &[(&'text str, &'text str)], key: &str) -> Option<&'text str> {
   fields
      .iter()
      .find(|(name, _)| *name == key)
      .map(|(_, value)| *value)
}

/// A written-out value as plain text: strings lose their quotes, `75.0` and `75` agree.
/// Anything worked out while running gives nothing.
fn literal(text: &str) -> Option<String> {
   let text = text.trim();
   let text = text.split(" as ").next().unwrap_or(text).trim();
   if matches!(text, "true" | "false") {
      return Some(text.to_owned());
   }
   let first = text.chars().next()?;
   if matches!(first, '"' | '\'' | '`') {
      let end = skip(text.as_bytes(), 0)?;
      let inner = text.get(1..end - 1)?;
      return (end == text.len() && !(first == '`' && inner.contains("${")))
         .then(|| unescaped(inner));
   }
   text
      .replace('_', "")
      .parse::<f64>()
      .ok()
      .map(|number| number.to_string())
}

/// What a quoted string says once its escapes are read. Both languages share these escapes.
fn unescaped(text: &str) -> String {
   let mut said = String::new();
   let mut rest = text;
   while let Some((before, after)) = rest.split_once('\\') {
      said.push_str(before);
      let mut chars = after.chars();
      let Some(kind) = chars.next() else {
         return said;
      };
      rest = chars.as_str();
      let code = match kind {
         'n' => {
            said.push('\n');
            continue;
         }
         't' => {
            said.push('\t');
            continue;
         }
         // A Rust string that goes on in the next line drops the indent.
         '\n' | '\r' => {
            rest = rest.trim_start();
            continue;
         }
         'u' if rest.starts_with('{') => rest[1..].split_once('}'),
         'u' => rest.split_at_checked(4),
         'x' => rest.split_at_checked(2),
         other => {
            said.push(other);
            continue;
         }
      };
      let read = code.and_then(|(code, after)| {
         Some((char::from_u32(u32::from_str_radix(code, 16).ok()?)?, after))
      });
      if let Some((ch, after)) = read {
         said.push(ch);
         rest = after;
      }
   }
   said + rest
}

/// Every string a Rust source writes out, without those in comments.
fn strings(text: &str) -> Vec<String> {
   let bytes = text.as_bytes();
   let mut found = Vec::new();
   let mut at = 0;
   while at < bytes.len() {
      let rest = &bytes[at..];
      if rest.starts_with(b"r\"") || rest.starts_with(b"r#") {
         let hashes = rest[1..].iter().take_while(|&&byte| byte == b'#').count();
         let open = at + 1 + hashes;
         if bytes.get(open) == Some(&b'"') {
            let end = format!("\"{}", "#".repeat(hashes));
            let Some(length) = text[open + 1..].find(&end) else {
               break;
            };
            found.push(text[open + 1..open + 1 + length].to_owned());
            at = open + 1 + length + end.len();
            continue;
         }
      }
      at = match bytes[at] {
         b'/' if rest.starts_with(b"//") || rest.starts_with(b"/*") => {
            skip(bytes, at).unwrap_or(at + 1)
         }
         // A character, not a lifetime: '"' must not open a string.
         b'\'' if rest.starts_with(b"'\"'") => at + 3,
         b'\'' if rest.starts_with(b"'\\") => at + 3,
         b'"' => {
            let mut end = at + 1;
            while end < bytes.len() && bytes[end] != b'"' {
               end += if bytes[end] == b'\\' { 2 } else { 1 };
            }
            found.push(unescaped(text.get(at + 1..end).unwrap_or_default()));
            end + 1
         }
         _ => at + 1,
      };
   }
   found
}

/// `literal`, following one `const NAME = value` in the same source.
fn resolved(text: &str, all: &str) -> Option<String> {
   literal(text).or_else(|| {
      let name = text.trim();
      if name.is_empty()
         || !name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
      {
         return None;
      }
      let rest = all.split_once(&format!("const {name}"))?.1;
      let rest = rest.split_once('=')?.1;
      literal(rest.split([';', '\n']).next()?)
   })
}

/// Every place `mark` occurs in `text`, as the index just after it.
fn after<'text>(text: &'text str, mark: &'text str) -> impl Iterator<Item = usize> + 'text {
   text.match_indices(mark).map(move |(at, _)| at + mark.len())
}

/// The settings in every `<opening>{ ... })` object of a script.
fn declared(text: &str, opening: &str) -> Vec<Setting> {
   let mut found: Vec<Setting> = Vec::new();
   for start in after(text, opening) {
      let gap = text[start..].len() - text[start..].trim_start().len();
      if !text[start + gap..].starts_with('{') {
         continue;
      }
      let Some(object) = body(text, start + gap) else {
         continue;
      };
      for (key, spec) in fields(object, ':') {
         let Some(inner) = spec.starts_with('{').then(|| body(spec, 0)).flatten() else {
            continue;
         };
         let spec = fields(inner, ':');
         let kind = field(&spec, "type").unwrap_or_default();
         let drawn = kind.ends_with(".COMPONENT") || kind.ends_with(".CUSTOM");
         if drawn
            || field(&spec, "hidden") == Some("true")
            || found.iter().any(|one| one.key == key)
         {
            continue;
         }
         let mut default = field(&spec, "default").and_then(|value| resolved(value, text));
         if field(&spec, "default").is_none() && kind.ends_with(".BOOLEAN") {
            default = Some("false".to_owned());
         }
         let mut choices = Vec::new();
         if let Some(list) = field(&spec, "options")
            .filter(|list| list.starts_with('['))
            .and_then(|list| body(list, 0))
         {
            for option in parts(list) {
               let Some(option) = option.starts_with('{').then(|| body(option, 0)).flatten() else {
                  continue;
               };
               let option = fields(option, ':');
               let Some(value) = field(&option, "value").and_then(|value| resolved(value, text))
               else {
                  continue;
               };
               if field(&option, "default") == Some("true") {
                  default = Some(value.clone());
               }
               choices.push(value);
            }
         }
         found.push(Setting {
            key: key.to_owned(),
            default,
            choices,
            seconds: false,
         });
      }
   }
   found
}

/// What an original declares to its user.
fn offered(text: &str) -> Offer {
   let mut offer = Offer {
      settings: declared(text, "definePluginSettings("),
      ..Offer::default()
   };
   for start in after(text, "commands: [") {
      for command in parts(body(text, start - 1).unwrap_or_default()) {
         let Some(inner) = command.starts_with('{').then(|| body(command, 0)).flatten() else {
            continue;
         };
         if let Some(name) = field(&fields(inner, ':'), "name").and_then(literal) {
            offer.commands.push(name);
         }
      }
   }
   for mark in [
      "<Menu.MenuItem",
      "<Menu.MenuCheckboxItem",
      "<Menu.MenuRadioItem",
   ] {
      for start in after(text, mark) {
         let tag = text[start..].split("/>").next().unwrap_or_default();
         let tag = tag.split("<Menu.").next().unwrap_or_default();
         if let Some(label) = tag.split_once("label=").and_then(|(_, rest)| quoted(rest)) {
            offer.rows.push(label);
         }
      }
   }
   for (button, marks) in [
      ("message box", ["chatBarButton", "ChatBarButton"]),
      ("message", ["messagePopoverButton", "MessagePopoverButton"]),
   ] {
      if marks.iter().any(|mark| text.contains(mark)) {
         offer.buttons.push(button);
      }
   }
   for list in [&mut offer.commands, &mut offer.rows] {
      list.sort();
      list.dedup();
   }
   offer
}

/// The string at the start of `text`, bare or in JSX braces.
fn quoted(text: &str) -> Option<String> {
   let text = text.strip_prefix('{').unwrap_or(text).trim_start();
   let end = matches!(text.as_bytes().first(), Some(b'"' | b'\'' | b'`'))
      .then(|| skip(text.as_bytes(), 0))
      .flatten()?;
   literal(&text[..end])
}

/// The settings a Rust port declares with `#[setting(...)]`.
fn rust_settings(text: &str) -> Vec<Setting> {
   after(text, "#[setting(")
      .filter_map(|start| {
         let spec = fields(body(text, start - 1)?, '=');
         let key = field(&spec, "key").and_then(literal)?;
         let written = field(&spec, "default");
         let rest = text[start..].split_once(")]").map_or("", |(_, rest)| rest);
         let of = rest
            .split_once(':')
            .map_or("", |(_, rest)| rest)
            .split(',')
            .next()
            .unwrap_or_default()
            .trim();
         let default = match written {
            Some(value) => {
               resolved(value.trim_end_matches(".to_owned()"), text).or_else(|| choice(value, text))
            }
            None if of == "bool" => Some("false".to_owned()),
            None if of == "String" => Some(String::new()),
            None => None,
         };
         let words = ["title", "description"]
            .into_iter()
            .filter_map(|part| field(&spec, part))
            .collect::<String>()
            .to_lowercase();
         Some(Setting {
            key,
            default,
            choices: choices(of, text),
            seconds: words.contains("second")
               && !words.contains("millisecond")
               && !words.contains("(ms)"),
         })
      })
      .collect()
}

/// The saved values of the `sunbird_sdk::Choice` enum called `name`, with their variants.
fn variants(name: &str, text: &str) -> Vec<(String, String)> {
   let Some(at) =
      after(text, &format!("enum {name}")).find(|&at| text[at..].trim_start().starts_with('{'))
   else {
      return Vec::new();
   };
   let open = at + text[at..].find('{').unwrap_or_default();
   let list = body(text, open).unwrap_or_default();
   after(list, "#[choice(")
      .filter_map(|start| {
         let saved = field(&fields(body(list, start - 1)?, '='), "value").and_then(literal)?;
         let mut variant = list[start..].split_once(")]")?.1.trim_start();
         while let Some(rest) = variant.strip_prefix("#[") {
            variant = rest.split_once(']')?.1.trim_start();
         }
         let variant: String = variant
            .chars()
            .take_while(char::is_ascii_alphanumeric)
            .collect();
         Some((variant, saved))
      })
      .collect()
}

fn choices(name: &str, text: &str) -> Vec<String> {
   if name.is_empty() || !name.chars().all(|ch| ch.is_ascii_alphanumeric()) {
      return Vec::new();
   }
   variants(name, text)
      .into_iter()
      .map(|(_, saved)| saved)
      .collect()
}

fn choice(value: &str, text: &str) -> Option<String> {
   let (of, variant) = value.trim().rsplit_once("::")?;
   variants(of, text)
      .into_iter()
      .find(|(name, _)| name == variant)
      .map(|(_, saved)| saved)
}

/// What the original offers and the port does not. `renamed` rows of the record pair keys up.
fn gaps(theirs: &Offer, settings: &[Setting], ours: &str, record: &str) -> Vec<Gap> {
   let renamed: BTreeMap<&str, &str> = rows(record)
      .filter(|row| row.len() >= 3 && row[0] == "renamed")
      .map(|row| (row[1], row[2]))
      .collect();
   let written = strings(ours);
   let names: BTreeSet<String> = written.iter().map(|text| plain_name(text)).collect();
   // Some ports build their settings by hand. Their keys are read, their defaults are not.
   let by_hand = ours.contains("define(");
   let mut found = Vec::new();
   let mut gap = |kind, item: &str, detail: String| {
      found.push(Gap {
         kind,
         item: item.to_owned(),
         detail,
      })
   };
   for setting in &theirs.settings {
      let want = plain_name(
         renamed
            .get(setting.key.as_str())
            .copied()
            .unwrap_or(&setting.key),
      );
      let Some(have) = settings.iter().find(|one| plain_name(&one.key) == want) else {
         if !(by_hand && names.contains(&want)) {
            gap("setting", &setting.key, String::new());
         }
         continue;
      };
      if let (Some(theirs), Some(ours)) = (&setting.default, &have.default)
         && !same_words(theirs, ours)
         && !(have.seconds && same_time(theirs, ours))
      {
         gap(
            "default",
            &setting.key,
            format!("{} there, {} here", shown(theirs), shown(ours)),
         );
      }
      let lost: Vec<&str> = setting
         .choices
         .iter()
         .filter(|value| {
            !have
               .choices
               .iter()
               .any(|one| plain_name(one) == plain_name(value))
         })
         .map(String::as_str)
         .collect();
      if !have.choices.is_empty() && !lost.is_empty() {
         gap("choices", &setting.key, lost.join(", "));
      }
   }
   let lower = ours.to_lowercase();
   let said = plain_name(&written.join("\n"));
   for command in &theirs.commands {
      // A command inside a group is written as its group and its own name.
      let grouped = command
         .split(' ')
         .all(|word| names.contains(&plain_name(word)));
      if !(grouped || names.contains(&plain_name(command))) {
         gap("command", command, String::new());
      }
   }
   for row in &theirs.rows {
      // The house style has no emoji in menus, so only the words have to be there.
      if !(said.contains(&plain_name(row)) || lower.contains(&row.to_lowercase())) {
         gap("menu row", row, String::new());
      }
   }
   for button in &theirs.buttons {
      let marks: &[&str] = if *button == "message" {
         &["message_action", "messageaction"]
      } else {
         &["composer", "channeltoolbar"]
      };
      if !marks.iter().any(|mark| lower.contains(mark)) {
         gap("button", button, String::new());
      }
   }
   found.sort();
   found
}

/// Whether two defaults read the same, however their lines are broken.
fn same_words(one: &str, other: &str) -> bool {
   // Shortcuts are written Ctrl+K here and ctrl+k there.
   if one.contains('+') && one.eq_ignore_ascii_case(other) {
      return true;
   }
   one.split_whitespace().eq(other.split_whitespace())
      && (one.trim() != "" || other.trim() != "" || one == other)
}

/// Whether `ms` milliseconds in an original is `seconds` in a port that counts in seconds.
fn same_time(ms: &str, seconds: &str) -> bool {
   let read = |text: &str| text.trim().parse::<f64>().ok();
   read(ms)
      .zip(read(seconds))
      .is_some_and(|(ms, seconds)| (ms - seconds * 1000.0).abs() < 0.5)
}

fn shown(value: &str) -> String {
   let short: String = value
      .chars()
      .take(40)
      .map(|ch| if ch.is_control() { ' ' } else { ch })
      .collect();
   if short.is_empty() {
      "empty".to_owned()
   } else {
      short
   }
}

/// Splits off the gaps the port's `parity.tsv` explains, and names the rows that explain nothing.
fn settle(gaps: Vec<Gap>, record: &str) -> (Vec<Gap>, usize, Vec<String>) {
   let told: Vec<Vec<&str>> = rows(record)
      .filter(|row| row.len() >= 3 && row[0] != "renamed" && !row[2].is_empty())
      .collect();
   let explains = |row: &[&str], gap: &Gap| row[0] == gap.kind && row[1] == gap.item;
   let stale = told
      .iter()
      .filter(|row| !gaps.iter().any(|gap| explains(row, gap)))
      .map(|row| format!("{} {}", row[0], row[1]))
      .collect();
   let all = gaps.len();
   let open: Vec<Gap> = gaps
      .into_iter()
      .filter(|gap| !told.iter().any(|row| explains(row, gap)))
      .collect();
   let accepted = all - open.len();
   (open, accepted, stale)
}

fn baseline_text(compared: &[Compared]) -> String {
   let mut text =
      "# Open gaps per port, written by `cargo hcs parity --write`. A number may only go down.\n"
         .to_owned();
   for one in compared.iter().filter(|one| !one.gaps.is_empty()) {
      let _ = writeln!(text, "{}\t{}", one.plugin, one.gaps.len());
   }
   text
}

fn baseline(text: &str) -> BTreeMap<String, usize> {
   rows(text)
      .filter_map(|row| Some(((*row.first()?).to_owned(), row.get(1)?.parse().ok()?)))
      .collect()
}

fn regressions(compared: &[Compared], allowed: &BTreeMap<String, usize>) -> Vec<String> {
   let mut worse = Vec::new();
   for one in compared {
      let allowed = allowed.get(&one.plugin).copied().unwrap_or_default();
      if one.gaps.len() > allowed {
         let list: Vec<String> = one
            .gaps
            .iter()
            .map(|gap| format!("{} {}", gap.kind, gap.item))
            .collect();
         worse.push(format!(
            "  {}: {} open, {allowed} allowed ({})",
            one.plugin,
            one.gaps.len(),
            list.join("; ")
         ));
      }
      if !one.stale.is_empty() {
         worse.push(format!(
            "  {}: {RECORD} explains gaps that are gone ({})",
            one.plugin,
            one.stale.join("; ")
         ));
      }
   }
   worse
}

fn markdown(compared: &[Compared], originals: &Path) -> String {
   let matched = compared.iter().filter(|one| one.original.is_some()).count();
   let level = compared
      .iter()
      .filter(|one| one.original.is_some() && one.gaps.is_empty())
      .count();
   let open: usize = compared.iter().map(|one| one.gaps.len()).sum();
   let mut text = format!(
      "# Ports against their originals\n\nWritten by `cargo hcs parity`. It compares what each original declares: settings, \
       defaults, choices, commands, menu rows and buttons. A port with nothing open still has to be used once to prove it \
       behaves the same.\n\n- {matched} of {} plugins matched to an original\n- {level} of those have nothing open\n- {open} \
       open gaps\n",
      compared.len()
   );
   let mut order: Vec<&Compared> = compared.iter().filter(|one| !one.gaps.is_empty()).collect();
   order.sort_by(|a, b| {
      b.gaps
         .len()
         .cmp(&a.gaps.len())
         .then_with(|| a.plugin.cmp(&b.plugin))
   });
   for one in order {
      let from = one.original.as_deref().map_or_else(String::new, |path| {
         path
            .strip_prefix(originals)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/")
      });
      let _ = writeln!(
         text,
         "\n## {} ({} open, {} explained)\n\nFrom `{from}`\n",
         one.plugin,
         one.gaps.len(),
         one.accepted
      );
      for gap in &one.gaps {
         let detail = if gap.detail.is_empty() {
            String::new()
         } else {
            format!(": {}", gap.detail)
         };
         let _ = writeln!(
            text,
            "- {} `{}`{detail}",
            gap.kind,
            gap.item.replace('`', "'")
         );
      }
   }
   let alone: Vec<&str> = compared
      .iter()
      .filter(|one| one.original.is_none())
      .map(|one| one.plugin.as_str())
      .collect();
   if !alone.is_empty() {
      let _ = writeln!(text, "\n## No original found\n\n{}", alone.join(", "));
   }
   text
}

#[cfg(test)]
mod tests {
   use super::*;

   const ORIGINAL: &str = r#"
const LIMIT = 25;
export const settings = definePluginSettings({
    // a comment, with a comma
    loud: { type: OptionType.BOOLEAN, description: "Don't, ever", default: true },
    quiet: { type: OptionType.BOOLEAN, description: 'x' },
    limit: { type: OptionType.NUMBER, default: LIMIT, isValid: v => /[/,]{2}/.test(v) },
    mode: { type: OptionType.SELECT, options: [
        { label: "A", value: "a" }, { label: "B", value: "b", default: true }] },
    drawn: { type: OptionType.COMPONENT, component: () => <p>Don't</p> },
    secret: { type: OptionType.STRING, default: "", hidden: true },
});
export default definePlugin({
    commands: [{ name: "shout", options: [{ name: "text" }] }],
    x: <Menu.MenuItem id="a" label="Copy it" action={() => {}} />,
    chatBarButton: { render },
});"#;

   const PORT: &str = r#"
enum Mode {
   #[choice(value = "a", label = "A")]
   A,
   #[choice(value = "b", label = "B")]
   B,
}
struct Options {
   #[setting(key = "loud", title = "Loud", default = true)]
   loud: bool,
   #[setting(key = "quiet", title = "Quiet")]
   quiet: bool,
   #[setting(key = "limit", title = "Limit", default = 25.0)]
   limit: f64,
   #[setting(key = "mode", title = "Mode", default = Mode::B)]
   mode: Mode,
}
fn load() { declare("shout"); row("Copy it"); mount(composer); }"#;

   #[test]
   fn reads_what_an_original_declares() {
      let offer = offered(ORIGINAL);
      let keys: Vec<&str> = offer.settings.iter().map(|one| one.key.as_str()).collect();
      assert_eq!(keys, ["loud", "quiet", "limit", "mode"]);
      let defaults: Vec<Option<&str>> = offer
         .settings
         .iter()
         .map(|one| one.default.as_deref())
         .collect();
      assert_eq!(
         defaults,
         [Some("true"), Some("false"), Some("25"), Some("b")]
      );
      assert_eq!(offer.settings[3].choices, ["a", "b"]);
      assert_eq!(offer.commands, ["shout"]);
      assert_eq!(offer.rows, ["Copy it"]);
      assert_eq!(offer.buttons, ["message box"]);
   }

   #[test]
   fn a_whole_port_has_no_gaps() {
      assert_eq!(gaps(&offered(ORIGINAL), &rust_settings(PORT), PORT, ""), []);
   }

   #[test]
   fn reads_settings_built_by_hand() {
      let port = r#"fn go() { settings::define(&[spec("loud"), spec(QUIET), spec("limit"),
         spec("mode")]); declare("Shout"); row("\u{1f4cb} Copy it"); mount(composer); }
         const QUIET: &str = "quiet";
         // "nothing"
         const MARK: char = '"';"#;
      assert_eq!(gaps(&offered(ORIGINAL), &[], port, ""), []);
      let port = port.replace("const QUIET: &str = \"quiet\";", "");
      let found = gaps(&offered(ORIGINAL), &[], &port, "");
      assert_eq!(found.len(), 1);
      assert_eq!(found[0].item, "quiet");
   }

   #[test]
   fn reads_escapes_and_broken_lines() {
      assert_eq!(
         unescaped(r"\u{1f3b5} \u2093 \x41 \\ \'"),
         "\u{1f3b5} \u{2093} A \\ '"
      );
      assert_eq!(
         strings("(\"a \\\n   b\", r#\"c\"d\"#, '\"', \"e\")"),
         ["a b", "c\"d", "e"]
      );
      assert!(same_words("one\n two", "one two"));
      assert!(!same_words(" ", ""));
      assert!(same_words("ctrl+shift+a", "Ctrl+Shift+A"));
      assert!(!same_words("Loud", "loud"));
   }

   #[test]
   fn milliseconds_match_a_port_that_counts_seconds() {
      assert!(same_time("2000", "2.0"));
      assert!(!same_time("2000", "3"));
      assert!(!same_time("soon", "2"));
      let of = |title: &str| {
         let text = format!(
            "#[setting(key = \"wait\", title = \"{title}\", default = 2.0)]\nwait: f64,\n"
         );
         rust_settings(&text)[0].seconds
      };
      assert!(of("Wait (seconds)"));
      assert!(!of("Wait in milliseconds"));
      assert!(!of("Wait"));
   }

   #[test]
   fn names_each_kind_of_gap() {
      let port = PORT
         .replace("default = true", "default = false")
         .replace("key = \"limit\"", "key = \"most\"")
         .replace("value = \"a\"", "value = \"z\"")
         .replace("shout", "yell")
         .replace("Copy it", "Take it");
      let found = gaps(&offered(ORIGINAL), &rust_settings(&port), &port, "");
      let kinds: Vec<(&str, &str)> = found
         .iter()
         .map(|gap| (gap.kind, gap.item.as_str()))
         .collect();
      assert_eq!(
         kinds,
         [
            ("choices", "mode"),
            ("command", "shout"),
            ("default", "loud"),
            ("menu row", "Copy it"),
            ("setting", "limit"),
         ]
      );
   }

   #[test]
   fn a_record_pairs_renamed_keys_and_explains_gaps() {
      let port = PORT
         .replace("key = \"limit\"", "key = \"most\"")
         .replace("shout", "yell");
      let record =
         "renamed\tlimit\tmost\ncommand\tshout\tPhoenix has its own\nbutton\tmessage\tgone\n";
      let (open, accepted, stale) = settle(
         gaps(&offered(ORIGINAL), &rust_settings(&port), &port, record),
         record,
      );
      assert_eq!(open, []);
      assert_eq!(accepted, 1);
      assert_eq!(stale, ["button message"]);
   }

   #[test]
   fn a_port_may_only_get_closer() {
      let gap = Gap {
         kind: "setting",
         item: "loud".to_owned(),
         detail: String::new(),
      };
      let one = |gaps: Vec<Gap>| {
         vec![Compared {
            plugin: "hc-a".to_owned(),
            original: None,
            gaps,
            accepted: 0,
            stale: Vec::new(),
         }]
      };
      let allowed = baseline(&baseline_text(&one(vec![gap.clone()])));
      assert!(regressions(&one(vec![gap.clone()]), &allowed).is_empty());
      assert!(regressions(&one(Vec::new()), &allowed).is_empty());
      assert_eq!(regressions(&one(vec![gap.clone(), gap]), &allowed).len(), 1);
   }

   #[test]
   fn the_original_from_the_named_source_wins() {
      let known = vec![
         (0, "whoreacted".to_owned(), PathBuf::from("t")),
         (2, "whoreacted".to_owned(), PathBuf::from("v")),
      ];
      let find = |manifest: &str| find_original("hc-who-reacted", manifest, &known);
      assert_eq!(find("source = \"Vencord\""), Some(PathBuf::from("v")));
      assert_eq!(find("source = \"HaloCord\""), Some(PathBuf::from("t")));
      assert_eq!(find("original = \"none\""), None);
   }
}
