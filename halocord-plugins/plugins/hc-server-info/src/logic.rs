//! What Server Info shows, worked out apart from the host so tests can run it.

use std::cmp::Ordering;

/// Discord's first second, as snowflakes count it.
const EPOCH_MS: u64 = 1_420_070_400_000;
pub const LEVELS: [&str; 5] = ["None", "Low", "Medium", "High", "Highest"];
/// Mutual servers shown as icons before the rest become "+N".
pub const MAX_ICONS: usize = 3;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sort {
   Username,
   DisplayName,
   None,
}

#[must_use]
pub const fn created_ms(id: u64) -> u64 {
   (id >> 22) + EPOCH_MS
}

#[must_use]
pub fn verification(level: Option<i64>) -> &'static str {
   level
      .and_then(|level| usize::try_from(level).ok())
      .and_then(|level| LEVELS.get(level).copied())
      .unwrap_or("?")
}

#[must_use]
pub fn boosts(count: Option<i64>, tier: Option<i64>) -> String {
   format!("{} (Level {})", count.unwrap_or(0), tier.unwrap_or(0))
}

/// The letters Discord shows for a server with no icon: each word's first
/// character.
#[must_use]
pub fn acronym(name: &str) -> String {
   let name = name.replace("'s ", " ");
   let mut out = String::new();
   let mut in_word = false;
   for ch in name.chars() {
      let word = ch.is_alphanumeric() || ch == '_';
      if (word && !in_word) || (!word && !ch.is_whitespace()) {
         out.push(ch);
      }
      in_word = word;
   }
   out
}

/// A person as the lists sort and show them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Person {
   pub id:       u64,
   pub username: String,
   pub global:   Option<String>,
   pub avatar:   Option<String>,
}

impl Person {
   #[must_use]
   pub fn shown(&self) -> &str {
      self
         .global
         .as_deref()
         .filter(|name| !name.is_empty())
         .unwrap_or(&self.username)
   }
}

/// Close to `localeCompare`: letters first by kind, then by case.
fn locale(a: &str, b: &str) -> Ordering {
   a.to_lowercase()
      .cmp(&b.to_lowercase())
      .then_with(|| b.cmp(a))
}

/// The original's comparison, kept as written: a display name falls back to the
/// username only on the right-hand side.
#[must_use]
pub fn compare(sort: Sort, a: &Person, b: &Person) -> Ordering {
   match sort {
      Sort::Username => locale(&a.username, &b.username),
      Sort::DisplayName => {
         let right = b.global.as_deref().unwrap_or(&b.username);
         let first = a
            .global
            .as_deref()
            .map_or(Ordering::Equal, |left| locale(left, right));
         first.then_with(|| locale(&a.username, right))
      },
      Sort::None => Ordering::Equal,
   }
}

pub fn sort_people(people: &mut [Person], sort: Sort) {
   people.sort_by(|a, b| compare(sort, a, b));
}

/// Someone who shares this server and others with you.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mutual {
   pub person: Person,
   /// Every server you share with them, this one included.
   pub guilds: Vec<u64>,
}

/// Most shared servers first, then re-sorted by name the way the original's
/// second sort does.
pub fn sort_mutuals(mutuals: &mut [Mutual], sort: Sort) {
   mutuals.sort_by_key(|a| std::cmp::Reverse(a.guilds.len()));
   mutuals.sort_by(|a, b| compare(sort, &a.person, &b.person));
}

/// `", "`-joined ids from a `group_concat`.
#[must_use]
pub fn ids(list: &str) -> Vec<u64> {
   list
      .split(',')
      .filter_map(|id| id.trim().parse().ok())
      .collect()
}

/// The "+N" after the icons, when there are more servers than icons.
#[must_use]
pub fn more(count: usize) -> Option<String> {
   (count > MAX_ICONS).then(|| format!("+{}", count - MAX_ICONS))
}

/// A cache key: the id zero-padded to 20 digits, as Phoenix writes it.
#[must_use]
pub fn key(id: u64) -> String {
   format!("{id:020}")
}

#[must_use]
pub fn member_key(guild: u64, user: u64) -> String {
   format!("{guild:020}:{user:020}")
}

fn extension(hash: &str) -> &'static str {
   if hash.starts_with("a_") { "gif" } else { "png" }
}

#[must_use]
pub fn guild_icon(guild: u64, hash: &str, size: u32) -> String {
   format!(
      "https://cdn.discordapp.com/icons/{guild}/{hash}.{}?size={size}",
      extension(hash)
   )
}

