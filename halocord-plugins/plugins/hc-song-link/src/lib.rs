//! Song Link: a shared song's other music services, under the message, from the message's menu and
//! with `/musiclink`.
//!
//! Ported from Equicord's SongLink. song.link's public API answers 401
//! (`PUBLIC_API_ACCESS_DEPRECATED`), so like the original this reads song.link's own page.

mod logic;

use std::{
   cell::RefCell,
   collections::{
      HashMap,
      HashSet,
   },
   rc::Rc,
};

use logic::{
   Place as Service,
   SERVICES,
   Song,
};
use sunbird::plugin::{
   commands::{
      Argument,
      Command,
      Outcome,
      Parameter,
      ParameterKind,
      Value as ArgumentValue,
      declare,
   },
   entities::Message,
   host::{
      current_user,
      defer,
   },
   http::{
      Method,
      Request,
      fetch,
   },
   json::Value,
   log::{
      Level,
      write,
   },
   settings::{
      self,
      Choice as SettingChoice,
      Kind,
      Select,
      Spec,
      SwitchSpec,
      Value as SettingValue,
   },
   stores::drawn_message,
   types::Place,
   ui::{
      Action,
      Choice,
      Decorator,
      MessageAction,
      Piece,
      Rendered,
      add_message_action,
      choose,
      copy,
      decorate,
      open_url,
      toast,
   },
};
use sunbird_sdk::Decoration;

const LABEL: &str = "label";
const DOES: &str = "does";
const FAVOURITE: &str = "favourite";
const COUNTRY: &str = "userCountry";
const METADATA: &str = "includeMetadata";
const SHOW: &str = "show";
const NATIVE: &str = "native";
const MENU_LABEL: &str = "Open Song In…";
/// Songs kept in memory.
const KEPT: usize = 300;

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {
   /// The row in a message's menu.
   Menu,
   /// The links under a message.
   Card,
   /// `/musiclink`.
   Command,
}

