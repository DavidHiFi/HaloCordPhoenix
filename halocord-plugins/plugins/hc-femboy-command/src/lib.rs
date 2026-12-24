mod logic;

use std::cell::RefCell;

use logic::{
   Dice,
   Source,
};
use sunbird::plugin::{
   commands::{
      Argument,
      Command,
      Outcome,
      Parameter,
      ParameterKind,
      Value as Arg,
      declare,
   },
   host,
   http::{
      Method,
      Request,
      fetch,
   },
   json::Value,
   types::Place,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(key = "danbooru", title = "Danbooru", description = "Search Danbooru, general rating only", default = true)]
   danbooru:       bool,
   #[setting(key = "danbooruTags", title = "Danbooru tags", description = "Tags to search, split with spaces. Rating tags are ignored", default = "otoko_no_ko solo")]
   danbooru_tags:  String,
   #[setting(key = "safebooru", title = "Safebooru", description = "Search Safebooru, safe and general ratings only", default = true)]
   safebooru:      bool,
   #[setting(key = "safebooruTags", title = "Safebooru tags", description = "Tags to search, split with spaces. Rating tags are ignored", default = "otoko_no_ko solo")]
   safebooru_tags: String,
   #[setting(key = "konachan", title = "Konachan", description = "Search Konachan's safe site, safe rating only", default = true)]
   konachan:       bool,
   #[setting(key = "konachanTags", title = "Konachan tags", description = "Tags to search, split with spaces. Rating tags are ignored", default = "otoko_no_ko")]
   konachan_tags:  String,
   #[setting(key = "yandere", title = "Yande.re", description = "Search Yande.re, safe rating only", default = true)]
   yandere:        bool,
   #[setting(key = "yandereTags", title = "Yande.re tags", description = "Tags to search, split with spaces. Rating tags are ignored", default = "trap")]
   yandere_tags:   String,
   #[setting(key = "source", title = "Say the source", description = "Add which site the picture came from", default = true)]
   source:         bool,
   #[setting(key = "command", title = "Command name", description = "The slash command to type, without the slash", default = "femboy")]
   command:        String,
}

impl Options {
   fn sources(&self) -> Vec<(Source, &str)> {
      [
         (Source::Danbooru, self.danbooru, self.danbooru_tags.as_str()),
         (Source::Safebooru, self.safebooru, self.safebooru_tags.as_str()),
         (Source::Konachan, self.konachan, self.konachan_tags.as_str()),
         (Source::Yandere, self.yandere, self.yandere_tags.as_str()),
      ]
      .into_iter()
      .filter(|(_, on, _)| *on)
      .map(|(source, _, tags)| (source, tags))
      .collect()
   }
}

thread_local! {
   static COMMAND: RefCell<Option<Command>> = const { RefCell::new(None) };
}

fn register(name: &str) {
   COMMAND.set(None);
   let name = name.trim().trim_start_matches('/').to_lowercase();
   let name = if name.is_empty() { "femboy".to_owned() } else { name };
   let preview = [Parameter {
      name:        "preview".to_owned(),
      description: "Only you see it, nothing is posted".to_owned(),
      kind:        ParameterKind::Boolean,
      required:    false,
   }];
   COMMAND.set(declare(0, &name, "Posts a random safe-rated femboy picture", None, &preview).ok());
}

fn text(post: &Value, key: &str) -> Option<String> {
   post.get(key).and_then(|value| value.text())
}

async fn picture(source: Source, tags: &str, dice: &mut Dice) -> Option<String> {
   let response = fetch(Request {
      method:  Method::Get,
      url:     source.url(tags),
      headers: vec![("Accept".to_owned(), "application/json".to_owned())],
      body:    None,
   })
   .await
   .ok()?;
   if !(200..300).contains(&response.status) {
      return None;
   }
   let posts = Value::parse(&String::from_utf8_lossy(&response.body))?.items();
   let links: Vec<String> = posts
      .iter()
      .filter(|post| logic::safe(text(post, "rating").as_deref()))
      .filter_map(|post| {
         ["file_url", "large_file_url", "sample_url"].iter().find_map(|key| text(post, key).as_deref().and_then(logic::absolute))
      })
      .collect();
   links.get(dice.roll(links.len())).cloned()
}

struct FemboyCommand;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [http],
   description: "/femboy posts a random safe-rated femboy picture from four picture sites, trying the next when one fails",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for FemboyCommand {
   async fn init() -> Result<(), String> {
      register(&Options::load().command);
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      if matches!(key, OptionsKey::Command) {
         register(&settings.command);
      }
   }

   async fn command_with(_tag: u32, arguments: Vec<Argument>, _place: Place) -> Outcome {
      let preview = arguments.into_iter().any(|argument| matches!(argument.value, Arg::Boolean(true)));
      let options = Options::load();
      let mut sources = options.sources();
      if sources.is_empty() {
         return Outcome::Reply("Turn on at least one picture site in the settings".to_owned());
      }
      let mut dice = Dice::new(host::now());
      dice.shuffle(&mut sources);
      for (source, tags) in sources {
         let Some(link) = picture(source, tags, &mut dice).await else {
            continue;
         };
         let said = if options.source { format!("{link}\n-# Source: {}", source.name()) } else { link };
         return if preview { Outcome::Reply(said) } else { Outcome::Send(said) };
      }
      Outcome::Reply("Couldn't get a picture, every site failed or found nothing. Try again in a moment".to_owned())
   }
}
