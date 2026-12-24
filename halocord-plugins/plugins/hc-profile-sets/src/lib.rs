//! Profile Sets: save your profile as a named set and put it back later.
//!
//! Equicord's version adds a settings tab that fills Discord's profile editor, so you still press
//! Save. Phoenix has no editor to fill, so `/profileset load` asks first and then changes the
//! profile itself. It covers the display name, avatar, banner, about me, pronouns, profile colours
//! and custom status. Server profiles, avatar decorations, profile effects, nameplates and name
//! styles are left out. Ships switched off because it changes your account.

mod logic;

use std::cell::RefCell;

use logic::{
   Parts,
   Set,
   Status,
};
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
   discord::get,
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   host::now,
   http::{
      Method,
      Request,
      fetch,
   },
   json::Value,
   storage,
   types::Place,
   ui::{
      Choice,
      choose,
      toast,
   },
};

#[derive(sunbird_sdk::Settings)]
#[allow(clippy::struct_excessive_bools)]
struct Options {
   #[setting(key = "commandName", title = "Command name", description = "The slash command's name. It has save, load, list and delete under it", default = "profileset")]
   command:      String,
   #[setting(key = "confirm", title = "Ask before loading", description = "Ask before a set changes your profile", default = true)]
   confirm:      bool,
   #[setting(key = "displayName", title = "Load the display name", description = "", default = true)]
   display_name: bool,
   #[setting(key = "avatar", title = "Load the avatar", description = "Discord limits how often the avatar can change. An avatar that has not changed is skipped", default = true)]
   avatar:       bool,
   #[setting(key = "banner", title = "Load the banner", description = "Needs Nitro", default = true)]
   banner:       bool,
   #[setting(key = "bio", title = "Load the about me", description = "", default = true)]
   bio:          bool,
   #[setting(key = "pronouns", title = "Load the pronouns", description = "", default = true)]
   pronouns:     bool,
   #[setting(key = "colors", title = "Load the profile colours", description = "The two theme colours need Nitro", default = true)]
   colors:       bool,
   #[setting(key = "status", title = "Load the custom status", description = "", default = true)]
   status:       bool,
   #[setting(key = "maxImageMB", title = "Largest image to keep (MB)", description = "Avatars and banners bigger than this are saved without the image", default = 10.0)]
   max_image:    f64,
}

const COMMAND: u32 = 1;

thread_local! {
   static COMMANDS: RefCell<Option<Command>> = const { RefCell::new(None) };
}

fn parts(options: &Options) -> Parts {
   Parts {
      display_name: options.display_name,
      avatar:       options.avatar,
      banner:       options.banner,
      bio:          options.bio,
      pronouns:     options.pronouns,
      colors:       options.colors,
      status:       options.status,
   }
}

fn text(json: &Value, key: &str) -> Option<String> {
   json.get(key)?.text().filter(|text| !text.is_empty())
}

fn colors(list: &Value) -> Vec<u32> {
   list.items().iter().filter_map(|c| u32::try_from(c.unsigned()?).ok()).collect()
}

fn color(json: &Value, key: &str) -> Option<u32> {
   u32::try_from(json.get(key)?.unsigned()?).ok()
}

async fn read(path: &str) -> Result<Value, String> {
   let response = get(path.to_owned()).await.map_err(|err| format!("{err:?}"))?;
   if !(200..300).contains(&response.status) {
      return Err(format!("Discord answered {} for {path}", response.status));
   }
   Value::parse(&response.body).ok_or_else(|| format!("{path} was not JSON"))
}

/// The image at `url` as a `data:` link, when it is no bigger than `limit` bytes.
async fn image(url: &str, limit: usize) -> Option<String> {
   let request = Request { method: Method::Get, url: url.to_owned(), headers: vec![], body: None };
   let response = fetch(request).await.ok()?;
   if !(200..300).contains(&response.status) || response.body.len() > limit {
      return None;
   }
   let mime = response
      .headers
      .iter()
      .find(|(name, _)| name.eq_ignore_ascii_case("content-type"))
      .map_or("image/png", |(_, value)| value.as_str())
      .to_owned();
   Some(logic::data_link(&mime, &response.body))
}

/// The largest image to keep, in bytes, from a setting in megabytes (at most 50).
fn image_limit(megabytes: f64) -> usize {
   if !megabytes.is_finite() || megabytes <= 0.0 {
      return 0;
   }
   #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
   let bytes = (megabytes.min(50.0) * 1_048_576.0) as usize;
   bytes
}

