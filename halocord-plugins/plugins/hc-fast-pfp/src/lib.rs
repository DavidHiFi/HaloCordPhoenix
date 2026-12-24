mod logic;

use std::cell::RefCell;

use sunbird::plugin::{
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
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
      toast,
   },
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "label",
      title = "Menu row label",
      description = "The text of the row on a message's menu",
      default = "Use as my profile"
   )]
   label:   String,
   #[setting(key = "banner", title = "Offer banner", description = "Also offer setting the picture as your banner (needs Nitro)", default = true)]
   banner:  bool,
   #[setting(
      key = "embeds",
      title = "Embedded pictures too",
      description = "Offer pictures shown by links, not only uploaded files",
      default = true
   )]
   embeds:  bool,
   #[setting(key = "confirm", title = "Ask first", description = "Ask before changing your profile", default = true)]
   confirm: bool,
}

thread_local! {
   static ROW: RefCell<Option<Action>> = const { RefCell::new(None) };
}

const TARGETS: [(&str, &str, &str); 2] = [("Profile picture", "avatar", "profile picture"), ("Profile banner", "banner", "banner")];

fn choice(label: &str, danger: bool) -> Choice {
   Choice {
      label: label.to_owned(),
      icon: None,
      danger,
   }
}

fn add_row(options: &Options) -> Result<(), String> {
   ROW.set(None);
   let children = if options.banner {
      TARGETS.iter().map(|(label, ..)| choice(label, false)).collect()
   } else {
      Vec::new()
   };
   let action = add_message_action(0, &MessageAction {
      row: choice(&options.label, false),
      priority: 0,
      conditional: true,
      children,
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
      matches!(end.to_ascii_lowercase().as_str(), "jpg" | "jpeg" | "jfif" | "png" | "webp" | "gif")
   })
}

/// Name and the links to try, for each picture on `message`.
fn pictures(message: &Message, embeds: bool) -> Vec<(String, Vec<String>)> {
   let mut found: Vec<(String, Vec<String>)> = Vec::new();
   for file in message.attachments() {
      if !is_picture(file.filename().as_deref(), file.content_type().as_deref()) {
         continue;
      }
      let links: Vec<String> = [file.url(), file.proxy_url()].into_iter().flatten().collect();
      if !links.is_empty() {
         found.push((file.filename().unwrap_or_else(|| "picture".to_owned()), links));
      }
   }
   if embeds {
      for embed in message.embeds() {
         for media in [embed.image(), embed.thumbnail()].into_iter().flatten() {
            let links: Vec<String> = [media.url(), media.proxy_url()].into_iter().flatten().collect();
            let Some(first) = links.first() else {
               continue;
            };
            if found.iter().any(|(_, seen)| seen.contains(first)) {
               continue;
            }
            let path = first.split(['?', '#']).next().unwrap_or(first);
            let name = path.rsplit('/').next().filter(|name| !name.is_empty()).unwrap_or("embed");
            found.push((name.to_owned(), links));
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

async fn apply(name: &str, links: &[String], target: usize, options: &Options) {
   let Some(&(_, field, words)) = TARGETS.get(target) else {
      return;
   };
   if options.confirm {
      let asked = choose(
         Some(format!("Change your {words}?")),
         Some(format!("{name} becomes your {words}.")),
         vec![choice("Change it", true), choice("Cancel", false)],
      )
      .await;
      if asked != Some(0) {
         return;
      }
   }
   let bytes = match download(links).await {
      Ok(bytes) => bytes,
      Err(err) => {
         toast(&format!("Couldn't download {name}: {err}"));
         return;
      },
   };
   let body = match logic::body(field, &bytes) {
      Ok(body) => body,
      Err(err) => {
         toast(&err);
         return;
      },
   };
   let request = Write {
      method: WriteMethod::Patch,
      path:   "/users/@me".to_owned(),
      body:   Some(body),
   };
   match send(request).await {
      Ok(response) if (200..300).contains(&response.status) => toast(&format!("Your {words} is updated")),
      Ok(response) => {
         let why = logic::reason(&response.body).unwrap_or_else(|| format!("HTTP {}", response.status));
         toast(&format!("Discord said no: {why}"));
      },
      Err(err) => toast(&format!("Couldn't reach Discord: {err:?}")),
   }
}

struct FastPfp;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [http, discord_write],
   description: "Sets a picture from a message as your profile picture or banner in two clicks",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for FastPfp {
   async fn init() -> Result<(), String> {
      add_row(&Options::load())
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      if matches!(key, OptionsKey::Label | OptionsKey::Banner) {
         let _ = add_row(&settings);
      }
   }

   fn action_visible(_tag: u32, message: &Message) -> bool {
      !pictures(message, Options::load().embeds).is_empty()
   }

   async fn message_action(_tag: u32, child: Option<u32>, message: &Message) {
      let options = Options::load();
      let target = child.map_or(0, |child| child as usize);
      let mut found = pictures(message, options.embeds);
      let picked = match found.len() {
         0 => {
            toast("No picture in this message");
            return;
         },
         1 => 0,
         _ => {
            let rows = found.iter().map(|(name, _)| choice(name, false)).collect();
            let Some(picked) = choose(Some("Use which picture?".to_owned()), None, rows).await else {
               return;
            };
            picked as usize
         },
      };
      if picked < found.len() {
         let (name, links) = found.swap_remove(picked);
         apply(&name, &links, target, &options).await;
      }
   }
}