#[must_use]
pub fn guild_banner(guild: u64, hash: &str) -> String {
   format!(
      "https://cdn.discordapp.com/banners/{guild}/{hash}.{}?size=1024",
      extension(hash)
   )
}

/// Their server avatar when they set one, else their own, else Discord's
/// default.
#[must_use]
pub fn avatar(user: u64, own: Option<&str>, server: Option<(u64, &str)>, size: u32) -> String {
   if let Some((guild, hash)) = server.filter(|(_, hash)| !hash.is_empty()) {
      return format!(
         "https://cdn.discordapp.com/guilds/{guild}/users/{user}/avatars/{hash}.{}?size={size}",
         extension(hash)
      );
   }
   match own.filter(|hash| !hash.is_empty()) {
      Some(hash) => {
         format!(
            "https://cdn.discordapp.com/avatars/{user}/{hash}.{}?size={size}",
            extension(hash)
         )
      },
      None => {
         format!(
            "https://cdn.discordapp.com/embed/avatars/{}.png",
            (user >> 22) % 6
         )
      },
   }
}

/// A tab's label with its count once known, as "Friends (3)".
#[must_use]
pub fn tab_label(name: &str, count: Option<usize>) -> String {
   match count {
      Some(count) => format!("{name} ({count})"),
      None => name.to_owned(),
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   fn person(id: u64, username: &str, global: Option<&str>) -> Person {
      Person {
         id,
         username: username.to_owned(),
         global: global.map(str::to_owned),
         avatar: None,
      }
   }

   #[test]
   fn reads_server_fields() {
      assert_eq!(created_ms(175_928_847_299_117_063), 1_462_015_105_796);
      assert_eq!(verification(Some(2)), "Medium");
      assert_eq!(verification(Some(9)), "?");
      assert_eq!(verification(None), "?");
      assert_eq!(boosts(Some(14), Some(2)), "14 (Level 2)");
      assert_eq!(boosts(None, None), "0 (Level 0)");
   }

   #[test]
   fn makes_acronyms() {
      assert_eq!(acronym("Bob's Cool Server"), "BCS");
      assert_eq!(acronym("rust-lang"), "r-l");
      assert_eq!(acronym("  A  B "), "AB");
   }

   #[test]
   fn sorts_like_the_original() {
      let mut people = vec![
         person(1, "zed", Some("Alpha")),
         person(2, "amy", None),
         person(3, "bob", Some("Charlie")),
      ];
      sort_people(&mut people, Sort::Username);
      assert_eq!(people.iter().map(|p| p.id).collect::<Vec<_>>(), [2, 3, 1]);
      sort_people(&mut people, Sort::DisplayName);
      assert_eq!(people.iter().map(|p| p.id).collect::<Vec<_>>(), [1, 2, 3]);
      let before: Vec<u64> = people.iter().map(|p| p.id).collect();
      sort_people(&mut people, Sort::None);
      assert_eq!(people.iter().map(|p| p.id).collect::<Vec<_>>(), before);
   }

   #[test]
   fn mutuals_keep_count_order_without_a_sort() {
      let mut mutuals = vec![
         Mutual {
            person: person(1, "a", None),
            guilds: vec![1, 2],
         },
         Mutual {
            person: person(2, "b", None),
            guilds: vec![1, 2, 3, 4],
         },
         Mutual {
            person: person(3, "c", None),
            guilds: vec![1, 2, 3],
         },
      ];
      sort_mutuals(&mut mutuals, Sort::None);
      assert_eq!(mutuals.iter().map(|m| m.person.id).collect::<Vec<_>>(), [
         2, 3, 1
      ]);
      sort_mutuals(&mut mutuals, Sort::Username);
      assert_eq!(mutuals.iter().map(|m| m.person.id).collect::<Vec<_>>(), [
         1, 2, 3
      ]);
      assert_eq!(more(4), Some("+1".to_owned()));
      assert_eq!(more(3), None);
   }

   #[test]
   fn builds_urls_and_keys() {
      assert_eq!(key(42), "00000000000000000042");
      assert_eq!(
         member_key(1, 2),
         "00000000000000000001:00000000000000000002"
      );
      assert_eq!(ids("12, 34,x"), [12, 34]);
      assert!(avatar(5, Some("a_x"), None, 64).ends_with("/avatars/5/a_x.gif?size=64"));
      assert!(avatar(5, Some("x"), Some((9, "y")), 64).contains("/guilds/9/users/5/avatars/y.png"));
      assert!(avatar(5 << 22, None, None, 64).ends_with("/embed/avatars/5.png"));
      assert_eq!(tab_label("Friends", Some(3)), "Friends (3)");
      assert_eq!(tab_label("Friends", None), "Friends");
   }
}
