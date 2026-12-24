//! Which links an activity holds, kept apart so it can be tested on the host.

use std::collections::HashMap;

/// Most people whose links are remembered at once.
pub const MOST_PEOPLE: usize = 5000;

/// One activity button as the gateway sends it: someone else's carry only a label, your own
/// carry the link too.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Button {
   pub index: usize,
   pub label: String,
   pub url:   Option<String>,
}

/// The parts of one activity this plugin reads.
#[derive(Clone, Debug, Default)]
pub struct Activity {
   pub kind:    u64,
   pub name:    String,
   pub details: Option<String>,
   pub url:     Option<String>,
   pub sync_id: Option<String>,
   pub session: Option<String>,
   pub app:     Option<u64>,
   pub buttons: Vec<Button>,
   /// Discord's own Spotify activity, known by its `spotify:` id or party, so it still counts
   /// when another plugin (Show Song Name) has put the song in place of its name.
   pub spotify: bool,
}

/// A button that came with only a label gets the link at its place in `metadata.button_urls`,
/// which some presences carry for other people's buttons. The index is the button's place in the
/// presence's own `buttons` list, counted before any button is skipped.
#[must_use]
pub fn with_metadata_url(mut button: Button, urls: &[String]) -> Button {
   if button.url.as_deref().is_none_or(|url| !web(url)) {
      button.url = urls.get(button.index).filter(|url| web(url)).cloned();
   }
   button
}

/// Where a link comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
   /// Known already.
   Url(String),
   /// Button `index` of an activity, read from Discord's activity metadata when picked.
   Button { user: u64, session: String, app: u64, index: usize },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LinkKind {
   Button,
   Stream,
   Song,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
   pub label:  String,
   pub target: Target,
   kind:       LinkKind,
}

impl Link {
   pub fn enabled(&self, wanted: Wanted) -> bool {
      match self.kind {
         LinkKind::Button => wanted.buttons,
         LinkKind::Stream => wanted.streams,
         LinkKind::Song => wanted.songs,
      }
   }
}

/// Which kinds of link to offer.
#[derive(Clone, Copy)]
pub struct Wanted {
   pub buttons: bool,
   pub streams: bool,
   pub songs:   bool,
}

/// Only web links are copied, so a status can't hand over a `file:` or script link.
#[must_use]
pub fn web(url: &str) -> bool {
   let lower = url.trim().to_ascii_lowercase();
   lower.starts_with("https://") || lower.starts_with("http://")
}

/// Every link in `activities`, in the order Discord shows them.
#[must_use]
pub fn links(user: u64, activities: &[Activity]) -> Vec<Link> {
   let mut out = Vec::new();
   for activity in activities {
      if activity.kind == 1
         && let Some(url) = activity.url.as_deref().filter(|url| web(url))
      {
         let label = activity.details.as_deref().filter(|text| !text.is_empty()).unwrap_or(&activity.name);
         out.push(Link { label: format!("Stream: {label}"), target: Target::Url(url.to_owned()), kind: LinkKind::Stream });
      }
      if activity.kind == 2
         && (activity.spotify || activity.name.eq_ignore_ascii_case("spotify"))
         && let Some(track) = activity.sync_id.as_deref().filter(|id| id.chars().all(char::is_alphanumeric) && !id.is_empty())
      {
         let song = activity.details.as_deref().unwrap_or("Song");
         out.push(Link {
            label:  format!("Spotify: {song}"),
            target: Target::Url(format!("https://open.spotify.com/track/{track}")),
            kind:   LinkKind::Song,
         });
      }
      for button in &activity.buttons {
         let label = format!("{}: {}", activity.name, button.label);
         if let Some(url) = button.url.as_deref().filter(|url| web(url)) {
            out.push(Link { label, target: Target::Url(url.to_owned()), kind: LinkKind::Button });
         } else if let (Some(session), Some(app)) = (&activity.session, activity.app) {
            out.push(Link {
               label,
               target: Target::Button { user, session: session.clone(), app, index: button.index },
               kind: LinkKind::Button,
            });
         }
      }
   }
   out
}

/// The metadata path that holds an activity's button links.
#[must_use]
pub fn metadata_path(user: u64, session: &str, app: u64) -> String {
   format!("/users/{user}/sessions/{session}/activities/{app}/metadata")
}

/// The remembered links, per person, with a cap so the map never grows without end.
#[derive(Default)]
pub struct Cache {
   people: HashMap<u64, Vec<Link>>,
}

impl Cache {
   pub fn put(&mut self, user: u64, links: Vec<Link>) {
      if links.is_empty() {
         self.people.remove(&user);
         return;
      }
      if self.people.len() >= MOST_PEOPLE && !self.people.contains_key(&user) {
         // Drop an arbitrary entry; a fresh presence brings it back.
         if let Some(&old) = self.people.keys().next() {
            self.people.remove(&old);
         }
      }
      self.people.insert(user, links);
   }

   #[must_use]
   pub fn get(&self, user: u64) -> &[Link] {
      self.people.get(&user).map_or(&[], Vec::as_slice)
   }

   pub fn clear(&mut self) {
      self.people.clear();
   }

   /// Only tests read the size; the plugin itself never needs it.
   #[cfg(test)]
   #[must_use]
   pub fn len(&self) -> usize {
      self.people.len()
   }

