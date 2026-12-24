mod logic;

use std::cell::RefCell;

use sunbird::plugin::{
   commands::{
      Branch,
      Command,
      CommandOption,
      CommandShape,
      Invocation,
      OptionKind,
      OptionValue,
      Outcome,
      Subcommand,
      declare_command,
   },
   http::{
      FetchError,
      Method,
      Request,
      fetch,
   },
   json::Value,
   storage,
   types::Place,
   ui::{
      set_app_icon,
      toast,
   },
};

const CURRENT: &str = "current";

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "iconUrl",
      title = "Icon link",
      description = "A link to a PNG of at most 1 MiB, used when no icon from /appicon is picked. Leave empty to only use /appicon",
      default = ""
   )]
   url:     String,
   #[setting(
      key = "applyAtStart",
      title = "Use it every start",
      description = "Put your icon back each time Discord starts",
      default = true
   )]
   start:   bool,
   #[setting(
      key = "toast",
      title = "Say when it changes",
      description = "Show a short note when the icon changes",
      default = true
   )]
   toast:   bool,
   #[setting(key = "command", title = "Command name", description = "The slash command that manages your icons", default = "appicon")]
   command: String,
}

thread_local! {
   static COMMAND: RefCell<Option<Command>> = const { RefCell::new(None) };
}

fn fetch_error(err: &FetchError) -> String {
   match err {
      FetchError::BadUrl => "that link is not valid".to_owned(),
      FetchError::Timeout => "the link took too long".to_owned(),
      FetchError::TooLarge => "the picture is far too big".to_owned(),
      FetchError::Network(why) => format!("the link could not be reached ({why})"),
   }
}

async fn download(url: &str) -> Result<Vec<u8>, String> {
   if !logic::web(url) {
      return Err("the link must start with https:// or http://".to_owned());
   }
   let request = Request { method: Method::Get, url: url.trim().to_owned(), headers: Vec::new(), body: None };
   let response = fetch(request).await.map_err(|err| fetch_error(&err))?;
   if !(200..300).contains(&response.status) {
      return Err(format!("the link answered HTTP {}", response.status));
   }
   logic::check(&response.body).map_err(|refused| refused.say())?;
   Ok(response.body)
}

fn apply(png: Option<Vec<u8>>) -> Result<(), String> {
   set_app_icon(png.as_deref()).map_err(|err| format!("Discord's icon could not be changed ({})", err.name()))
}

fn saved_names() -> Vec<String> {
   let mut names: Vec<String> =
      storage::keys().into_iter().filter_map(|key| key.strip_prefix(logic::PREFIX).map(str::to_owned)).collect();
   names.sort();
   names
}

fn saved(name: &str) -> Option<Vec<u8>> {
   let text = storage::get(&format!("{}{name}", logic::PREFIX))?;
   logic::decode(&Value::parse(&text)?.text()?)
}

fn keep(name: &str, png: &[u8]) -> Result<(), String> {
   let names = saved_names();
   if names.len() >= logic::MOST_ICONS && !names.iter().any(|kept| kept == name) {
      return Err(format!("{} icons are already kept. Forget one first", logic::MOST_ICONS));
   }
   let json = hcs_logic::json::string(&logic::encode(png));
   storage::set(&format!("{}{name}", logic::PREFIX), &json).map_err(|err| format!("could not keep it ({})", err.name()))
}

fn current() -> Option<String> {
   Value::parse(&storage::get(CURRENT)?)?.text().filter(|name| !name.is_empty())
}

fn set_current(name: Option<&str>) {
   match name {
      Some(name) => {
         let _ = storage::set(CURRENT, &hcs_logic::json::string(name));
      },
      None => storage::delete(CURRENT),
   }
}

/// What the icon should be now: the picked one, else the settings link.
async fn restore(options: &Options) -> Result<Option<String>, String> {
   if let Some(name) = current()
      && let Some(png) = saved(&name)
   {
      apply(Some(png))?;
      return Ok(Some(name));
   }
   if options.url.trim().is_empty() {
      return Ok(None);
   }
   let png = download(&options.url).await?;
   apply(Some(png))?;
   Ok(Some("the settings link".to_owned()))
}

fn text(invocation: &Invocation, name: &str) -> Option<String> {
   invocation.arguments.iter().find(|argument| argument.name == name).and_then(|argument| match &argument.value {
      OptionValue::Text(text) => Some(text.trim().to_owned()).filter(|text| !text.is_empty()),
      _ => None,
   })
}

