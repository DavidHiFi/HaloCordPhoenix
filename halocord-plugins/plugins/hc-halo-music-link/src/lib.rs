//! Music Link: `/musiclink <link>` asks song.link for a song shared from one music service and
//! posts its link with a line for each service it is on, in the order and choice of services the
//! settings give. David's Song Link opens a shared song; this one shares it.
mod logic;

use std::cell::RefCell;

use sunbird::plugin::{
   commands::{
      Argument,
      Command,
      Outcome,
      Parameter,
      ParameterKind,
      Value as CommandValue,
      declare,
   },
   http::{
      Method,
      Request,
      fetch,
   },
   host::current_user,
   json::Value,
   types::Place,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "services",
      title = "Services",
      description = "song.link's names for the services to list, in order, separated by commas",
      default = "amazonMusic, spotify, itunes, appleMusic, youtube, youtubeMusic, google, googleMusic, pandora, deezer, tidal, amazonStore, soundcloud, napster, yandex, spinrilla, audius, audiomack, anghami, boomplay, bandcamp"
   )]
   services: String,
   #[setting(
      key = "userCountry",
      title = "Country",
      description = "Two-letter country code for store links",
      default = "AU"
   )]
   country:  String,
}

thread_local! {
   static COMMAND: RefCell<Option<Command>> = const { RefCell::new(None) };
}

/// Each service song.link found the song on, with its link, read from song.link's page for the
/// song: its public API answers 401 (`PUBLIC_API_ACCESS_DEPRECATED`) since late 2026.
async fn look_up(link: &str, country: &str) -> Result<Vec<(String, String)>, String> {
   let request = Request { method: Method::Get, url: logic::page_url(link, country), headers: Vec::new(), body: None };
   let response = fetch(request).await.map_err(|err| format!("{err:?}"))?;
   if response.status != 200 {
      return Err(format!("song.link answered {}", response.status));
   }
   let html = String::from_utf8_lossy(&response.body);
   let data = logic::page_data(&html).and_then(Value::parse).ok_or("song.link's page has changed")?;
   let sections = data
      .get("props")
      .and_then(|props| props.get("pageProps")?.get("pageData")?.get("sections"))
      .map(|sections| sections.items())
      .unwrap_or_default();
   Ok(sections
      .iter()
      .flat_map(|section| section.get("links").map(|links| links.items()).unwrap_or_default())
      .filter_map(|entry| Some((entry.get("platform")?.text()?, entry.get("url")?.text()?)))
      .collect())
}

struct MusicLink;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [http],
   warning: "/musiclink sends a message as you, with links from song.link",
   description: "Adds /musiclink, which posts a song's link with a line for each music service it is on, from song.link",
   version: "0.1.0",
   author: "Halo",
)]
impl Plugin for MusicLink {
   async fn init() -> Result<(), String> {
      let command = declare(0, "musiclink", "Posts a song with its link on every music service, from song.link", None, &[
         Parameter {
            name:        "link".to_owned(),
            description: "A Spotify, Apple Music, YouTube Music, TIDAL or other song link".to_owned(),
            kind:        ParameterKind::Text,
            required:    true,
         },
      ])
      .map_err(|err| format!("/musiclink: {err:?}"))?;
      COMMAND.set(Some(command));
      Ok(())
   }

   async fn command_with(_tag: u32, arguments: Vec<Argument>, place: Place) -> Outcome {
      let typed = arguments.iter().find_map(|argument| {
         match &argument.value {
            CommandValue::Text(text) => Some(text.clone()),
            _ => None,
         }
      });
      let Some(link) = typed.as_deref().and_then(logic::song_link) else {
         return Outcome::Reply("Give a song link from Spotify, Apple Music, YouTube Music, TIDAL or another music service".to_owned());
      };
      if place.channel.is_none() {
         return Outcome::Reply("Open a channel first".to_owned());
      }
      let options = Options::load();
      let account = current_user();
      match look_up(&link, &options.country).await {
         Ok(found) if found.is_empty() => Outcome::Reply("song.link does not know that song".to_owned()),
         // Sunbird sends as the account in front; a switch while song.link answered stops it.
         Ok(_) if account.is_none() || current_user() != account => {
            Outcome::Reply("You switched accounts, so nothing was sent".to_owned())
         },
         Ok(found) => Outcome::Send(logic::message(&link, &found, &logic::services(&options.services))),
         Err(err) => Outcome::Reply(format!("Could not ask song.link: {err}")),
      }
   }
}
