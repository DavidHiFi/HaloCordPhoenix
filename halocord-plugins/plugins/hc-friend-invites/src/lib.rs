mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::commands_handler::Outcome;
use logic::Invite;
use sunbird::plugin::{
   commands::{
      Command,
      register,
   },
   discord::get,
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   json::{
      Kind,
      Value,
   },
   types::Place,
   ui::toast,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "createCommand",
      title = "Create command",
      description = "Makes a new friend invite link and shows it to you",
      default = "create-friend-invite"
   )]
   create: String,
   #[setting(
      key = "viewCommand",
      title = "View command",
      description = "Lists every friend invite link you have open",
      default = "view-friend-invites"
   )]
   view:   String,
   #[setting(
      key = "revokeCommand",
      title = "Revoke command",
      description = "Turns off every friend invite link you made",
      default = "revoke-friend-invites"
   )]
   revoke: String,
}

const CREATE: u32 = 1;
const VIEW: u32 = 2;
const REVOKE: u32 = 3;

thread_local! {
   static COMMANDS: RefCell<Vec<Command>> = const { RefCell::new(Vec::new()) };
}

fn place_commands(options: &Options) {
   COMMANDS.with_borrow_mut(Vec::clear);
   let mut kept = Vec::new();
   for (tag, typed, fallback, description) in [
      (CREATE, &options.create, "create-friend-invite", "Generates a friend invite link."),
      (VIEW, &options.view, "view-friend-invites", "View a list of all generated friend invites."),
      (REVOKE, &options.revoke, "revoke-friend-invites", "Revokes all generated friend invites."),
   ] {
      let name = logic::command_name(typed, fallback);
      match register(tag, &name, description, None) {
         Ok(command) => kept.push(command),
         Err(err) => toast(&format!("Friend Invites: /{name} is unavailable ({err:?})")),
      }
   }
   COMMANDS.with_borrow_mut(|commands| *commands = kept);
}

fn invite(value: &Value) -> Option<Invite> {
   let number = |key: &str| value.get(key).and_then(|number| number.unsigned()).unwrap_or(0);
   Some(Invite {
      code:     value.get("code")?.text()?,
      expires:  value.get("expires_at").and_then(|when| when.text()).as_deref().and_then(logic::unix),
      uses:     number("uses"),
      max_uses: number("max_uses"),
   })
}

async fn create() -> Result<String, String> {
   let response = send(Write { method: WriteMethod::Post, path: logic::ROUTE.to_owned(), body: Some("{}".to_owned()) })
      .await
      .map_err(|err| err.name().to_owned())?;
   if response.status >= 300 {
      return Err(logic::refusal(response.status));
   }
   let made = Value::parse(&response.body).as_ref().and_then(invite).ok_or("Discord sent no invite back")?;
   Ok(logic::created(&made))
}

async fn view() -> Result<String, String> {
   let response = get(logic::ROUTE.to_owned()).await.map_err(|err| err.name().to_owned())?;
   if response.status != 200 {
      return Err(logic::refusal(response.status));
   }
   let list = Value::parse(&response.body).filter(|list| list.kind() == Kind::Array).ok_or("Discord sent no list back")?;
   let invites: Vec<Invite> = list.items().iter().filter_map(invite).collect();
   Ok(logic::listed(&invites))
}

async fn revoke() -> Result<String, String> {
   let response = send(Write { method: WriteMethod::Delete, path: logic::ROUTE.to_owned(), body: None })
      .await
      .map_err(|err| err.name().to_owned())?;
   if response.status >= 300 {
      return Err(logic::refusal(response.status));
   }
   Ok("All friend invites have been revoked.".to_owned())
}

struct FriendInvites;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [discord_read, discord_write],
   description: "Create, list and revoke friend invite links with slash commands",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
   warning: "The create and revoke commands make or remove invite links on your account",
)]
impl Plugin for FriendInvites {
   async fn init() -> Result<(), String> {
      place_commands(&Options::load());
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, settings: Options) {
      place_commands(&settings);
   }

   async fn command(tag: u32, _args: String, _place: Place) -> Outcome {
      let done = match tag {
         CREATE => create().await,
         VIEW => view().await,
         REVOKE => revoke().await,
         _ => return Outcome::None,
      };
      Outcome::Reply(done.unwrap_or_else(|why| format!("Friend Invites: {why}")))
   }
}
