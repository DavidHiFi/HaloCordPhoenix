//! Which links are a video Discord hosts, with no Sunbird calls, so it tests on the host.

const HOSTS: [&str; 4] = [
   "cdn.discordapp.com",
   "media.discordapp.net",
   "images-ext-1.discordapp.net",
   "images-ext-2.discordapp.net",
];
const ENDINGS: [&str; 7] = [".mp4", ".m4v", ".webm", ".mov", ".mkv", ".ogv", ".avi"];

/// Whether `url` is plain `https` on one of Discord's media hosts, with no login or port in it, so
/// nothing else can be handed to mpv.
#[must_use]
pub fn hosted(url: &str) -> bool {
   url.strip_prefix("https://")
      .and_then(|rest| rest.split(['/', '?', '#']).next())
      .is_some_and(|host| HOSTS.contains(&host))
}

/// Whether the path of `url` ends like a video file.
#[must_use]
pub fn video_name(url: &str) -> bool {
   let path = url.split(['?', '#']).next().unwrap_or(url).to_ascii_lowercase();
   ENDINGS.iter().any(|ending| path.ends_with(ending))
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn only_discord_hosts() {
      assert!(hosted("https://cdn.discordapp.com/attachments/1/2/a.mp4?ex=1"));
      assert!(!hosted("http://cdn.discordapp.com/a.mp4"));
      assert!(!hosted("https://cdn.discordapp.com@evil.example/a.mp4"));
      assert!(!hosted("https://cdn.discordapp.com:81/a.mp4"));
      assert!(!hosted("--script=evil"));
   }

   #[test]
   fn reads_the_ending() {
      assert!(video_name("https://x/a.MP4?ex=1"));
      assert!(!video_name("https://x/a.png?b=.mp4"));
   }
}
