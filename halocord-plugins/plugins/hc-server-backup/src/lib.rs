mod logic;

use std::cell::RefCell;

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
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   host::{
      now,
      sleep,
   },
   json::Value as Json,
   storage,
   types::Place,
   ui::toast,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "delay",
      title = "Pause between changes",
      description = "Milliseconds to wait between each role or channel a restore makes",
      default = 600.0
   )]
   delay:      f64,
   #[setting(
      key = "overwrites",
      title = "Restore channel permissions",
      description = "Copy each channel's permission overwrites onto the channels a restore makes",
      default = true
   )]
   overwrites: bool,
   #[setting(
      key = "progress",
      title = "Show progress",
      description = "Show a toast as a restore moves from roles to channels",
      default = true
   )]
   progress:   bool,
}

const INDEX: &str = "backups";
const SAVE: u32 = 0;
const LIST: u32 = 1;
const DELETE: u32 = 2;
const RESTORE: u32 = 3;
const ROLE_FIELDS: [&str; 5] = ["color", "permissions", "hoist", "mentionable", "unicode_emoji"];
const CHANNEL_FIELDS: [&str; 7] =
   ["type", "topic", "nsfw", "rate_limit_per_user", "bitrate", "user_limit", "position"];

thread_local! {
   static COMMANDS: RefCell<Vec<Command>> = const { RefCell::new(Vec::new()) };
}

fn parameter(name: &str, description: &str, kind: ParameterKind, required: bool) -> Parameter {
   Parameter { name: name.to_owned(), description: description.to_owned(), kind, required }
}

fn names() -> Vec<String> {
   storage::get(INDEX)
      .and_then(|text| Json::parse(&text))
      .map(|list| list.items().into_iter().filter_map(|item| item.text()).collect())
      .unwrap_or_default()
}

fn save_names(names: &[String]) -> Result<(), String> {
   storage::set(INDEX, &logic::index_text(names)).map_err(|err| err.name().to_owned())
}

async fn read(path: String) -> Result<Json, String> {
   let response = get(path.clone()).await.map_err(|err| format!("{err:?}"))?;
   if !(200..300).contains(&response.status) {
      return Err(format!("Discord said {} for {path}", response.status));
   }
   Json::parse(&response.body).ok_or_else(|| format!("Discord sent no JSON for {path}"))
}

async fn save(guild: u64) -> String {
   let backup = async {
      let server = read(format!("/guilds/{guild}")).await?;
      let roles = read(format!("/guilds/{guild}/roles")).await?;
      let channels = read(format!("/guilds/{guild}/channels")).await?;
      let out = Json::parse("{}").ok_or("no JSON")?;
      out.set("id", &logic::quote(&guild.to_string()));
      for key in ["name", "icon", "description"] {
         if let Some(value) = server.get(key) {
            out.set(key, &value.to_text());
         }
      }
      out.set("timestamp", &now().to_string());
      out.set("roles", &roles.to_text());
      out.set("channels", &channels.to_text());
      let title = server.get("name").and_then(|name| name.text()).unwrap_or_default();
      Ok::<_, String>((title, out, roles.items().len(), channels.items().len()))
   };
   let (title, out, roles, channels) = match backup.await {
      Ok(parts) => parts,
      Err(err) => return format!("Could not back up this server: {err}"),
   };
   let mut taken = names();
   let name = logic::next_name(&title, &taken);
   if let Err(err) = storage::set(&logic::backup_key(&name), &out.to_text()) {
      return format!("Could not save the backup: {}", err.name());
   }
   taken.push(name.clone());
   if let Err(err) = save_names(&taken) {
      return format!("Saved the backup but not the list of backups: {err}");
   }
   format!("Saved {name}: {roles} roles and {channels} channels.")
}

