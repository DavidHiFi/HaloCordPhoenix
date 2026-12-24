//! The text and sender of a local-only message.

/// What the message says, with a mark when one is asked for.
pub fn content(text: &str, mark: bool) -> String {
    let text = text.trim_end();
    if mark { format!("{text} (local)") } else { text.to_owned() }
}

/// The sender's shown name: the setting when it has words, else the fallback.
pub fn name<'a>(setting: &'a str, fallback: &'a str) -> &'a str {
    let setting = setting.trim();
    if setting.is_empty() { fallback } else { setting }
}

/// The sender's id: the named one, else the account's own.
pub const fn sender(named: Option<u64>, me: Option<u64>) -> Option<u64> {
    match named {
        Some(id) => Some(id),
        None => me,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mark_is_added_once_at_the_end() {
        assert_eq!(content("hello", false), "hello");
        assert_eq!(content("hello", true), "hello (local)");
        assert_eq!(content("hello  \n", true), "hello (local)");
    }

    #[test]
    fn an_empty_setting_falls_back() {
        assert_eq!(name("  ", "You"), "You");
        assert_eq!(name("David", "You"), "David");
    }

    #[test]
    fn a_named_sender_wins() {
        assert_eq!(sender(Some(7), Some(9)), Some(7));
        assert_eq!(sender(None, Some(9)), Some(9));
        assert_eq!(sender(None, None), None);
    }
}
