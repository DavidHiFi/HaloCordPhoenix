mod logic;

use std::cell::RefCell;

use sunbird::plugin::{
   entities::Message,
   http::{
      Method,
      Request,
      fetch,
   },
   ui::{
      Action,
      Choice,
      MessageAction,
      add_message_action,
      choose,
      copy,
      open_url,
      toast,
   },
};

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum MapSite {
   #[choice(value = "google", label = "Google Maps")]
   Google,
   #[choice(value = "osm", label = "OpenStreetMap")]
   Osm,
   #[choice(value = "none", label = "No map button")]
   None,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "label",
      title = "Menu row label",
      description = "The text of the row on a message's menu",
      default = "Scan Metadata"
   )]
   label:   String,
   #[setting(
      key = "embeds",
      title = "Scan embedded pictures too",
      description = "Offer pictures shown by links, not only uploaded files",
      default = true
   )]
   embeds:  bool,
   #[setting(
      key = "maxLength",
      title = "Longest value shown",
      description = "Cut each value to this many characters. 0 shows all of it",
      default = 300.0
   )]
   length:  f64,
   #[setting(
      key = "mapSite",
      title = "Map for photo locations",
      description = "Which map the Open map button uses when a photo has a location",
      default = MapSite::Google
   )]
   map:     MapSite,
   #[setting(
      key = "toast",
      title = "Say when copied",
      description = "Show a short note after copying the report",
      default = true
   )]
   toast:   bool,
}

thread_local! {
   static ROW: RefCell<Option<Action>> = const { RefCell::new(None) };
}

fn add_row(label: String) -> Result<(), String> {
   ROW.set(None);
   let action = add_message_action(0, &MessageAction {
      row:         Choice {
         label,
         icon: None,
         danger: false,
      },
      priority:    0,
      conditional: true,
      children:    Vec::new(),
   })
   .map_err(|err| format!("message action: {}", err.name()))?;
   ROW.set(Some(action));
   Ok(())
}

fn is_picture(name: Option<&str>, kind: Option<&str>) -> bool {
   if kind.is_some_and(|kind| kind.starts_with("image/")) {
      return true;
   }
   name.and_then(|name| name.rsplit_once('.')).is_some_and(|(_, end)| {
      matches!(end.to_ascii_lowercase().as_str(), "jpg" | "jpeg" | "jfif" | "png" | "webp")
   })
}

/// Name, type and the links to try, for each picture on `message`.
fn pictures(message: &Message, embeds: bool) -> Vec<(String, String, Vec<String>)> {
   let mut found = Vec::new();
   for file in message.attachments() {
      let (name, kind) = (file.filename(), file.content_type());
      if !is_picture(name.as_deref(), kind.as_deref()) {
         continue;
      }
      let links: Vec<String> = [file.url(), file.proxy_url()].into_iter().flatten().collect();
      if !links.is_empty() {
         found.push((name.unwrap_or_else(|| "picture".to_owned()), kind.unwrap_or_default(), links));
      }
   }
   if embeds {
      for embed in message.embeds() {
         for media in [embed.image(), embed.thumbnail()].into_iter().flatten() {
            let links: Vec<String> = [media.url(), media.proxy_url()].into_iter().flatten().collect();
            let Some(first) = links.first() else {
               continue;
            };
            if found.iter().any(|(_, _, seen): &(String, String, Vec<String>)| seen.contains(first)) {
               continue;
            }
            let path = first.split(['?', '#']).next().unwrap_or(first);
            let name = path.rsplit('/').next().filter(|name| !name.is_empty()).unwrap_or("embed");
            found.push((name.to_owned(), String::new(), links));
         }
      }
   }
   found
}

async fn download(links: &[String]) -> Result<Vec<u8>, String> {
   let mut last = "no link".to_owned();
   for url in links {
      match fetch(Request {
         method:  Method::Get,
         url:     url.clone(),
         headers: Vec::new(),
         body:    None,
      })
      .await
      {
         Ok(response) if response.status == 200 => return Ok(response.body),
         Ok(response) => last = format!("HTTP {}", response.status),
         Err(err) => last = format!("{err:?}"),
      }
   }
   Err(last)
}

async fn scan(name: &str, kind: &str, links: &[String], options: &Options) {
   let bytes = match download(links).await {
      Ok(bytes) => bytes,
      Err(err) => {
         toast(&format!("Could not download {name}: {err}"));
         return;
      },
   };
   let report = logic::scan(&bytes);
   let kind = if kind.is_empty() { "picture" } else { kind };
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped to 100000")]
   let limit = options.length.clamp(0.0, 100_000.0) as usize;
   let text = logic::render(name, kind, bytes.len(), &report, limit);
   let map = match (&report.gps, options.map) {
      (Some(gps), MapSite::Google) => Some(logic::map_url(gps, false)),
      (Some(gps), MapSite::Osm) => Some(logic::map_url(gps, true)),
      _ => None,
   };
   let button = |label: &str| {
      Choice {
         label:  label.to_owned(),
         icon:   None,
         danger: false,
      }
   };
   let mut buttons = vec![button("Copy report")];
   if map.is_some() {
      buttons.push(button("Open map"));
   }
   buttons.push(button("Close"));
   match (choose(Some("Picture metadata".to_owned()), Some(text.clone()), buttons).await, map) {
      (Some(0), _) => {
         copy(&logic::render(name, kind, bytes.len(), &report, 0));
         if options.toast {
            toast(&format!("Copied the metadata of {name}"));
         }
      },
      (Some(1), Some(link)) if open_url(&link).is_err() => {
         copy(&link);
         toast("Could not open the map, so its link was copied");
      },
      _ => {},
   }
}

struct MetadataScanner;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [http],
   description: "Adds Scan Metadata to messages with pictures, showing camera details, photo location, PNG text and AI image prompts",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for MetadataScanner {
   async fn init() -> Result<(), String> {
      add_row(Options::load().label)
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      if matches!(key, OptionsKey::Label) {
         let _ = add_row(settings.label);
      }
   }

   fn action_visible(_tag: u32, message: &Message) -> bool {
      !pictures(message, Options::load().embeds).is_empty()
   }

   async fn message_action(_tag: u32, _child: Option<u32>, message: &Message) {
      let options = Options::load();
      let mut found = pictures(message, options.embeds);
      let picked = match found.len() {
         0 => {
            toast("No picture in this message");
            return;
         },
         1 => 0,
         _ => {
            let rows: Vec<Choice> = found
               .iter()
               .map(|(name, ..)| {
                  Choice {
                     label:  name.clone(),
                     icon:   None,
                     danger: false,
                  }
               })
               .collect();
            let Some(picked) = choose(Some("Scan which picture?".to_owned()), None, rows).await else {
               return;
            };
            picked as usize
         },
      };
      if picked < found.len() {
         let (name, kind, links) = found.swap_remove(picked);
         scan(&name, &kind, &links, &options).await;
      }
   }
}
