//! GitHub Repos: grouping, sorting and labelling a person's public repositories.

use std::collections::VecDeque;

/// People and GitHub accounts remembered at once.
pub const MOST_KEPT: usize = 64;
/// GitHub sends 30 repositories per list unless asked for more; 100 is its ceiling.
pub const MOST_PER_LIST: u32 = 100;
/// Organisations read for one person.
pub const MOST_ORGS: usize = 20;
/// Repositories drawn in one group, so a huge account cannot flood the page.
pub const MOST_SHOWN: usize = 100;
pub const PERSONAL: &str = "__personal__";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repo {
   pub name:        String,
   pub url:         String,
   pub description: String,
   pub stars:       u64,
   pub language:    String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
   pub key:    String,
   pub label:  String,
   pub avatar: Option<String>,
   pub repos:  Vec<Repo>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sort {
   Count,
   Alpha,
}

impl Sort {
   #[must_use]
   pub const fn flip(self) -> Self {
      match self {
         Self::Count => Self::Alpha,
         Self::Alpha => Self::Count,
      }
   }

   #[must_use]
   pub const fn label(self) -> &'static str {
      match self {
         Self::Count => "Most repos",
         Self::Alpha => "A-Z",
      }
   }
}

/// Most stars first, as the original sorts every list.
pub fn by_stars(repos: &mut [Repo]) {
   repos.sort_by_key(|r| std::cmp::Reverse(r.stars));
}

/// The person's own repositories first, then each organisation that has any.
#[must_use]
pub fn groups(user: &str, avatar: Option<String>, personal: Vec<Repo>, orgs: Vec<(String, Option<String>, Vec<Repo>)>) -> Vec<Group> {
   let mut out = Vec::new();
   if !personal.is_empty() {
      out.push(Group { key: PERSONAL.to_owned(), label: user.to_owned(), avatar, repos: personal });
   }
   for (login, avatar, repos) in orgs {
      if !repos.is_empty() {
         out.push(Group { key: login.clone(), label: login, avatar, repos });
      }
   }
   out
}

/// Personal stays first; organisations by repository count or by name.
pub fn sort_groups(groups: &mut [Group], sort: Sort) {
   let start = usize::from(groups.first().is_some_and(|g| g.key == PERSONAL));
   groups[start..].sort_by(|a, b| match sort {
      Sort::Alpha => a.label.to_lowercase().cmp(&b.label.to_lowercase()),
      Sort::Count => b.repos.len().cmp(&a.repos.len()),
   });
}

/// The devicon picture the original shows for a language, GitHub's mark for none.
#[must_use]
pub fn language_icon(language: &str) -> String {
   if language.is_empty() {
      return "https://cdn.jsdelivr.net/gh/devicons/devicon@develop/icons/github/github-original.svg".to_owned();
   }
   let lower = language.to_lowercase();
   let name = match lower.as_str() {
      "c++" => "cplusplus".to_owned(),
      "c#" => "csharp".to_owned(),
      "f#" => "fsharp".to_owned(),
      "q#" => "qsharp".to_owned(),
      "objective-c" => "objectivec".to_owned(),
      "visual basic" => "visualbasic".to_owned(),
      "shell" | "batchfile" => "bash".to_owned(),
      "vim script" => "vim".to_owned(),
      "dockerfile" => "docker".to_owned(),
      "gdscript" => "godot".to_owned(),
      "html" => "html5".to_owned(),
      "mdx" => "markdown".to_owned(),
      other => other.split_whitespace().collect(),
   };
   format!("https://cdn.jsdelivr.net/gh/devicons/devicon@develop/icons/{name}/{name}-original.svg")
}

