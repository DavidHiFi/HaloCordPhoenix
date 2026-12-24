//! DetectBlock's plain parts: reading Discord's profile answer and how long a guess holds.

/// What a profile answer says about whether someone blocked you.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Discord sent their account but left out the profile, which it does for people who
    /// blocked you.
    Blocked,
    Clear,
    /// No answer worth reading: an error, a missing account or a busy Discord.
    Unknown,
}

impl Verdict {
    /// How long the guess holds before it is worth asking again, in milliseconds.
    pub const fn lasts_ms(self) -> u64 {
        match self {
            Self::Blocked => 300_000,
            Self::Clear => 120_000,
            Self::Unknown => 30_000,
        }
    }
}

/// The profile path that asks the least of Discord.
pub fn profile_path(user: u64) -> String {
    format!("/users/{user}/profile?with_mutual_guilds=false&with_mutual_friends_count=false")
}

/// The text right after the top-level `key`'s colon, if the object has that key.
fn value_after<'a>(body: &'a str, key: &str) -> Option<&'a str> {
    let quoted = format!("\"{key}\"");
    let bytes = body.as_bytes();
    let mut depth = 0usize;
    let mut in_text = false;
    let mut escaped = false;
    for (at, &byte) in bytes.iter().enumerate() {
        if in_text {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_text = false;
            }
            continue;
        }
        match byte {
            b'{' | b'[' => depth += 1,
            b'}' | b']' => depth = depth.saturating_sub(1),
            b'"' => {
                if depth == 1 && body[at..].starts_with(&quoted) {
                    let rest = body[at + quoted.len()..].trim_start();
                    if let Some(rest) = rest.strip_prefix(':') {
                        return Some(rest.trim_start());
                    }
                }
                in_text = true;
            }
            _ => {}
        }
    }
    None
}

/// Reads a profile answer.
pub fn verdict(status: u16, body: &str) -> Verdict {
    if status != 200 || value_after(body, "user").is_none_or(|user| user.starts_with("null")) {
        return Verdict::Unknown;
    }
    match value_after(body, "user_profile") {
        Some(profile) if profile.starts_with("null") => Verdict::Blocked,
        Some(_) => Verdict::Clear,
        None => Verdict::Unknown,
    }
}

/// Whether a guess made at `checked` still holds at `now`.
pub const fn fresh(checked: u64, verdict: Verdict, now: u64) -> bool {
    now.saturating_sub(checked) < verdict.lasts_ms()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_answer() {
        assert_eq!(
            verdict(
                200,
                r#"{"user":{"id":"1"},"user_profile":null,"badges":[]}"#
            ),
            Verdict::Blocked
        );
        assert_eq!(
            verdict(200, r#"{"user":{"id":"1"}, "user_profile" : {"bio":""}}"#),
            Verdict::Clear
        );
        assert_eq!(
            verdict(
                200,
                r#"{"user":{"id":"1","user_profile":null},"user_profile":{}}"#
            ),
            Verdict::Clear
        );
        assert_eq!(
            verdict(200, r#"{"user":{"bio":"\"user_profile\":null"}}"#),
            Verdict::Unknown
        );
        assert_eq!(
            verdict(404, r#"{"user":{},"user_profile":null}"#),
            Verdict::Unknown
        );
        assert_eq!(
            verdict(200, r#"{"user":null,"user_profile":null}"#),
            Verdict::Unknown
        );
    }

    #[test]
    fn guesses_expire() {
        assert!(fresh(1_000, Verdict::Unknown, 30_999));
        assert!(!fresh(1_000, Verdict::Unknown, 31_000));
        assert!(fresh(0, Verdict::Blocked, 299_999));
        assert!(!fresh(0, Verdict::Clear, 120_000));
    }

    #[test]
    fn asks_for_little() {
        assert_eq!(
            profile_path(5),
            "/users/5/profile?with_mutual_guilds=false&with_mutual_friends_count=false"
        );
    }
}
