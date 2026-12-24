//! Pure helpers for Spotify Activity Toggle, kept apart so they can be tested without the host.

/// Where to PATCH the Spotify connection with this account id.
pub fn connection_path(account: &str) -> String {
   let account: String = account.chars().filter(char::is_ascii_alphanumeric).collect();
   format!("/users/@me/connections/spotify/{account}")
}

pub fn body(show: bool) -> String {
   format!("{{\"show_activity\":{show}}}")
}

pub fn label(show: bool) -> &'static str {
   if show { "Turn off Spotify activity" } else { "Turn on Spotify activity" }
}

pub fn toast_text(show: bool) -> &'static str {
   if show { "Spotify shows on your profile again" } else { "Spotify is hidden from your profile" }
}

/// A `#rgb` or `#rrggbb` colour from the setting, or the fallback.
pub fn colour<'a>(text: &'a str, fallback: &'a str) -> &'a str {
   let text = text.trim();
   let hex = text.strip_prefix('#').unwrap_or("");
   let ok = matches!(hex.len(), 3 | 6) && hex.chars().all(|c| c.is_ascii_hexdigit());
   if ok { text } else { fallback }
}

const LOGO: &str = concat!(
   "M25 2C12.3 2 2 12.3 2 25s10.3 23 23 23 23-10.3 23-23S37.7 2 25 2zm9.7 33.3a1.5 1.5 0",
   " 0 1-2.1.4C30.2 34.1 26 33 22.5 33c-3.7 0-6.5.9-6.5.9a1.5 1.5 0 1 1-1-2.8s3.3-1.1 7.",
   "5-1.1c3.5 0 8.4.9 11.8 3.2.7.5.9 1.4.4 2.1zm3-6.1a1.7 1.7 0 0 1-2.4.5c-4.5-2.8-9.1-3",
   ".4-13-3.3-4.5 0-8.1.9-8.1.9a1.7 1.7 0 1 1-.9-3.3s3.8-1 8.7-1c4.5 0 10 .6 15.2 3.8.8.",
   "5 1 1.6.5 2.4zm3-7.2A2 2 0 0 1 38 22.7c-5.2-3-11.6-3.7-16-3.7-5.3 0-9.4.9-9.5.9a2 2 ",
   "0 1 1-.9-3.9S16.1 15 21.9 15c4.9 0 12 .8 18 4.3 1 .5 1.3 1.8.8 2.7z",
);

/// The Spotify logo, crossed out while the activity is hidden.
pub fn icon(show: bool, on: &str, off: &str) -> String {
   let fill = if show { on } else { off };
   let slash = if show {
      String::new()
   } else {
      format!(
         "<line x1=\"45\" y1=\"4\" x2=\"4\" y2=\"45\" stroke=\"{off}\" stroke-width=\"5\" \
          stroke-linecap=\"round\"/>"
      )
   };
   format!(
      "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 50 50\" width=\"20\" height=\"20\">\
       <path fill=\"{fill}\" d=\"{LOGO}\"/>{slash}</svg>"
   )
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn builds_requests() {
      assert_eq!(connection_path("abc123"), "/users/@me/connections/spotify/abc123");
      assert_eq!(connection_path("a/../b"), "/users/@me/connections/spotify/ab");
      assert_eq!(body(true), "{\"show_activity\":true}");
      assert_eq!(label(false), "Turn on Spotify activity");
   }

   #[test]
   fn draws_icon() {
      assert!(icon(false, "#fff", "#ed4245").contains("<line"));
      assert!(!icon(true, "#fff", "#ed4245").contains("<line"));
      assert_eq!(colour("#1db954", "#fff"), "#1db954");
      assert_eq!(colour("red", "#fff"), "#fff");
   }
}