fn declare(options: &Options) -> Result<(), String> {
   COMMAND.set(None);
   let name = options.command.trim().to_lowercase();
   let named = |required: bool, description: &str| CommandOption {
      name: "name".to_owned(),
      description: description.to_owned(),
      kind: OptionKind::Text,
      required,
      max_length: Some(logic::MOST_NAME as u32),
      ..Default::default()
   };
   let file = CommandOption {
      name: "file".to_owned(),
      description: "A PNG of at most 1 MiB".to_owned(),
      kind: OptionKind::Attachment,
      required: false,
      ..Default::default()
   };
   let link = CommandOption {
      name: "link".to_owned(),
      description: "A link to a PNG of at most 1 MiB".to_owned(),
      kind: OptionKind::Text,
      required: false,
      ..Default::default()
   };
   let branch = |name: &str, description: &str, options: Vec<CommandOption>| {
      Branch::Subcommand(Subcommand { name: name.to_owned(), description: description.to_owned(), options })
   };
   let shape = CommandShape::Subcommands(vec![
      branch("set", "Use a PNG as Discord's icon and keep it", vec![file, link, named(false, "A name to keep it under")]),
      branch("use", "Switch to a kept icon", vec![named(true, "The kept icon's name")]),
      branch("list", "Show your kept icons", vec![]),
      branch("forget", "Forget a kept icon", vec![named(true, "The kept icon's name")]),
      branch("reset", "Go back to Discord's own icon", vec![]),
   ]);
   let command = declare_command(0, &name, "Change Discord's app icon", None, &shape)
      .map_err(|err| format!("could not add /{name} ({err:?})"))?;
   COMMAND.set(Some(command));
   Ok(())
}

async fn set(invocation: &Invocation) -> Result<String, String> {
   let file = invocation.arguments.iter().find_map(|argument| match &argument.value {
      OptionValue::Attachment(file) => Some(file),
      _ => None,
   });
   let (png, guess) = match (file, text(invocation, "link")) {
      (Some(file), _) => {
         logic::check(&file.bytes).map_err(|refused| refused.say())?;
         (file.bytes.clone(), logic::name_from_file(&file.filename))
      },
      (None, Some(link)) => {
         let png = download(&link).await?;
         let guess = link.rsplit('/').next().and_then(logic::name_from_file);
         (png, guess)
      },
      (None, None) => return Err("add a file or a link".to_owned()),
   };
   let name = text(invocation, "name").and_then(|name| logic::clean_name(&name)).or(guess).unwrap_or_else(|| "icon".to_owned());
   keep(&name, &png)?;
   apply(Some(png))?;
   set_current(Some(&name));
   Ok(format!("Discord's icon is now **{name}**."))
}

async fn run(invocation: &Invocation) -> Result<String, String> {
   match invocation.path.last().map(String::as_str).unwrap_or_default() {
      "set" => set(invocation).await,
      "use" => {
         let name = text(invocation, "name").and_then(|name| logic::clean_name(&name)).ok_or("name an icon")?;
         let png = saved(&name).ok_or_else(|| format!("no kept icon is called {name}"))?;
         apply(Some(png))?;
         set_current(Some(&name));
         Ok(format!("Discord's icon is now **{name}**."))
      },
      "list" => {
         let names = saved_names();
         if names.is_empty() {
            return Ok("No kept icons yet. Add one with `set`.".to_owned());
         }
         let now = current();
         let rows: Vec<String> = names
            .iter()
            .map(|name| if now.as_deref() == Some(name) { format!("- **{name}** (in use)") } else { format!("- {name}") })
            .collect();
         Ok(format!("Kept icons, {} of {}:\n{}", names.len(), logic::MOST_ICONS, rows.join("\n")))
      },
      "forget" => {
         let name = text(invocation, "name").and_then(|name| logic::clean_name(&name)).ok_or("name an icon")?;
         if saved(&name).is_none() {
            return Err(format!("no kept icon is called {name}"));
         }
         storage::delete(&format!("{}{name}", logic::PREFIX));
         if current().as_deref() == Some(&name) {
            set_current(None);
            apply(None)?;
            return Ok(format!("Forgot **{name}** and went back to Discord's own icon."));
         }
         Ok(format!("Forgot **{name}**."))
      },
      "reset" => {
         set_current(None);
         apply(None)?;
         Ok("Discord's own icon is back.".to_owned())
      },
      other => Err(format!("unknown part {other}")),
   }
}

struct CustomAppIcons;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [http],
   description: "Changes Discord's app icon on Windows to a PNG of your own, from a link in settings or the /appicon command, and keeps up to 10 to switch between",
   version: "0.1.0",
   author: "HaloCord (from TestCord's CustomAppIcons)",
)]
impl Plugin for CustomAppIcons {
   async fn init() -> Result<(), String> {
      let options = Options::load();
      declare(&options)?;
      if options.start
         && let Err(why) = restore(&options).await
      {
         toast(&format!("Custom App Icons: {why}"));
      }
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      let result = match key {
         OptionsKey::Command => declare(&settings).map(|()| None),
         OptionsKey::Url => {
            set_current(None);
            if settings.url.trim().is_empty() { apply(None).map(|()| None) } else { restore(&settings).await }
         },
         OptionsKey::Start | OptionsKey::Toast => Ok(None),
      };
      match result {
         Ok(Some(name)) if settings.toast => toast(&format!("Custom App Icons: now using {name}")),
         Ok(_) => {},
         Err(why) => toast(&format!("Custom App Icons: {why}")),
      }
   }

   async fn invoked(_tag: u32, invocation: Invocation, _place: Place) -> Outcome {
      match run(&invocation).await {
         Ok(said) => Outcome::Reply(said),
         Err(why) => Outcome::Reply(format!("Could not change the icon: {why}.")),
      }
   }
}
