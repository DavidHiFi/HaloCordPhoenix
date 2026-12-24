/// Someone in both servers, as the client's member cache has them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
   pub id:     u64,
   pub name:   String,
   pub bot:    bool,
   pub avatar: Option<String>,
}

/// The display name: the global name, else the username, else the id.
#[must_use]
pub fn name(id: u64, global: Option<&str>, username: Option<&str>) -> String {
   [global, username]
      .into_iter()
      .flatten()
      .map(str::trim)
      .find(|name| !name.is_empty())
      .map_or_else(|| id.to_string(), str::to_owned)
}

/// Sorted by name, case blind, then by id so the order never shifts.
pub fn sort(members: &mut [Member]) {
   members.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then(a.id.cmp(&b.id)));
}

/// The members the dialog shows: bots only when asked, and only names or ids holding `search`.
#[must_use]
pub fn filter<'a>(members: &'a [Member], search: &str, bots: bool) -> Vec<&'a Member> {
   let search = search.trim().to_lowercase();
   members
      .iter()
      .filter(|member| bots || !member.bot)
      .filter(|member| {
         search.is_empty() || member.name.to_lowercase().contains(&search) || member.id.to_string().contains(&search)
      })
      .collect()
}

/// The line above the list.
#[must_use]
pub fn summary(total: usize, shown: usize, cap: usize) -> String {
   let people = if total == 1 { "person" } else { "people" };
   let mut line = format!("{total} {people} in both servers");
   if shown != total {
      line.push_str(&format!(", {shown} match"));
   }
   if shown > cap {
      line.push_str(&format!(", showing the first {cap}"));
   }
   line.push_str(". Only members Discord has loaded are counted.");
   line
}

/// One name per line, for Copy all.
#[must_use]
pub fn list(members: &[&Member]) -> String {
   members.iter().map(|member| format!("{} ({})", member.name, member.id)).collect::<Vec<_>>().join("\n")
}

/// A cache key's id: keys are zero-padded to 20 digits, members' as `guild:user`.
#[must_use]
pub fn key_id(key: &str) -> Option<u64> {
   key.rsplit(':').next()?.trim().parse().ok()
}

#[must_use]
pub fn avatar_url(id: u64, hash: Option<&str>, size: u32) -> String {
   let size = size.clamp(16, 4096).next_power_of_two();
   match hash {
      Some(hash) if !hash.is_empty() => {
         let ext = if hash.starts_with("a_") { "gif" } else { "png" };
         format!("https://cdn.discordapp.com/avatars/{id}/{hash}.{ext}?size={size}")
      },
      _ => format!("https://cdn.discordapp.com/embed/avatars/{}.png", (id >> 22) % 6),
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   fn member(id: u64, name: &str, bot: bool) -> Member {
      Member {
         id,
         name: name.to_owned(),
         bot,
         avatar: None,
      }
   }

   #[test]
   fn names_fall_back() {
      assert_eq!(name(5, Some("  "), Some("alex")), "alex");
      assert_eq!(name(5, Some("Alex"), Some("alex")), "Alex");
      assert_eq!(name(5, None, None), "5");
   }

   #[test]
   fn filters_and_sorts() {
      let mut all = vec![member(3, "zed", false), member(1, "Amy", false), member(2, "bot", true)];
      sort(&mut all);
      assert_eq!(all[0].name, "Amy");
      assert_eq!(filter(&all, "", false).len(), 2);
      assert_eq!(filter(&all, "", true).len(), 3);
      assert_eq!(filter(&all, "ZE", false)[0].id, 3);
      assert_eq!(filter(&all, "2", true)[0].id, 2);
      assert_eq!(list(&filter(&all, "amy", false)), "Amy (1)");
   }

   #[test]
   fn keys_and_summary() {
      assert_eq!(key_id("00000000000000000012:00000000000000000034"), Some(34));
      assert_eq!(key_id("00000000000000000012"), Some(12));
      assert_eq!(summary(1, 1, 500), "1 person in both servers. Only members Discord has loaded are counted.");
      assert!(summary(900, 600, 500).contains("600 match, showing the first 500"));
   }
}
