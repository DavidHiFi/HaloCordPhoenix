//! Pure helpers for Server Backup, kept apart so they can be tested without the host.

/// Where one backup is kept.
pub fn backup_key(name: &str) -> String {
   format!("backup:{name}")
}

/// A JSON string literal for `text`.
pub fn quote(text: &str) -> String {
   let mut out = String::with_capacity(text.len() + 2);
   out.push('"');
   for c in text.chars() {
      match c {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         c if u32::from(c) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(c))),
         c => out.push(c),
      }
   }
   out.push('"');
   out
}

/// The list of backup names as JSON.
pub fn index_text(names: &[String]) -> String {
   let quoted: Vec<String> = names.iter().map(|name| quote(name)).collect();
   format!("[{}]", quoted.join(","))
}

/// A name for a new backup of `server` that no backup in `taken` has yet.
pub fn next_name(server: &str, taken: &[String]) -> String {
   let base: String = server.trim().chars().take(40).collect();
   let base = if base.is_empty() { "Server".to_owned() } else { base };
   (1_u32..)
      .map(|n| format!("{base} #{n}"))
      .find(|name| !taken.iter().any(|old| old.eq_ignore_ascii_case(name)))
      .unwrap_or(base)
}

/// The backup in `taken` that `typed` names, ignoring case and spaces around it.
pub fn find<'a>(taken: &'a [String], typed: &str) -> Option<&'a String> {
   let typed = typed.trim();
   taken.iter().find(|name| name.eq_ignore_ascii_case(typed))
}

/// The order to make roles in: highest first, since each new role lands at the bottom.
pub fn role_order(positions: &[i64]) -> Vec<usize> {
   let mut order: Vec<usize> = (0..positions.len()).collect();
   order.sort_by_key(|&at| std::cmp::Reverse(positions[at]));
   order
}

/// The order to make channels in: categories first, each group by position.
/// `channels` holds each channel's Discord type and position.
pub fn channel_order(channels: &[(u64, i64)]) -> Vec<usize> {
   let mut order: Vec<usize> = (0..channels.len()).collect();
   order.sort_by_key(|&at| (channels[at].0 != 4, channels[at].1));
   order
}

/// `id` as it is in the restored server, or unchanged when it was not remade there.
pub fn mapped<'a>(map: &'a [(String, String)], id: &'a str) -> &'a str {
   map.iter().find(|(old, _)| old == id).map_or(id, |(_, new)| new.as_str())
}

/// A server id typed by hand, or `None` when it is not a number.
pub fn server_id(text: &str) -> Option<u64> {
   text.trim().parse().ok().filter(|id| *id > 0)
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn names_and_index() {
      let taken = vec!["Den #1".to_owned(), "den #2".to_owned()];
      assert_eq!(next_name("  Den ", &taken), "Den #3");
      assert_eq!(next_name("", &[]), "Server #1");
      assert_eq!(find(&taken, " DEN #2 "), Some(&taken[1]));
      assert_eq!(index_text(&taken), "[\"Den #1\",\"den #2\"]");
      assert_eq!(quote("a\"b\n"), "\"a\\\"b\\n\"");
      assert_eq!(backup_key("Den #1"), "backup:Den #1");
      assert_eq!(server_id(" 42 "), Some(42));
      assert_eq!(server_id("abc"), None);
   }

   #[test]
   fn restore_order() {
      assert_eq!(role_order(&[1, 3, 2]), vec![1, 2, 0]);
      assert_eq!(channel_order(&[(0, 0), (4, 1), (2, 0), (4, 0)]), vec![3, 1, 0, 2]);
      let map = vec![("1".to_owned(), "9".to_owned())];
      assert_eq!(mapped(&map, "1"), "9");
      assert_eq!(mapped(&map, "2"), "2");
   }
}
