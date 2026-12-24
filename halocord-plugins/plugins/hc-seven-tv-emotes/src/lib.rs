mod logic;

use std::cell::{
   Cell,
   RefCell,
};

use logic::Emote;
use sunbird::plugin::{
   commands::{
      Argument,
      Command,
      Outcome,
      Parameter,
      ParameterKind,
      Suggestion,
      declare,
   },
   host::{
      defer,
      sleep,
   },
   http::{
      Method,
      Request,
      fetch,
   },
   json::Value,
   types::Place,
   ui::{
      Completion,
      Completions,
      add_completions,
      toast,
   },
};

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Still {
   #[choice(value = "png", label = "PNG")]
   Png,
   #[choice(value = "webp", label = "WebP")]
   Webp,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Moving {
   #[choice(value = "gif", label = "GIF")]
   Gif,
   #[choice(value = "webp", label = "WebP")]
   Webp,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "globalEmoteSet",
      title = "7TV's global emotes",
      description = "Include the emotes every 7TV user has",
      default = true
   )]
   global:    bool,
   #[setting(
      key = "emoteSetIds",
      title = "Your emote sets",
      description = "7TV emote set ids or links, split by commas. Their emotes win over global ones with the same name",
      default = ""
   )]
   sets:      String,
   #[setting(
      key = "colonList",
      title = "In the : list",
      description = "Offer the emotes when you type : in the message box",
      default = true
   )]
   colon:     bool,
   #[setting(
      key = "command",
      title = "Command name",
      description = "The name you type after the slash to send an emote. Empty turns the command off",
      default = "7tv"
   )]
   name:      String,
   #[setting(
      key = "sendEmoteScale",
      title = "Size",
      description = "1 is smallest, 4 is largest",
      default = 3.0
   )]
   scale:     f64,
   #[setting(
      key = "staticImageFormat",
      title = "Still emote format",
      description = "PNG shows everywhere. WebP is smaller",
      default = Still::Png
   )]
   still:     Still,
   #[setting(
      key = "animatedImageFormat",
      title = "Moving emote format",
      description = "GIF moves everywhere. WebP is smaller",
      default = Moving::Gif
   )]
   moving:    Moving,
   #[setting(
      key = "refreshHours",
      title = "Refresh every (hours)",
      description = "How often the emote lists are fetched again. 0 fetches only when Discord starts",
      default = 6.0
   )]
   refresh:   f64,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Send,
   Load,
}

thread_local! {
   static EMOTES: RefCell<Vec<Emote>> = const { RefCell::new(Vec::new()) };
   static ROWS: RefCell<Option<Completions>> = const { RefCell::new(None) };
   static COMMAND: RefCell<Option<Command>> = const { RefCell::new(None) };
   /// Bumped on every reload so an older refresh loop ends.
   static RUN: Cell<u64> = const { Cell::new(0) };
}

fn text(json: &Value, key: &str) -> String {
   json.get(key).and_then(|inner| inner.text()).unwrap_or_default()
}

async fn emote_set(id: &str) -> Result<Vec<Emote>, String> {
   let request = Request {
      method:  Method::Get,
      url:     format!("https://7tv.io/v3/emote-sets/{id}"),
      headers: vec![("Accept".to_owned(), "application/json".to_owned())],
      body:    None,
   };
   let reply = fetch(request).await.map_err(|err| format!("{err:?}"))?;
   if reply.status == 404 {
      return Err(format!("no emote set {id}"));
   }
   if !(200..300).contains(&reply.status) {
      return Err(format!("7TV answered {}", reply.status));
   }
   let json = Value::parse(&String::from_utf8_lossy(&reply.body))
      .ok_or_else(|| "7TV sent something unreadable".to_owned())?;
   let list = json.get("emotes").map(|emotes| emotes.items()).unwrap_or_default();
   Ok(list
      .iter()
      .filter_map(|emote| {
         let data = emote.get("data")?;
         let host = data.get("host")?;
         let files = host.get("files").map(|files| files.items()).unwrap_or_default();
         Some(Emote {
            name:     text(emote, "name"),
            host:     text(&host, "url"),
            animated: data.get("animated").and_then(|flag| flag.boolean()).unwrap_or(false),
            files:    files.iter().map(|file| text(file, "name")).collect(),
         })
      })
      .collect())
}

fn place_rows(options: &Options) {
   ROWS.set(None);
   if !options.colon {
      return;
   }
   let scale = scale(options);
   let rows: Vec<Completion> = EMOTES.with_borrow(|emotes| {
      emotes
         .iter()
         .map(|emote| Completion {
            name:   emote.name.clone(),
            insert: logic::link(emote, scale, still(options), moving(options)),
         })
         .collect()
   });
   if !rows.is_empty() {
      ROWS.set(add_completions(&rows).ok());
   }
}