const COLORS: &[(&str, u32)] = &[
   ("JavaScript", 0xf1e05a),
   ("TypeScript", 0x3178c6),
   ("Python", 0x3572a5),
   ("Java", 0xb07219),
   ("C#", 0x178600),
   ("C++", 0xf34b7d),
   ("C", 0x555555),
   ("HTML", 0xe34c26),
   ("CSS", 0x563d7c),
   ("PHP", 0x4f5d95),
   ("Ruby", 0x701516),
   ("Go", 0x00add8),
   ("Rust", 0xdea584),
   ("Swift", 0xffac45),
   ("Kotlin", 0xa97bff),
   ("Dart", 0x00b4ab),
   ("Shell", 0x89e051),
   ("PowerShell", 0x012456),
   ("Lua", 0x000080),
   ("Perl", 0x0298c3),
   ("R", 0x198ce7),
   ("Scala", 0xc22d40),
   ("Haskell", 0x5e5086),
   ("Elixir", 0x6e4a7e),
   ("Clojure", 0xdb5855),
   ("Vue", 0x41b883),
   ("Svelte", 0xff3e00),
   ("Jupyter Notebook", 0xda5b0b),
   ("Assembly", 0x6e4c13),
   ("COBOL", 0x004b85),
   ("CoffeeScript", 0x244776),
   ("Crystal", 0x000100),
   ("D", 0xba595e),
   ("F#", 0xb845fc),
   ("Fortran", 0x4d41b1),
   ("GLSL", 0x5686a5),
   ("Groovy", 0xe69f56),
   ("Julia", 0xa270ba),
   ("Markdown", 0x083fa1),
   ("MATLAB", 0xbb92ac),
   ("Objective-C", 0x438eff),
   ("OCaml", 0x3be133),
   ("Pascal", 0xe3f171),
   ("Prolog", 0x74283c),
   ("PureScript", 0x1d222d),
   ("Racket", 0x3c5caa),
   ("Raku", 0x0000fb),
   ("Reason", 0xff5847),
   ("SCSS", 0xc6538c),
   ("Solidity", 0xaa6746),
   ("Tcl", 0xe4cc98),
   ("Verilog", 0xb2b7f8),
   ("VHDL", 0xadb2cb),
   ("WebAssembly", 0x04133b),
   ("Zig", 0xec915c),
];

/// GitHub's colour for a language, grey for the rest, as the original's table has it.
#[must_use]
pub fn language_color(language: &str) -> u32 {
   COLORS.iter().find(|(name, _)| *name == language).map_or(0x858585, |(_, color)| *color)
}

/// Stars written the way English locales write them: 1,234,567.
#[must_use]
pub fn stars(count: u64) -> String {
   let digits = count.to_string();
   let mut out = String::new();
   for (i, c) in digits.chars().enumerate() {
      if i > 0 && (digits.len() - i) % 3 == 0 {
         out.push(',');
      }
      out.push(c);
   }
   out
}

/// The line under a repository's name: its language and stars, each when switched on.
#[must_use]
pub fn meta(repo: &Repo, language: bool, star: bool) -> String {
   let mut parts = Vec::new();
   if language && !repo.language.is_empty() {
      parts.push(format!("\u{25cf} {}", repo.language));
   }
   if star {
      parts.push(format!("\u{2605} {}", stars(repo.stars)));
   }
   parts.join("   ")
}

/// A short line for phone profiles: how many, and the top few by stars.
#[must_use]
pub fn summary(repos: &[Repo]) -> String {
   match repos.len() {
      0 => "No public repositories".to_owned(),
      n => {
         let top: Vec<&str> = repos.iter().take(4).map(|r| r.name.as_str()).collect();
         let more = if n > 4 { format!(" and {} more", n - 4) } else { String::new() };
         format!("{}{more}", top.join(", "))
      },
   }
}