fn list() -> String {
   let taken = names();
   if taken.is_empty() {
      return "No backups yet. Use /backupsave in a server.".to_owned();
   }
   let lines: Vec<String> = taken
      .iter()
      .map(|name| {
         let backup = storage::get(&logic::backup_key(name)).and_then(|text| Json::parse(&text));
         let count = |key: &str| {
            backup.as_ref().and_then(|backup| backup.get(key)).map_or(0, |list| list.items().len())
         };
         format!("- {name}: {} roles, {} channels", count("roles"), count("channels"))
      })
      .collect();
   format!("{} backups:\n{}", taken.len(), lines.join("\n"))
}

fn delete(typed: &str) -> String {
   let mut taken = names();
   let Some(name) = logic::find(&taken, typed).cloned() else {
      return format!("No backup is called {typed}. /backuplist shows them.");
   };
   storage::delete(&logic::backup_key(&name));
   taken.retain(|old| *old != name);
   match save_names(&taken) {
      Ok(()) => format!("Deleted {name}."),
      Err(err) => format!("Deleted {name} but could not save the list: {err}"),
   }
}

/// Makes something with a POST and gives back the new thing's id.
async fn make(path: String, body: String) -> Result<String, String> {
   let write = Write { method: WriteMethod::Post, path, body: Some(body) };
   let response = send(write).await.map_err(|err| format!("{err:?}"))?;
   if !(200..300).contains(&response.status) {
      return Err(format!("Discord said {}", response.status));
   }
   Json::parse(&response.body)
      .and_then(|made| made.get("id")?.text())
      .ok_or_else(|| "Discord sent back no id".to_owned())
}

fn copy_fields(from: &Json, into: &Json, keys: &[&str]) {
   for key in keys {
      if let Some(value) = from.get(key) {
         into.set(key, &value.to_text());
      }
   }
}

/// The channel's overwrites with role ids moved over to the restored roles.
fn overwrites(channel: &Json, map: &[(String, String)]) -> String {
   let items: Vec<String> = channel
      .get("permission_overwrites")
      .map(|list| list.items())
      .unwrap_or_default()
      .into_iter()
      .filter_map(|overwrite| {
         let id = overwrite.get("id")?.text()?;
         overwrite.set("id", &logic::quote(logic::mapped(map, &id)));
         Some(overwrite.to_text())
      })
      .collect();
   format!("[{}]", items.join(","))
}

async fn restore(typed: &str, target: u64) -> String {
   let options = Options::load();
   let pause = options.delay.clamp(0.0, 10_000.0) as u32;
   let taken = names();
   let Some(name) = logic::find(&taken, typed).cloned() else {
      return format!("No backup is called {typed}. /backuplist shows them.");
   };
   let Some(backup) = storage::get(&logic::backup_key(&name)).and_then(|text| Json::parse(&text))
   else {
      return format!("The backup {name} could not be read.");
   };
   let old_guild = backup.get("id").and_then(|id| id.text()).unwrap_or_default();
   let mut map = vec![(old_guild.clone(), target.to_string())];

   let roles: Vec<Json> = backup
      .get("roles")
      .map(|list| list.items())
      .unwrap_or_default()
      .into_iter()
      .filter(|role| {
         let id = role.get("id").and_then(|id| id.text()).unwrap_or_default();
         id != old_guild && role.get("managed").and_then(|managed| managed.boolean()) != Some(true)
      })
      .collect();
   let positions: Vec<i64> = roles
      .iter()
      .map(|role| role.get("position").and_then(|at| at.integer()).unwrap_or(0))
      .collect();
   let mut made_roles = 0;
   for at in logic::role_order(&positions) {
      let role = &roles[at];
      let body = Json::parse("{}").expect("an empty object parses");
      if let Some(value) = role.get("name") {
         body.set("name", &value.to_text());
      }
      copy_fields(role, &body, &ROLE_FIELDS);
      if let Ok(id) = make(format!("/guilds/{target}/roles"), body.to_text()).await {
         made_roles += 1;
         if let Some(old) = role.get("id").and_then(|id| id.text()) {
            map.push((old, id));
         }
      }
      sleep(pause).await;
   }
   if options.progress {
      toast(&format!("Server Backup: made {made_roles} of {} roles, now channels", roles.len()));
   }

   let channels = backup.get("channels").map(|list| list.items()).unwrap_or_default();
   let shape: Vec<(u64, i64)> = channels
      .iter()
      .map(|channel| {
         let kind = channel.get("type").and_then(|kind| kind.unsigned()).unwrap_or(0);
         (kind, channel.get("position").and_then(|at| at.integer()).unwrap_or(0))
      })
      .collect();
   let mut made_channels = 0;
   for at in logic::channel_order(&shape) {
      let channel = &channels[at];
      let body = Json::parse("{}").expect("an empty object parses");
      if let Some(value) = channel.get("name") {
         body.set("name", &value.to_text());
      }
      copy_fields(channel, &body, &CHANNEL_FIELDS);
      if let Some(parent) = channel.get("parent_id").and_then(|id| id.text()) {
         let parent = logic::mapped(&map, &parent);
         if map.iter().any(|(_, new)| new == parent) {
            body.set("parent_id", &logic::quote(parent));
         }
      }
      if options.overwrites {
         body.set("permission_overwrites", &overwrites(channel, &map));
      }
      if let Ok(id) = make(format!("/guilds/{target}/channels"), body.to_text()).await {
         made_channels += 1;
         if let Some(old) = channel.get("id").and_then(|id| id.text()) {
            map.push((old, id));
         }
      }
      sleep(pause).await;
   }
   format!(
      "Restored {name}: made {made_roles} of {} roles and {made_channels} of {} channels. \
       Nothing already in the server was changed. Anything not made needs Manage Roles or \
       Manage Channels there.",
      roles.len(),
      channels.len(),
   )
}

