mod logic;

use std::cell::RefCell;

use sunbird::plugin::{
   commands::{
      Argument,
      Command,
      Outcome,
      Parameter,
      ParameterKind,
      Value as CommandValue,
      declare,
   },
   discord::get,
   host::current_user,
   json::Value,
   types::Place,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "size",
      title = "Picture size",
      description = "Pixels across, snapped to 16, 32 and so on up to 4096",
      default = 1024.0
   )]
   size:     f64,
   #[setting(
      key = "animated",
      title = "Keep moving avatars moving",
      description = "Give the moving version of an animated avatar",
      default = true
   )]
   animated: bool,
   #[setting(
      key = "send",
      title = "Send the link",
      description = "On sends the link to the chat. Off shows it only to you",
      default = false
   )]
   send:     bool,
}

thread_local! {
   static COMMAND: RefCell<Option<Command>> = const { RefCell::new(None) };
}

async fn avatar_hash(user: u64) -> Result<Option<String>, String> {
   let reply = get(format!("/users/{user}")).await.map_err(|err| err.name().to_string())?;
   if reply.status != 200 {
      return Err(format!("status {}", reply.status));
   }
   let json = Value::parse(&reply.body).ok_or("bad reply")?;
   Ok(json.get("avatar").and_then(|hash| hash.text()))
}

struct AvatarGrabber;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [discord_read],
   description: "Adds /avatar, which gives the full-size picture link of anyone's avatar",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for AvatarGrabber {
   async fn init() -> Result<(), String> {
      let user = Parameter {
         name:        "user".to_owned(),
         description: "Whose avatar (you when left empty)".to_owned(),
         kind:        ParameterKind::User,
         required:    false,
      };
      let command = declare(0, "avatar", "Get the full-size link to someone's avatar", None, &[user])
         .map_err(|err| format!("/avatar: {err:?}"))?;
      COMMAND.set(Some(command));
      Ok(())
   }

   async fn command_with(_tag: u32, arguments: Vec<Argument>, _place: Place) -> Outcome {
      let options = Options::load();
      let chosen = arguments.into_iter().find_map(|argument| match argument.value {
         CommandValue::User(user) => Some(user),
         _ => None,
      });
      let Some(user) = chosen.or_else(current_user) else {
         return Outcome::Reply("Pick someone first".to_owned());
      };
      let hash = match avatar_hash(user).await {
         Ok(hash) => hash,
         Err(err) => return Outcome::Reply(format!("Couldn't look them up ({err})")),
      };
      let link =
         logic::avatar(user, hash.as_deref(), options.animated, logic::size(options.size));
      if options.send { Outcome::Send(link) } else { Outcome::Reply(link) }
   }
}
