//! Reading the connection list the user typed and writing it as Discord's profile entries, with
//! no Sunbird calls, so it tests on the host.

/// The connection kinds Discord draws an icon for, as its profiles name them.
pub const KINDS: [&str; 25] = [
    "battlenet",
    "bluesky",
    "bungie",
    "crunchyroll",
    "domain",
    "ebay",
    "epicgames",
    "facebook",
    "github",
    "instagram",
    "leagueoflegends",
    "mastodon",
    "paypal",
    "playstation",
    "reddit",
    "riotgames",
    "roblox",
    "skype",
    "spotify",
    "steam",
    "tiktok",
    "twitch",
    "twitter",
    "xbox",
    "youtube",
];

/// One made-up connection.
#[derive(Debug, PartialEq, Eq)]
pub struct Connection {
    pub kind: String,
    pub name: String,
}

/// The kind Discord uses for what the user typed: case and spaces ignored, and `x` and
/// `youtube` mapped to Discord's names.
#[must_use]
pub fn kind(text: &str) -> Option<&'static str> {
    let word: String = text
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase();
    let word = match word.as_str() {
        "x" => "twitter",
        "yt" => "youtube",
        "epic" => "epicgames",
        "battlenetblizzard" | "blizzard" => "battlenet",
        "league" | "lol" => "leagueoflegends",
        "riot" => "riotgames",
        "psn" | "ps" => "playstation",
        other => other,
    };
    KINDS.iter().copied().find(|known| *known == word)
}

/// The connections in `text`, one per line as `kind | name`. Lines with an unknown kind or no
/// name are skipped, and so are blank ones and ones starting with `#`.
#[must_use]
pub fn parse(text: &str) -> Vec<Connection> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter_map(|line| {
            let (kind_text, name) = line.split_once('|')?;
            let name = name.split('|').next().unwrap_or(name).trim();
            (!name.is_empty()).then_some(())?;
            Some(Connection {
                kind: kind(kind_text)?.to_owned(),
                name: name.to_owned(),
            })
        })
        .collect()
}

fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for letter in text.chars() {
        match letter {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if u32::from(c) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// The profile entry for `connection`, as Discord sends one.
#[must_use]
pub fn entry(connection: &Connection, verified: bool) -> String {
    format!(
        "{{\"type\":{},\"id\":{},\"name\":{},\"verified\":{verified},\"metadata\":{{}}}}",
        quoted(&connection.kind),
        quoted(&connection.name),
        quoted(&connection.name)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_kinds_loosely() {
        assert_eq!(kind(" GitHub "), Some("github"));
        assert_eq!(kind("X"), Some("twitter"));
        assert_eq!(kind("You Tube"), Some("youtube"));
        assert_eq!(kind("Epic Games"), Some("epicgames"));
        assert_eq!(kind("myspace"), None);
    }

    #[test]
    fn reads_one_connection_per_line() {
        let list = parse(
            "github | octo\n\n# note\nmyspace | tom\nsteam|  \nTwitch | streamer | https://x\n",
        );
        assert_eq!(
            list,
            vec![
                Connection {
                    kind: "github".into(),
                    name: "octo".into(),
                },
                Connection {
                    kind: "twitch".into(),
                    name: "streamer".into(),
                },
            ]
        );
    }

    #[test]
    fn writes_safe_json() {
        let made = entry(
            &Connection {
                kind: "github".into(),
                name: "a\"b\\c".into(),
            },
            true,
        );
        assert_eq!(
            made,
            r#"{"type":"github","id":"a\"b\\c","name":"a\"b\\c","verified":true,"metadata":{}}"#
        );
    }
}