struct ServerBackup;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [discord_read, discord_write],
   description: "Saves a server's roles and channels on this device and rebuilds them elsewhere",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for ServerBackup {
   async fn init() -> Result<(), String> {
      let server = || parameter("server", "Id of another server", ParameterKind::Text, false);
      let name =
         || parameter("name", "The backup's name, from /backuplist", ParameterKind::Text, true);
      let made = [
         declare(SAVE, "backupsave", "Back up this server's roles and channels", None, &[server()]),
         declare(LIST, "backuplist", "List your server backups", None, &[]),
         declare(DELETE, "backupdelete", "Delete a server backup", None, &[name()]),
         declare(RESTORE, "backuprestore", "Add a backup's roles and channels to a server", None, &[
            name(),
            parameter("confirm", "True makes the roles and channels", ParameterKind::Boolean, true),
            server(),
         ]),
      ];
      let mut commands = Vec::new();
      for command in made {
         commands.push(command.map_err(|err| format!("{err:?}"))?);
      }
      COMMANDS.set(commands);
      Ok(())
   }

   async fn command_with(tag: u32, arguments: Vec<Argument>, place: Place) -> Outcome {
      let (mut name, mut server, mut confirm) = (String::new(), None, false);
      for argument in arguments {
         match (argument.name.as_str(), argument.value) {
            ("name", Value::Text(text)) => name = text,
            ("server", Value::Text(text)) if !text.trim().is_empty() => server = Some(text),
            ("confirm", Value::Boolean(yes)) => confirm = yes,
            _ => {},
         }
      }
      let guild = match server {
         Some(text) => match logic::server_id(&text) {
            Some(id) => Some(id),
            None => return Outcome::Reply("The server must be its number id.".to_owned()),
         },
         None => place.guild,
      };
      let reply = match tag {
         LIST => list(),
         DELETE => delete(&name),
         SAVE | RESTORE if guild.is_none() => "Use it in a server, or give a server id.".to_owned(),
         SAVE => save(guild.unwrap_or_default()).await,
         RESTORE if !confirm => "Nothing done. Set confirm to True to make them.".to_owned(),
         RESTORE => restore(&name, guild.unwrap_or_default()).await,
         _ => return Outcome::Reply(String::new()),
      };
      Outcome::Reply(reply)
   }
}