#[derive(Default)]
struct State {
   menu:    Option<Action>,
   card:    Option<Decorator>,
   command: Option<Command>,
   /// What song.link said about each link; None when it had nothing.
   songs:   HashMap<String, Option<Rc<Song>>>,
   pending: HashSet<String>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn switch(key: &str, default: bool) -> bool {
   match settings::get(key) {
      SettingValue::Switch(on) => on,
      _ => default,
   }
}

fn words(key: &str, default: &str) -> String {
   match settings::get(key) {
      SettingValue::Text(text) => text,
      _ => default.to_owned(),
   }
}

fn define() {
   let spec = |key: &str, title: &str, description: &str, kind: Kind| Spec {
      key: key.to_owned(),
      title: title.to_owned(),
      description: Some(description.to_owned()),
      kind,
   };
   let on = || Kind::Switch(SwitchSpec { default: true, holds: None });
   let does = [
      ("pick", "Pick a service and open it"),
      ("favourite", "Open my favourite service"),
      ("page", "Copy the song.link page"),
   ];
   let mut specs = vec![
      spec(
         COUNTRY,
         "Country",
         "Country used for lookup (Two letter country code)",
         Kind::Text("AU".to_owned()),
      ),
      spec(
         METADATA,
         "Include metadata",
         "Include the track title and artist name as a header in what /musiclink sends",
         on(),
      ),
      spec(
         LABEL,
         "Menu row label",
         "The text of the row on messages with song links",
         Kind::Text(MENU_LABEL.to_owned()),
      ),
      spec(
         DOES,
         "What the menu row does",
         "Pick a service each time, open your favourite, or copy the song.link page",
         Kind::Select(Select {
            options: does
               .iter()
               .map(|(value, label)| SettingChoice { value: (*value).to_owned(), label: (*label).to_owned() })
               .collect(),
            default: "pick".to_owned(),
         }),
      ),
      spec(
         FAVOURITE,
         "Favourite service",
         "song.link's name for it, like spotify, appleMusic, tidal, youtubeMusic or deezer",
         Kind::Text("spotify".to_owned()),
      ),
   ];
   for (key, name, app) in SERVICES {
      specs.push(spec(&logic::setting(SHOW, key), name, "Show if available", on()));
      if *app {
         specs.push(spec(
            &logic::setting(NATIVE, key),
            &format!("{name}: open in desktop app"),
            "Open in desktop app",
            on(),
         ));
      }
   }
   settings::define(&specs);
}

fn shown(service: &str) -> bool {
   switch(&logic::setting(SHOW, service), true)
}

fn target(place: &Service) -> String {
   let app = SERVICES.iter().any(|(key, _, app)| *app && *key == place.service)
      && switch(&logic::setting(NATIVE, &place.service), true);
   place.target(app).to_owned()
}

fn add_row() -> Result<(), String> {
   STATE.with_borrow_mut(|state| state.menu = None);
   let action = add_message_action(Hook::Menu.into(), &MessageAction {
      row:         Choice { label: words(LABEL, MENU_LABEL), icon: None, danger: false },
      priority:    0,
      conditional: true,
      children:    Vec::new(),
   })
   .map_err(|err| format!("message action: {}", err.name()))?;
   STATE.with_borrow_mut(|state| state.menu = Some(action));
   Ok(())
}

/// What song.link knows about `link`.
async fn look_up(link: &str) -> Result<Song, String> {
   let url = logic::page_url(link, &words(COUNTRY, "AU"));
   let request = Request { method: Method::Get, url, headers: Vec::new(), body: None };
   let response = fetch(request).await.map_err(|err| format!("{err:?}"))?;
   if response.status != 200 {
      return Err(format!("song.link said {}", response.status));
   }
   let html = String::from_utf8_lossy(&response.body);
   let data = logic::page_data(&html)
      .and_then(Value::parse)
      .and_then(|json| json.get("props")?.get("pageProps")?.get("pageData"))
      .ok_or("song.link's page has changed")?;
   let words = |json: &Value, key: &str| json.get(key)?.text().filter(|text| !text.is_empty());
   let about = data.get("entityData");
   let places = data
      .get("sections")
      .map(|sections| sections.items())
      .unwrap_or_default()
      .iter()
      .flat_map(|section| section.get("links").map(|links| links.items()).unwrap_or_default())
      .filter_map(|entry| {
         Some(Service {
            service: words(&entry, "platform")?,
            url:     words(&entry, "url")?,
            native:  words(&entry, "nativeAppUriDesktop"),
         })
      })
      .collect();
   Ok(Song {
      title: about.as_ref().and_then(|about| words(about, "title")),
      artist: about.as_ref().and_then(|about| words(about, "artistName")).unwrap_or_default(),
      page: words(&data, "pageUrl"),
      places,
   })
}

/// The song behind `link`, asked for once.
async fn song(link: &str) -> Result<Rc<Song>, String> {
   if let Some(Some(song)) = STATE.with_borrow(|state| state.songs.get(link).cloned()) {
      return Ok(song);
   }
   let found = look_up(link).await.map(Rc::new);
   STATE.with_borrow_mut(|state| {
      if state.songs.len() >= KEPT {
         state.songs.clear();
      }
      state.songs.insert(link.to_owned(), found.as_ref().ok().cloned());
   });
   found
}

/// The links under a message `text`, as Discord markup.
fn cards(text: &str) -> Option<String> {
   let links: Vec<String> =
      logic::song_links(text).into_iter().filter(|link| logic::has_card(link)).collect();
   if links.is_empty() {
      return None;
   }
   let mut seen = HashSet::new();
   let parts: Vec<String> = STATE.with_borrow(|state| {
      links
         .iter()
         .filter_map(|link| match state.songs.get(link) {
            None => Some("Loading song link...".to_owned()),
            Some(None) => None,
            Some(Some(song)) => {
               if song.title.is_some() && !seen.insert((song.title.clone(), song.artist.clone())) {
                  return None;
               }
               let links: Vec<(String, String)> = song
                  .places
                  .iter()
                  .filter(|place| shown(&place.service))
                  .map(|place| (logic::service(&place.service), target(place)))
                  .collect();
               Some(logic::card(song, &links)).filter(|card| !card.is_empty())
            },
         })
         .collect()
   });
   (!parts.is_empty()).then(|| parts.join("\n"))
}

fn open(url: &str) {
   if let Err(err) = open_url(url) {
      toast(&format!("Could not open it: {}", err.name()));
   }
}

struct SongLink;

#[sunbird_sdk::plugin(
   platform: "desktop",
   tags: Hook,
   grants: [http, gateway],
   description: "Adds streaming service links below song links, through song.link",
   version: "0.2.2",
   author: "DavidHiFi",
)]
impl Plugin for SongLink {
   async fn init() -> Result<(), String> {
      define();
      let card = decorate(Hook::Card.into(), Decoration::MessageContentMarkup.name(), 0)
         .inspect_err(|err| write(Level::Warn, &format!("hc-song-link: no line under messages: {}", err.name())))
         .ok();
      let url = Parameter {
         name:        "url".to_owned(),
         description: "Music link (Spotify, Deezer, YouTube, Tidal, Apple Music, SoundCloud)".to_owned(),
         kind:        ParameterKind::Text,
         required:    true,
      };
      let does = "Convert a music link to other streaming platforms.";
      let command = declare(Hook::Command.into(), "musiclink", does, None, &[url])
         .inspect_err(|err| write(Level::Info, &format!("hc-song-link: no /musiclink: {err:?}")))
         .ok();
      STATE.with_borrow_mut(|state| {
         state.card = card;
         state.command = command;
      });
      add_row()
   }