fn place_command(name: &str) {
   COMMAND.set(None);
   let name: String = name
      .trim()
      .trim_start_matches('/')
      .chars()
      .filter(|letter| letter.is_ascii_alphanumeric() || matches!(letter, '-' | '_'))
      .collect::<String>()
      .to_ascii_lowercase();
   if name.is_empty() {
      return;
   }
   let parameter = Parameter {
      name:        "emote".to_owned(),
      description: "The emote's name".to_owned(),
      kind:        ParameterKind::Text,
      required:    true,
   };
   match declare(Hook::Send.into(), &name, "Send a 7TV emote", None, &[parameter]) {
      Ok(command) => {
         let _ = command.suggest("emote");
         COMMAND.set(Some(command));
      },
      Err(err) => toast(&format!("7TV Emotes: /{name} is unavailable ({err:?})")),
   }
}

#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
fn scale(options: &Options) -> u8 {
   options.scale.round().clamp(1.0, 4.0) as u8
}

fn still(options: &Options) -> &'static str {
   match options.still {
      Still::Png => "png",
      Still::Webp => "webp",
   }
}

fn moving(options: &Options) -> &'static str {
   match options.moving {
      Moving::Gif => "gif",
      Moving::Webp => "webp",
   }
}

/// Fetches every chosen set again and redraws the `:` rows. Says which sets failed.
async fn load() {
   let options = Options::load();
   let mut ids = logic::set_ids(&options.sets);
   if options.global {
      ids.push("global".to_owned());
   }
   let mut sets = Vec::new();
   let mut failed = Vec::new();
   for id in ids {
      match emote_set(&id).await {
         Ok(set) => sets.push(set),
         Err(err) => failed.push(err),
      }
   }
   if !failed.is_empty() {
      toast(&format!("7TV Emotes could not load: {}", failed.join(", ")));
   }
   if sets.is_empty() && !failed.is_empty() {
      // Keeps the last good list when 7TV is down.
      return;
   }
   EMOTES.set(logic::merge(sets));
   place_rows(&Options::load());
}

fn reload() {
   let run = RUN.get() + 1;
   RUN.set(run);
   defer(Hook::Load.into(), run);
}

struct SevenTvEmotes;

#[sunbird_sdk::plugin(
   settings: Options,
   tags: Hook,
   grants: [http],
   description: "7TV emotes in the : list and /7tv, sent as image links, from 7TV's free public list",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for SevenTvEmotes {
   async fn init() -> Result<(), String> {
      place_command(&Options::load().name);
      reload();
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      match key {
         OptionsKey::Name => place_command(&options.name),
         OptionsKey::Global | OptionsKey::Sets | OptionsKey::Refresh => reload(),
         _ => place_rows(&options),
      }
   }

   async fn deferred(_tag: Hook, id: u64) {
      while RUN.get() == id {
         load().await;
         let hours = Options::load().refresh;
         if hours <= 0.0 {
            return;
         }
         // Sleep is capped at an hour, so long waits are slept an hour at a time.
         #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
         let mut left = (hours.clamp(0.25, 168.0) * 60.0) as u32;
         while left > 0 && RUN.get() == id {
            let step = left.min(60);
            sleep(step * 60_000).await;
            left -= step;
         }
      }
   }

   async fn command(_tag: Hook, args: String, _place: Place) -> Outcome {
      let options = Options::load();
      let typed = args.trim().trim_matches(':');
      let found = EMOTES.with_borrow(|emotes| {
         let exact = emotes.iter().find(|emote| emote.name == typed);
         exact
            .or_else(|| logic::search(emotes, typed, 1).into_iter().next())
            .map(|emote| logic::link(emote, scale(&options), still(&options), moving(&options)))
      });
      match found {
         Some(link) => Outcome::Send(link),
         None if EMOTES.with_borrow(Vec::is_empty) => {
            Outcome::Reply("7TV Emotes has no emotes loaded yet. Check its settings.".to_owned())
         },
         None => Outcome::Reply(format!("No 7TV emote is called \"{typed}\".")),
      }
   }

   async fn suggestions(
      _tag: Hook,
      _parameter: String,
      typed: String,
      _arguments: Vec<Argument>,
      _place: Place,
   ) -> Vec<Suggestion> {
      EMOTES.with_borrow(|emotes| {
         logic::search(emotes, &typed, 25)
            .into_iter()
            .map(|emote| {
               let kind = if emote.animated { " (moving)" } else { "" };
               Suggestion { label: format!("{}{kind}", emote.name), value: emote.name.clone() }
            })
            .collect()
      })
   }
}