   #[cfg(test)]
   #[must_use]
   pub fn is_empty(&self) -> bool {
      self.people.is_empty()
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   fn game() -> Activity {
      Activity {
         kind: 0,
         name: "Minecraft".to_owned(),
         session: Some("abc".to_owned()),
         app: Some(42),
         buttons: vec![Button { index: 0, label: "Join".to_owned(), url: None }, Button {
            index: 1,
            label: "Site".to_owned(),
            url:   Some("https://example.com".to_owned()),
         }],
         ..Activity::default()
      }
   }

   #[test]
   fn buttons_without_links_point_at_metadata() {
      let found = links(7, &[game()]);
      assert_eq!(found.len(), 2);
      assert_eq!(found[0].label, "Minecraft: Join");
      assert_eq!(found[0].target, Target::Button { user: 7, session: "abc".to_owned(), app: 42, index: 0 });
      assert_eq!(found[1].target, Target::Url("https://example.com".to_owned()));
   }

   #[test]
   fn button_without_session_is_skipped() {
      let mut activity = game();
      activity.session = None;
      let found = links(7, &[activity]);
      assert_eq!(found.len(), 1);
   }

   #[test]
   fn stream_and_song() {
      let stream = Activity {
         kind: 1,
         name: "Twitch".to_owned(),
         details: Some("Speedrun".to_owned()),
         url: Some("https://twitch.tv/someone".to_owned()),
         ..Activity::default()
      };
      let song = Activity {
         kind: 2,
         name: "Spotify".to_owned(),
         details: Some("Blinding Lights".to_owned()),
         sync_id: Some("0VjIjW4GlUZAMYd2vXMi3b".to_owned()),
         ..Activity::default()
      };
      let found = links(1, &[stream, song]);
      assert_eq!(found[0].label, "Stream: Speedrun");
      assert_eq!(found[1].target, Target::Url("https://open.spotify.com/track/0VjIjW4GlUZAMYd2vXMi3b".to_owned()));
   }

   #[test]
   fn renamed_spotify_song_still_links() {
      let song = Activity {
         kind: 2,
         name: "Blinding Lights".to_owned(),
         details: Some("Blinding Lights".to_owned()),
         sync_id: Some("0VjIjW4GlUZAMYd2vXMi3b".to_owned()),
         spotify: true,
         ..Activity::default()
      };
      let found = links(1, std::slice::from_ref(&song));
      assert_eq!(found[0].target, Target::Url("https://open.spotify.com/track/0VjIjW4GlUZAMYd2vXMi3b".to_owned()));
      assert!(links(1, &[Activity { spotify: false, ..song }]).is_empty());
   }

   #[test]
   fn metadata_links_fill_label_only_buttons() {
      let urls = ["https://example.com/join".to_owned(), String::new()];
      let label = |index, text: &str| Button { index, label: text.to_owned(), url: None };
      let mut activity = game();
      activity.session = None;
      activity.buttons = vec![with_metadata_url(label(0, "Join"), &urls), with_metadata_url(label(1, "Site"), &urls)];
      let found = links(7, &[activity]);
      assert_eq!(found.len(), 1);
      assert_eq!(found[0].target, Target::Url("https://example.com/join".to_owned()));
      // A button skipped before this one doesn't shift the links: "Join" at place 1 gets link 1.
      let both = ["https://a.example".to_owned(), "https://b.example".to_owned()];
      assert_eq!(with_metadata_url(label(1, "Join"), &both).url.as_deref(), Some("https://b.example"));
      assert_eq!(with_metadata_url(label(2, "Join"), &both).url, None);
      // Your own buttons carry their link already; it stays.
      let own = Button { index: 0, label: "Site".to_owned(), url: Some("https://example.com".to_owned()) };
      assert_eq!(with_metadata_url(own, &both).url.as_deref(), Some("https://example.com"));
   }

   #[test]
   fn cached_links_follow_current_settings() {
      let mut cache = Cache::default();
      cache.put(1, links(1, &[game()]));
      let mut wanted = Wanted { buttons: false, streams: true, songs: true };
      assert!(!cache.get(1).iter().any(|link| link.enabled(wanted)));

      wanted.buttons = true;
      assert_eq!(cache.get(1).iter().filter(|link| link.enabled(wanted)).count(), 2);
   }

   #[test]
   fn lookup_keeps_original_index_after_a_skipped_button() {
      let mut activity = game();
      activity.buttons = vec![Button { index: 2, label: "Watch".to_owned(), url: None }];
      let found = links(7, &[activity]);
      assert_eq!(found[0].target, Target::Button { user: 7, session: "abc".to_owned(), app: 42, index: 2 });
   }

   #[test]
   fn odd_links_are_refused() {
      assert!(!web("javascript:alert(1)"));
      assert!(!web("file:///c:/x"));
      assert!(web("HTTPS://x.y"));
      let mut activity = game();
      activity.buttons[1].url = Some("javascript:x".to_owned());
      activity.session = None;
      assert!(links(1, &[activity]).is_empty());
   }

   #[test]
   fn bad_track_id_is_skipped() {
      let song = Activity { kind: 2, name: "Spotify".to_owned(), sync_id: Some("../x".to_owned()), ..Activity::default() };
      assert!(links(1, &[song]).is_empty());
   }

   #[test]
   fn cache_forgets_empty_and_caps() {
      let mut cache = Cache::default();
      cache.put(1, links(1, &[game()]));
      assert_eq!(cache.get(1).len(), 2);
      cache.put(1, Vec::new());
      assert!(cache.get(1).is_empty());
      for user in 0..(MOST_PEOPLE as u64 + 10) {
         cache.put(user, links(user, &[game()]));
      }
      assert_eq!(cache.len(), MOST_PEOPLE);
      cache.clear();
      assert!(cache.is_empty());
   }

   #[test]
   fn metadata_route() {
      assert_eq!(metadata_path(1, "s", 2), "/users/1/sessions/s/activities/2/metadata");
   }
}
