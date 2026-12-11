//! Links plugins open: a `discord.com/channels/...` link opens its channel in
//! Discord itself, and anything else goes to the OS.

/// Hosts whose `/channels/...` links are Discord's own.
const HOSTS: [&str; 5] = [
   "discord.com",
   "www.discord.com",
   "ptb.discord.com",
   "canary.discord.com",
   "discordapp.com",
];

/// The channel a `https://discord.com/channels/<guild or @me>/<channel>`
/// link names, with or without a message id after it.
fn channel_of(url: &str) -> Option<u64> {
   let (scheme, rest) = url.split_once("://")?;
   if !scheme.eq_ignore_ascii_case("https") && !scheme.eq_ignore_ascii_case("http") {
      return None;
   }
   let (host, path) = rest.split_once('/')?;
   if !HOSTS.iter().any(|known| host.eq_ignore_ascii_case(known)) {
      return None;
   }
   let path = path.split(['?', '#']).next()?.trim_end_matches('/');
   let mut parts = path.split('/');
   if parts.next()? != "channels" {
      return None;
   }
   let place = parts.next()?;
   if place != "@me" && place.parse::<u64>().is_err() {
      return None;
   }
   let channel = parts.next()?.parse::<u64>().ok()?;
   if let Some(message) = parts.next() {
      message.parse::<u64>().ok()?;
   }
   if parts.next().is_some() {
      return None;
   }
   Some(channel)
}

/// Opens `url`: a channel link with libdiscord's `select_channel`, else (or
/// when that fails) through the OS.
pub fn open(url: &str) -> Result<(), phoenix_ui_desktop::Error> {
   let Some(channel) = channel_of(url) else {
      return phoenix_ui_desktop::open_url(url);
   };
   let url = url.to_owned();
   // Off the caller's thread: the command may wait on Discord, and plugins
   // call this from threads Discord may itself be waiting on.
   std::thread::Builder::new()
      .name("sunbird-open-link".to_owned())
      .spawn(move || {
         let args = serde_json::json!({ "channel_id": channel.to_string() }).to_string();
         if let Err(err) = phoenix_runtime::discord::command("select_channel", &args) {
            log::warn!("links: a channel link did not open in Discord ({err}); opening it outside");
            if let Err(err) = phoenix_ui_desktop::open_url(&url) {
               log::warn!("links: {err}");
            }
         }
      })
      .map(drop)
      .map_err(|err| {
         phoenix_ui_desktop::Error::Platform {
            message: err.to_string(),
         }
      })
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn channel_links_name_their_channel() {
      assert_eq!(channel_of("https://discord.com/channels/1/2"), Some(2));
      assert_eq!(channel_of("https://discord.com/channels/@me/3"), Some(3));
      assert_eq!(channel_of("https://ptb.discord.com/channels/1/2/4"), Some(2));
      assert_eq!(channel_of("https://Canary.Discord.com/channels/1/2/"), Some(2));
      assert_eq!(channel_of("https://discord.com/channels/1/2?x=1#y"), Some(2));
      assert_eq!(channel_of("http://discordapp.com/channels/1/2"), Some(2));
   }

   #[test]
   fn other_links_are_not_channel_links() {
      for url in [
         "https://discord.com/invite/abc",
         "https://discord.com/channels/1",
         "https://discord.com/channels/x/2",
         "https://discord.com/channels/1/2/3/4",
         "https://discord.com/channels/1/two",
         "https://evil.example/channels/1/2",
         "https://discord.com.evil.example/channels/1/2",
         "discord://discord.com/channels/1/2",
         "spotify:track:1",
      ] {
         assert_eq!(channel_of(url), None, "{url}");
      }
   }
}