   async fn setting_changed(key: String, _value: SettingValue) {
      if key == LABEL {
         let _ = add_row();
         return;
      }
      STATE.with_borrow_mut(|state| {
         if key == COUNTRY {
            state.songs.clear();
         }
         if let Some(card) = &state.card {
            card.invalidate(None);
         }
      });
   }

   fn render(_tag: Hook, id: u64) -> Option<Rendered> {
      let content = drawn_message(id)?.content;
      if !content.contains("https://") {
         return None;
      }
      let text = cards(&content)?;
      let unknown = STATE.with_borrow(|state| {
         logic::song_links(&content)
            .iter()
            .any(|link| logic::has_card(link) && !state.songs.contains_key(link))
      });
      if unknown {
         defer(Hook::Card.into(), id);
      }
      Some(Rendered { pieces: vec![Piece { text, color: None, icons: Vec::new() }], tint: None })
   }

   async fn deferred(_tag: Hook, id: u64) {
      let Some(message) = drawn_message(id) else {
         return;
      };
      for link in logic::song_links(&message.content).into_iter().filter(|link| logic::has_card(link)) {
         let asked = STATE.with_borrow_mut(|state| {
            !state.songs.contains_key(&link) && state.pending.insert(link.clone())
         });
         if !asked {
            continue;
         }
         if let Err(err) = song(&link).await {
            write(Level::Info, &format!("hc-song-link: {err}"));
         }
         STATE.with_borrow_mut(|state| {
            state.pending.remove(&link);
            // The same song may be under other messages too.
            if let Some(card) = &state.card {
               card.invalidate(None);
            }
         });
      }
   }

   async fn command_with(_tag: Hook, arguments: Vec<Argument>, _place: Place) -> Outcome {
      let link = arguments.into_iter().find_map(|argument| match argument.value {
         ArgumentValue::Text(text) if argument.name == "url" => Some(text.trim().to_owned()),
         _ => None,
      });
      let Some(link) = link.filter(|link| !link.is_empty()) else {
         return Outcome::Reply("Please provide a music link.".to_owned());
      };
      toast("This will take a moment...");
      let account = current_user();
      let Ok(song) = song(&link).await else {
         return Outcome::Reply("Failed to resolve music link".to_owned());
      };
      // It sends as the account in front, which may have changed while song.link answered.
      if account.is_none() || current_user() != account {
         return Outcome::Reply("You switched accounts, so nothing was sent".to_owned());
      }
      let links: Vec<(String, String)> = SERVICES
         .iter()
         .filter(|(key, ..)| shown(key))
         .filter_map(|(key, name, _)| {
            let place = song.places.iter().find(|place| place.service == *key)?;
            Some(((*name).to_owned(), place.url.clone()))
         })
         .collect();
      logic::reply(&song, &links, switch(METADATA, true)).map_or_else(
         || Outcome::Reply("No alternative platforms found for this link.".to_owned()),
         Outcome::Send,
      )
   }

   fn action_visible(_tag: Hook, message: &Message) -> bool {
      message.content().is_some_and(|text| !logic::song_links(&text).is_empty())
   }

   async fn message_action(_tag: Hook, _child: Option<u32>, message: &Message) {
      let Some(link) = message.content().and_then(|text| logic::song_links(&text).into_iter().next()) else {
         toast("No song link here");
         return;
      };
      let song = match song(&link).await {
         Ok(song) => song,
         Err(err) => {
            toast(&err);
            return;
         },
      };
      match words(DOES, "pick").as_str() {
         "page" => match &song.page {
            Some(page) => {
               copy(page);
               toast("Copied the song.link page");
            },
            None => toast("song.link has no page for it"),
         },
         "favourite" => {
            let favourite = words(FAVOURITE, "spotify");
            let favourite = favourite.trim();
            match song.places.iter().find(|place| place.service.eq_ignore_ascii_case(favourite)) {
               Some(place) => open(&target(place)),
               None => toast(&format!("Not on {}", logic::service(favourite))),
            }
         },
         _ => {
            let mut places: Vec<&Service> = song.places.iter().filter(|place| shown(&place.service)).collect();
            if places.is_empty() {
               toast("song.link found no services");
               return;
            }
            places.sort_by_key(|place| logic::service(&place.service));
            let rows: Vec<Choice> = places
               .iter()
               .map(|place| Choice { label: logic::service(&place.service), icon: None, danger: false })
               .collect();
            if let Some(picked) = choose(Some("Open in".to_owned()), None, rows).await
               && let Some(place) = places.get(picked as usize)
            {
               open(&target(place));
            }
         },
      }
   }
}
