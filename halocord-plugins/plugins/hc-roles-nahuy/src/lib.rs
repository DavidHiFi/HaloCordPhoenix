mod logic;

use std::cell::RefCell;

use logic::Place as Spot;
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
   json::Value as Json,
   types::Place,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "showFollowing",
      title = "List channels that follow their category",
      description = "Name each channel whose rules for the role come from its category",
      default = true
   )]
   following: bool,
}

thread_local! {
   static COMMAND: RefCell<Option<Command>> = const { RefCell::new(None) };
}

/// The longest reply Discord shows in one message.
const LIMIT: usize = 1990;

fn id_of(value: &Json, key: &str) -> Option<u64> {
   value.get(key)?.text()?.parse().ok()
}

fn spot(channel: &Json, role: u64) -> Option<Spot> {
   let rule = channel.get("permission_overwrites")?.items().into_iter().find_map(|rule| {
      if id_of(&rule, "id")? != role {
         return None;
      }
      Some((id_of(&rule, "allow").unwrap_or(0), id_of(&rule, "deny").unwrap_or(0)))
   });
   Some(Spot {
      id: id_of(channel, "id")?,
      name: channel.get("name").and_then(|name| name.text()).unwrap_or_default(),
      category: channel.get("type").and_then(|kind| kind.integer()) == Some(4),
      parent: id_of(channel, "parent_id"),
      position: channel.get("position").and_then(|at| at.integer()).unwrap_or(0),
      rule,
   })
}

fn write_report(role: u64, report: &logic::Report, following: bool) -> String {
   let mut out = format!("**<@&{role}>** in this server\n");
   if report.categories.is_empty() && report.own.is_empty() && report.follows.is_empty() {
      out.push_str("It has no rules of its own on any channel or category.");
      return out;
   }
   if !report.categories.is_empty() {
      out.push_str("\n**Categories with their own rules**\n");
      for place in &report.categories {
         let rule = place.rule.map(logic::rule_text).unwrap_or_default();
         out.push_str(&format!("- {}: {rule}\n", place.name));
      }
   }
   if !report.own.is_empty() {
      out.push_str("\n**Channels with their own rules**\n");
      for place in &report.own {
         let rule = place.rule.map(logic::rule_text).unwrap_or_default();
         out.push_str(&format!("- <#{}>: {rule}\n", place.id));
      }
   }
   if !report.follows.is_empty() {
      let count = report.follows.len();
      out.push_str(&format!("\n**{count} channels follow their category**\n"));
      if following {
         let names: Vec<String> = report.follows.iter().map(|p| format!("<#{}>", p.id)).collect();
         out.push_str(&names.join(" "));
      }
   }
   logic::fit(out.trim_end(), LIMIT)
}

async fn overwrites(guild: u64, role: u64) -> String {
   let response = match get(format!("/guilds/{guild}/channels")).await {
      Ok(response) if response.status == 200 => response,
      Ok(response) => return format!("Discord said {} when listing channels.", response.status),
      Err(err) => return format!("Could not list channels: {}", err.name()),
   };
   let Some(channels) = Json::parse(&response.body) else {
      return "Discord sent a channel list that is not JSON.".to_owned();
   };
   let places: Vec<Spot> = channels.items().iter().filter_map(|c| spot(c, role)).collect();
   write_report(role, &logic::sort(&places), Options::load().following)
}

struct RolesNahuy;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [discord_read],
   description: "Adds /roleoverwrites: each channel and category with its own rules for a role",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for RolesNahuy {
   async fn init() -> Result<(), String> {
      let role = Parameter {
         name:        "role".to_owned(),
         description: "The role to look at".to_owned(),
         kind:        ParameterKind::Role,
         required:    true,
      };
      let command = declare(0, "roleoverwrites", "Where a role has its own channel rules", None, &[
         role,
      ])
      .map_err(|err| format!("{err:?}"))?;
      COMMAND.set(Some(command));
      Ok(())
   }

   async fn command_with(_tag: u32, arguments: Vec<Argument>, place: Place) -> Outcome {
      let Some(guild) = place.guild else {
         return Outcome::Reply("Use it in a server.".to_owned());
      };
      let role = arguments.into_iter().find_map(|argument| match argument.value {
         Value::Role(id) => Some(id),
         _ => None,
      });
      match role {
         Some(role) => Outcome::Reply(overwrites(guild, role).await),
         None => Outcome::Reply("Pick a role.".to_owned()),
      }
   }
}