/// A GitHub login made safe for a web address; GitHub logins are letters, digits and dashes.
#[must_use]
pub fn login(text: &str) -> Option<String> {
   let text = text.trim();
   (!text.is_empty() && text.len() <= 39 && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')).then(|| text.to_owned())
}

#[must_use]
pub fn per_page(value: f64) -> u32 {
   if value.is_finite() { (value.round().max(1.0) as u32).min(MOST_PER_LIST) } else { 30 }
}

/// A small first-in, first-out store with a fixed size.
pub struct Capped<K, V> {
   cap:     usize,
   entries: VecDeque<(K, V)>,
}

impl<K: PartialEq, V> Capped<K, V> {
   #[must_use]
   pub const fn new(cap: usize) -> Self {
      Self { cap, entries: VecDeque::new() }
   }

   #[must_use]
   pub fn get(&self, key: &K) -> Option<&V> {
      self.entries.iter().find(|entry| &entry.0 == key).map(|entry| &entry.1)
   }

   pub fn put(&mut self, key: K, value: V) {
      self.entries.retain(|entry| entry.0 != key);
      while self.cap > 0 && self.entries.len() >= self.cap {
         self.entries.pop_front();
      }
      if self.cap > 0 {
         self.entries.push_back((key, value));
      }
   }

   #[cfg_attr(not(test), allow(dead_code))]
   #[must_use]
   pub fn len(&self) -> usize {
      self.entries.len()
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   fn repo(name: &str, stars: u64) -> Repo {
      Repo { name: name.into(), url: String::new(), description: String::new(), stars, language: "Rust".into() }
   }

   #[test]
   fn groups_and_sorts() {
      let mut personal = vec![repo("a", 1), repo("b", 9)];
      by_stars(&mut personal);
      assert_eq!(personal[0].name, "b");
      let mut found = groups("me", None, personal, vec![
         ("zeta".into(), None, vec![repo("z", 0)]),
         ("empty".into(), None, Vec::new()),
         ("Alpha".into(), None, vec![repo("x", 0), repo("y", 0)]),
      ]);
      assert_eq!(found.len(), 3);
      sort_groups(&mut found, Sort::Alpha);
      assert_eq!(found.iter().map(|g| g.label.as_str()).collect::<Vec<_>>(), ["me", "Alpha", "zeta"]);
      sort_groups(&mut found, Sort::Count);
      assert_eq!(found[1].label, "Alpha");
      let mut orgs_only = groups("me", None, Vec::new(), vec![("b".into(), None, vec![repo("x", 0)]), ("a".into(), None, vec![repo("y", 0)])]);
      sort_groups(&mut orgs_only, Sort::Alpha);
      assert_eq!(orgs_only[0].label, "a");
      assert_eq!(Sort::Count.flip().label(), "A-Z");
   }

   #[test]
   fn labels_languages_and_stars() {
      assert!(language_icon("C++").ends_with("/cplusplus/cplusplus-original.svg"));
      assert!(language_icon("Jupyter Notebook").ends_with("/jupyternotebook/jupyternotebook-original.svg"));
      assert!(language_icon("").contains("/github/"));
      assert_eq!(language_color("Rust"), 0xdea584);
      assert_eq!(language_color("Nope"), 0x858585);
      assert_eq!((stars(0), stars(999), stars(1000), stars(1234567)), ("0".into(), "999".into(), "1,000".into(), "1,234,567".into()));
      assert_eq!(meta(&repo("a", 1200), true, true), "\u{25cf} Rust   \u{2605} 1,200");
      assert_eq!(meta(&repo("a", 3), false, false), "");
      let many: Vec<Repo> = (0..6).map(|i| repo(&i.to_string(), 0)).collect();
      assert_eq!(summary(&many), "0, 1, 2, 3 and 2 more");
      assert_eq!(summary(&[]), "No public repositories");
   }

   #[test]
   fn checks_logins_and_caps() {
      assert_eq!(login(" some-one "), Some("some-one".into()));
      assert_eq!(login("../x"), None);
      assert_eq!(login(""), None);
      assert_eq!((per_page(30.0), per_page(0.0), per_page(500.0), per_page(f64::NAN)), (30, 1, 100, 30));
      let mut kept = Capped::new(2);
      kept.put(1, "a");
      kept.put(2, "b");
      kept.put(3, "c");
      assert_eq!((kept.len(), kept.get(&1), kept.get(&3)), (2, None, Some(&"c")));
   }
}