/// Your profile as it is now.
async fn current(label: String, options: &Options) -> Result<Set, String> {
   let me = read("/users/@me").await?;
   let id: u64 = text(&me, "id").and_then(|id| id.parse().ok()).ok_or("no user id")?;
   let profile = read("/users/@me/profile").await.ok();
   let user_profile = profile.as_ref().and_then(|profile| profile.get("user_profile"));
   let limit = image_limit(options.max_image);
   let avatar_hash = text(&me, "avatar");
   let avatar = match &avatar_hash {
      Some(hash) => image(&logic::image_url("avatars", id, hash), limit).await,
      None => None,
   };
   let banner_hash = text(&me, "banner");
   let banner = match &banner_hash {
      Some(hash) => image(&logic::image_url("banners", id, hash), limit).await,
      None => None,
   };
   let theme = user_profile
      .as_ref()
      .and_then(|profile| profile.get("theme_colors"))
      .map(|list| colors(&list))
      .unwrap_or_default();
   let status = read("/users/@me/settings").await.ok().and_then(|settings| {
      let status = settings.get("custom_status")?;
      Some(Status {
         text:       text(&status, "text"),
         emoji_name: text(&status, "emoji_name"),
         emoji_id:   text(&status, "emoji_id").and_then(|id| id.parse().ok()),
      })
   });
   Ok(Set {
      label,
      display_name: text(&me, "global_name"),
      avatar_hash,
      avatar,
      banner_hash,
      banner,
      bio: user_profile.as_ref().and_then(|p| text(p, "bio")).or_else(|| text(&me, "bio")),
      pronouns: user_profile.as_ref().and_then(|profile| text(profile, "pronouns")),
      accent: user_profile
         .as_ref()
         .and_then(|profile| color(profile, "accent_color"))
         .or_else(|| color(&me, "accent_color")),
      theme,
      status,
      saved_at: now(),
   })
}

fn decode(json: &Value) -> Option<Set> {
   let status = json.get("status").and_then(|status| {
      if text(&status, "text").is_none() && text(&status, "emoji_name").is_none() {
         return None;
      }
      Some(Status {
         text:       text(&status, "text"),
         emoji_name: text(&status, "emoji_name"),
         emoji_id:   text(&status, "emoji_id").and_then(|id| id.parse().ok()),
      })
   });
   Some(Set {
      label: text(json, "label")?,
      display_name: text(json, "display_name"),
      avatar: text(json, "avatar"),
      avatar_hash: text(json, "avatar_hash"),
      banner: text(json, "banner"),
      banner_hash: text(json, "banner_hash"),
      bio: text(json, "bio"),
      pronouns: text(json, "pronouns"),
      accent: color(json, "accent"),
      theme: json
         .get("theme")
         .map(|list| colors(&list))
         .unwrap_or_default(),
      status,
      saved_at: json.get("saved_at").and_then(|at| at.unsigned()).unwrap_or(0),
   })
}

fn sets() -> Vec<Set> {
   let mut out: Vec<Set> = storage::keys()
      .iter()
      .filter(|key| key.starts_with("set:"))
      .filter_map(|key| decode(&Value::parse(&storage::get(key)?)?))
      .collect();
   out.sort_by_key(|set| set.label.to_lowercase());
   out
}

async fn patch(path: &str, body: String) -> Result<(), String> {
   if body == "{}" {
      return Ok(());
   }
   let request = Write { method: WriteMethod::Patch, path: path.to_owned(), body: Some(body) };
   match send(request).await {
      Ok(response) if (200..300).contains(&response.status) => Ok(()),
      Ok(response) => Err(format!("{path} answered {}", response.status)),
      Err(err) => Err(format!("{path}: {err:?}")),
   }
}

async fn load(set: &Set, options: &Options) -> String {
   let parts = parts(options);
   let me = read("/users/@me").await.ok();
   let avatar_now = me.as_ref().and_then(|me| text(me, "avatar"));
   let banner_now = me.as_ref().and_then(|me| text(me, "banner"));
   let mut failed = Vec::new();
   let user = logic::user_body(set, parts, avatar_now.as_deref(), banner_now.as_deref());
   if let Err(err) = patch("/users/@me", user).await {
      failed.push(err);
   }
   if let Err(err) = patch("/users/@me/profile", logic::profile_body(set, parts)).await {
      failed.push(err);
   }
   if parts.status
      && let Err(err) = patch("/users/@me/settings", logic::status_body(set.status.as_ref())).await
   {
      failed.push(err);
   }
   if failed.is_empty() {
      format!("Loaded **{}**", set.label)
   } else {
      format!("Loaded **{}**, but some parts did not change: {}", set.label, failed.join("; "))
   }
}

