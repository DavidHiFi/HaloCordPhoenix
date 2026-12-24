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
      key = "suffix",
      title = "Name ending",
      description = "Added to the copy's name when you do not give one",
      default = " (copy)"
   )]
   suffix: String,
   #[setting(
      key = "copyIcon",
      title = "Copy the icon",
      description = "Copy the role's icon too, where the server can have role icons",
      default = true
   )]
   icon:   bool,
}

thread_local! {
   static COMMAND: RefCell<Option<Command>> = const { RefCell::new(None) };
}

fn parameter(name: &str, description: &str, kind: ParameterKind, required: bool) -> Parameter {
   Parameter { name: name.to_owned(), description: description.to_owned(), kind, required }
}

/// The role `role` in server `guild`, as Discord sends it.
async fn find_role(guild: u64, role: u64) -> Result<Json, String> {
   let path = format!("/guilds/{guild}/roles");
   let response = get(path).await.map_err(|err| format!("{err:?}"))?;
   if !(200..300).contains(&response.status) {
      return Err(format!("Discord said {} when listing roles", response.status));
   }
   let roles = Json::parse(&response.body).ok_or("Discord sent no role list")?;
   roles
      .items()
      .into_iter()
      .find(|item| item.get("id").and_then(|id| id.text()) == Some(role.to_string()))
      .ok_or_else(|| "That role is not in this server".to_owned())
}

/// The icon as a data address Discord takes, or `None` when it cannot be loaded.
async fn icon_data(role: u64, icon: &str) -> Option<String> {
   let request = Request {
      method:  Method::Get,
      url:     logic::icon_url(role, icon),
      headers: Vec::new(),
      body:    None,
   };
   let response = fetch(request).await.ok()?;
   ((200..300).contains(&response.status) && !response.body.is_empty())
      .then(|| format!("data:image/png;base64,{}", logic::base64(&response.body)))
}

/// The new role's JSON body, copying what a role is made of.
fn body(original: &Json, name: &str, icon: Option<&str>) -> String {
   let out = Json::parse("{}").expect("an empty object parses");
   out.set("name", &logic::quote(name));
   for key in ["color", "permissions", "hoist", "mentionable", "unicode_emoji"] {
      if let Some(value) = original.get(key) {
         out.set(key, &value.to_text());
      }
   }
   if let Some(icon) = icon {
      out.set("icon", &logic::quote(icon));
   }
   out.to_text()
}

async fn create(target: u64, body: String) -> Result<(), String> {
   let write = Write {
      method: WriteMethod::Post,
      path:   format!("/guilds/{target}/roles"),
      body:   Some(body),
   };
   let response = send(write).await.map_err(|err| format!("{err:?}"))?;
   if (200..300).contains(&response.status) {
      Ok(())
   } else {
      Err(format!("Discord said {}", response.status))
   }
}

async fn duplicate(guild: u64, role: u64, name: Option<String>, target: u64) -> String {
   let options = Options::load();
   let original = match find_role(guild, role).await {
      Ok(original) => original,
      Err(err) => return format!("Could not read that role: {err}"),
   };
   let old_name = original.get("name").and_then(|name| name.text()).unwrap_or_default();
   let new_name = logic::copy_name(&old_name, name.as_deref(), &options.suffix);
   let icon = match original.get("icon").and_then(|icon| icon.text()) {
      Some(icon) if options.icon => icon_data(role, &icon).await,
      _ => None,
   };
   let mut result = create(target, body(&original, &new_name, icon.as_deref())).await;
   if result.is_err() && icon.is_some() {
      result = create(target, body(&original, &new_name, None)).await;
   }
   match result {
      Ok(()) => format!("Made the role {new_name}."),
      Err(err) => format!("Could not make the role: {err}. You need Manage Roles there."),
   }
}

struct RoleDuplication;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [discord_read, discord_write, http],
   description: "Adds /duplicaterole, which copies a role in this server or into another",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for RoleDuplication {
   async fn init() -> Result<(), String> {
      let command = declare(0, "duplicaterole", "Copy a role", None, &[
         parameter("role", "The role to copy", ParameterKind::Role, true),
         parameter("name", "The copy's name", ParameterKind::Text, false),
         parameter("server", "Id of the server to copy it into", ParameterKind::Text, false),
      ])
      .map_err(|err| format!("{err:?}"))?;
      COMMAND.set(Some(command));
      Ok(())
   }

   async fn command_with(_tag: u32, arguments: Vec<Argument>, place: Place) -> Outcome {
      let Some(guild) = place.guild else {
         return Outcome::Reply("Use it in a server.".to_owned());
      };
      let (mut role, mut name, mut server) = (None, None, None);
      for argument in arguments {
         match (argument.name.as_str(), argument.value) {
            ("role", Value::Role(id)) => role = Some(id),
            ("name", Value::Text(text)) => name = Some(text),
            ("server", Value::Text(text)) => server = Some(text),
            _ => {},
         }
      }
      let Some(role) = role else {
         return Outcome::Reply("Pick a role to copy.".to_owned());
      };
      let target = match server.as_deref().map(str::trim).filter(|text| !text.is_empty()) {
         None => guild,
         Some(text) => {
            match logic::server_id(text) {
               Some(id) => id,
               None => return Outcome::Reply("The server must be its number id.".to_owned()),
            }
         },
      };
      Outcome::Reply(duplicate(guild, role, name, target).await)
   }
}
