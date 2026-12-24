mod logic;

use std::cell::RefCell;

use logic::{
   Kind,
   SOURCES,
};
use sunbird::plugin::{
   commands::{
      Argument,
      Command,
      Outcome,
      Parameter,
      ParameterKind,
      Value,
      declare,
   },
   discord::get,
   host::now,
   http::{
      Method,
      Request,
      fetch,
   },
   json::Value as Json,
   types::Place,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "nsfwOnly",
      title = "Age-restricted channels only",
      description = "Refuse outside channels marked age-restricted, as Discord's rules require",
      default = true
   )]
   nsfw_only: bool,
   #[setting(
      key = "previewByDefault",
      title = "Preview by default",
      description = "Show the picture only to you unless you pick send. Off posts it in chat",
      default = false
   )]
   preview:   bool,
}

thread_local! {
   static COMMAND: RefCell<Option<Command>> = const { RefCell::new(None) };
}

/// Whether the channel is marked age-restricted. DMs and unknown channels count as not.
async fn age_restricted(channel: u64) -> bool {
   let Ok(response) = get(format!("/channels/{channel}")).await else {
      return false;
   };
   (200..300).contains(&response.status)
      && Json::parse(&response.body)
         .and_then(|json| json.get("nsfw").and_then(|value| value.boolean()))
         .unwrap_or(false)
}

fn text_of(value: &Json) -> Option<String> {
   value.text().or_else(|| value.unsigned().map(|number| number.to_string()))
}

fn link_from(kind: Kind, json: &Json, state: &mut u64) -> Option<String> {
   if kind == Kind::Link {
      return json.get("link").and_then(|link| link.text()).and_then(|link| logic::web_link(&link));
   }
   let posts = json.items();
   let post = posts.get(logic::below(state, posts.len()))?;
   if kind == Kind::Tbib {
      let directory = post.get("directory").and_then(|value| text_of(&value))?;
      let image = post.get("image").and_then(|value| value.text())?;
      return logic::tbib(&directory, &image);
   }
   ["file_url", "large_file_url", "sample_url"]
      .into_iter()
      .find_map(|key| post.get(key).and_then(|value| value.text()))
      .and_then(|link| logic::web_link(&link))
}

/// A picture link and the name of the source it came from, trying each source in random order.
async fn find() -> Option<(String, &'static str)> {
   let mut state = now();
   for at in logic::order(state, SOURCES.len()) {
      let source = &SOURCES[at];
      let request = Request {
         method:  Method::Get,
         url:     source.url.to_owned(),
         headers: vec![
            ("Accept".to_owned(), "application/json".to_owned()),
            ("User-Agent".to_owned(), "HaloCord-Sunbird/0.1".to_owned()),
         ],
         body:    None,
      };
      let Ok(response) = fetch(request).await else {
         continue;
      };
      if !(200..300).contains(&response.status) {
         continue;
      }
      let Some(json) = Json::parse(&String::from_utf8_lossy(&response.body)) else {
         continue;
      };
      if let Some(link) = link_from(source.kind, &json, &mut state) {
         return Some((link, source.name));
      }
   }
   None
}

struct Yaoi;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [discord_read, http],
   description: "Adds /yaoi, which posts a random yaoi picture in age-restricted channels",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for Yaoi {
   async fn init() -> Result<(), String> {
      let command = declare(0, "yaoi", "Post a random yaoi picture (NSFW)", None, &[Parameter {
         name:        "preview".to_owned(),
         description: "Only you see it. Leave empty for the setting's choice".to_owned(),
         kind:        ParameterKind::Boolean,
         required:    false,
      }])
      .map_err(|err| format!("{err:?}"))?;
      COMMAND.set(Some(command));
      Ok(())
   }

   async fn command_with(_tag: u32, arguments: Vec<Argument>, place: Place) -> Outcome {
      let options = Options::load();
      let preview = arguments
         .into_iter()
         .find_map(|argument| match argument.value {
            Value::Boolean(on) => Some(on),
            _ => None,
         })
         .unwrap_or(options.preview);
      if options.nsfw_only {
         let Some(channel) = place.channel else {
            return Outcome::Reply("/yaoi only works in a channel.".to_owned());
         };
         if !age_restricted(channel).await {
            return Outcome::Reply(
               "/yaoi only works in channels marked age-restricted.".to_owned(),
            );
         }
      }
      match find().await {
         None => Outcome::Reply(
            "Couldn't fetch a yaoi picture, every source failed. Try again in a moment."
               .to_owned(),
         ),
         Some((link, source)) if preview => Outcome::Reply(logic::preview(&link, source)),
         Some((link, _)) => Outcome::Send(link),
      }
   }
}
