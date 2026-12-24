//! The saved server list and the permission match, free of host calls so they test on the host.

/// One saved server: its id (`name` in the original's JSON) and the exact allow bits a voice bot
/// gives a channel's owner there.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Guild {
   pub name:  String,
   pub perms: String,
}

/// The list in the original's JSON form: `[{"name":"...","permrequirements":"..."}]`.
pub fn render(guilds: &[Guild]) -> String {
   let rows = guilds
      .iter()
      .map(|guild| {
         format!(
            "{{\"name\":\"{}\",\"permrequirements\":\"{}\"}}",
            escape(&guild.name),
            escape(&guild.perms)
         )
      })
      .collect::<Vec<_>>();
   format!("[{}]", rows.join(","))
}

fn escape(text: &str) -> String {
   let mut out = String::with_capacity(text.len());
   for ch in text.chars() {
      match ch {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         ch if u32::from(ch) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(ch))),
         ch => out.push(ch),
      }
   }
   out
}

/// The original's `BigInt(text)` after dropping a trailing `n`: blank is 0, anything else that is
/// not a whole number fails.
pub fn bits(text: &str) -> Option<u128> {
   let text = text.trim();
   let text = text.strip_suffix('n').unwrap_or(text).trim();
   if text.is_empty() {
      return Some(0);
   }
   text.parse().ok()
}

/// Whether an overwrite's allow bits are exactly the saved requirement, as in the original.
pub fn owns(allow: &str, requirement: &str) -> bool {
   matches!((bits(allow), bits(requirement)), (Some(allow), Some(wanted)) if allow == wanted)
}

/// Server nickname, then display name, then username, as the original picked.
pub fn shown_name(nick: Option<&str>, global: Option<&str>, username: Option<&str>) -> String {
   [nick, global, username]
      .into_iter()
      .flatten()
      .find(|name| !name.is_empty())
      .unwrap_or("Unknown User")
      .to_owned()
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn matches_exact_bits_only() {
      assert!(owns("1049600", "1049600"));
      assert!(owns("1049600", " 1049600n "));
      assert!(!owns("1049601", "1049600"));
      assert!(owns("0", ""));
      assert!(!owns("16", "sixteen"));
   }

   #[test]
   fn renders_the_original_json() {
      let guilds = [Guild { name: "123".to_owned(), perms: "16\"".to_owned() }];
      assert_eq!(render(&guilds), r#"[{"name":"123","permrequirements":"16\""}]"#);
      assert_eq!(render(&[]), "[]");
   }

   #[test]
   fn picks_the_first_name_there_is() {
      assert_eq!(shown_name(Some(""), Some("Global"), Some("user")), "Global");
      assert_eq!(shown_name(Some("Nick"), None, Some("user")), "Nick");
      assert_eq!(shown_name(None, None, None), "Unknown User");
   }
}