fn argument(invocation: &Invocation, name: &str) -> Option<String> {
   invocation.arguments.iter().find(|arg| arg.name == name).and_then(|arg| match &arg.value {
      OptionValue::Text(text) => Some(text.clone()),
      _ => None,
   })
}

async fn pick(title: &str) -> Option<Set> {
   let sets = sets();
   if sets.is_empty() {
      return None;
   }
   let row = |set: &Set| Choice { label: set.label.clone(), icon: None, danger: false };
   let rows: Vec<Choice> = sets.iter().map(row).collect();
   let at = choose(Some(title.to_owned()), None, rows).await?;
   sets.into_iter().nth(usize::try_from(at).ok()?)
}

async fn find(invocation: &Invocation, title: &str) -> Result<Set, String> {
   match argument(invocation, "name") {
      Some(name) => storage::get(&logic::key(&name))
         .and_then(|json| decode(&Value::parse(&json)?))
         .ok_or_else(|| format!("No set is called \"{}\"", name.trim())),
      None => pick(title).await.ok_or_else(|| "No set picked. Save one with save first".to_owned()),
   }
}

async fn command(invocation: &Invocation) -> String {
   let options = Options::load();
   match invocation.path.last().map(String::as_str).unwrap_or_default() {
      "save" => {
         let label = match logic::label(&argument(invocation, "name").unwrap_or_default()) {
            Ok(label) => label,
            Err(err) => return format!("Not saved: {err}"),
         };
         match current(label, &options).await {
            Ok(set) => match storage::set(&logic::key(&set.label), &logic::encode(&set)) {
               Ok(()) => format!("Saved {}", logic::summary(&set)),
               Err(err) => format!("Not saved: {err:?}"),
            },
            Err(err) => format!("Not saved: {err}"),
         }
      },
      "load" => {
         let set = match find(invocation, "Load a profile set").await {
            Ok(set) => set,
            Err(err) => return err,
         };
         if options.confirm {
            let message = format!("Change your profile to the set \"{}\"?", set.label);
            let rows = vec![
               Choice { label: "Load it".to_owned(), icon: None, danger: true },
               Choice { label: "Cancel".to_owned(), icon: None, danger: false },
            ];
            if choose(Some("Load profile set".to_owned()), Some(message), rows).await != Some(0) {
               return "Nothing changed".to_owned();
            }
         }
         load(&set, &options).await
      },
      "list" => {
         let lines: Vec<String> = sets().iter().map(logic::summary).collect();
         if lines.is_empty() { "No sets saved yet".to_owned() } else { lines.join("\n") }
      },
      "delete" => match find(invocation, "Delete a profile set").await {
         Ok(set) => {
            storage::delete(&logic::key(&set.label));
            format!("Deleted **{}**", set.label)
         },
         Err(err) => err,
      },
      _ => String::new(),
   }
}

fn declare() -> Result<(), String> {
   let name = Options::load().command.trim().to_lowercase();
   COMMANDS.set(None);
   if name.is_empty() {
      return Ok(());
   }
   let named = |required: bool| CommandOption {
      name: "name".to_owned(),
      description: "The set's name".to_owned(),
      kind: OptionKind::Text,
      required,
      max_length: Some(40),
      ..Default::default()
   };
   let branch = |name: &str, description: &str, options: Vec<CommandOption>| {
      Branch::Subcommand(Subcommand {
         name: name.to_owned(),
         description: description.to_owned(),
         options,
      })
   };
   let shape = CommandShape::Subcommands(vec![
      branch("save", "Save your profile as a set", vec![named(true)]),
      branch("load", "Change your profile to a saved set", vec![named(false)]),
      branch("list", "Show your saved sets", vec![]),
      branch("delete", "Delete a saved set", vec![named(false)]),
   ]);
   let command = declare_command(COMMAND, &name, "Save and load profile sets", None, &shape)
      .map_err(|err| format!("could not add /{name} ({err:?})"))?;
   COMMANDS.set(Some(command));
   Ok(())
}

struct ProfileSets;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [discord_read, discord_write, http],
   description: "Save your profile as named sets and switch between them",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for ProfileSets {
   async fn init() -> Result<(), String> {
      declare()
   }

   async fn setting_changed(key: OptionsKey, _settings: Options) {
      if matches!(key, OptionsKey::Command)
         && let Err(err) = declare()
      {
         toast(&format!("Profile Sets: {err}"));
      }
   }

   async fn invoked(tag: u32, invocation: Invocation, _place: Place) -> Outcome {
      if tag != COMMAND {
         return Outcome::None;
      }
      let answer = command(&invocation).await;
      if answer.is_empty() { Outcome::None } else { Outcome::Reply(answer) }
   }
}
