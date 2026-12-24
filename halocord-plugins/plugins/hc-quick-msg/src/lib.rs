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
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   host::{
      now,
      sleep,
   },
   json::Value,
   log::{
      Level,
      write,
   },
   types::Place,
   ui::toast,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "deleteDelay",
      title = "Delete after (ms)",
      description = "How long the message stays up before it is deleted. 0 deletes it at once; \
                     at most 600000 (ten minutes)",
      default = 0.0
   )]
   delete_delay:           f64,
   #[setting(
      key = "suppressNotifications",
      title = "Send silently",
      description = "Send it as a silent message, so it pings nobody",
      default = true
   )]
   suppress_notifications: bool,
   #[setting(
      key = "showToast",
      title = "Say when it's gone",
      description = "Show a short note once the message is deleted",
      default = false
   )]
   show_toast:             bool,
}

thread_local! {
   static COMMAND: RefCell<Option<Command>> = const { RefCell::new(None) };
}

async fn quick(content: &str, channel: u64) -> Result<(), String> {
   if let Some(problem) = logic::problem(content) {
      return Err(problem.to_owned());
   }
   let options = Options::load();
   let post = Write {
      method: WriteMethod::Post,
      path:   format!("/channels/{channel}/messages"),
      body:   Some(logic::message_body(content, options.suppress_notifications, now())),
   };
   let response = send(post).await.map_err(|err| format!("couldn't send: {}", err.name()))?;
   if !(200..300).contains(&response.status) {
      return Err(format!("Discord refused it ({})", response.status));
   }
   let id = Value::parse(&response.body)
      .and_then(|body| body.get("id"))
      .and_then(|id| id.text().and_then(|text| text.parse().ok()).or_else(|| id.unsigned()))
      .ok_or("sent, but Discord gave no id to delete")?;
   let wait = logic::whole(options.delete_delay, 0, logic::MAX_DELAY_MS);
   if wait > 0 {
      sleep(wait).await;
   }
   let delete = Write {
      method: WriteMethod::Delete,
      path:   format!("/channels/{channel}/messages/{id}"),
      body:   None,
   };
   match send(delete).await {
      Ok(response) if (200..300).contains(&response.status) || response.status == 404 => Ok(()),
      Ok(response) => Err(format!("sent, but deleting it failed ({})", response.status)),
      Err(err) => Err(format!("sent, but deleting it failed: {}", err.name())),
   }
}

struct QuickMsg;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [discord_write],
   enabled: false,
   warning: "Sends and deletes messages as you when you use /quickmsg",
   description: "Adds /quickmsg, which sends a silent message and deletes it after a wait you set, so it shows for a moment only",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for QuickMsg {
   async fn init() -> Result<(), String> {
      let command = declare(
         0,
         "quickmsg",
         "Sends a message and deletes it straight away",
         None,
         &[Parameter {
            name:        "text".to_owned(),
            description: "What to send".to_owned(),
            kind:        ParameterKind::Text,
            required:    true,
         }],
      )
      .map_err(|err| format!("/quickmsg: {err:?}"))?;
      COMMAND.set(Some(command));
      Ok(())
   }

   async fn command_with(_tag: u32, arguments: Vec<Argument>, place: Place) -> Outcome {
      let text = arguments.into_iter().find_map(|argument| match argument.value {
         CommandValue::Text(text) => Some(text),
         _ => None,
      });
      let Some(channel) = place.channel else {
         return Outcome::Reply("Open a channel first".to_owned());
      };
      match quick(text.as_deref().unwrap_or_default(), channel).await {
         Ok(()) => {
            if Options::load().show_toast {
               toast("Quick message sent and deleted");
            }
            Outcome::None
         },
         Err(reason) => {
            write(Level::Warn, &format!("quick-msg: {reason}"));
            Outcome::Reply(reason)
         },
      }
   }
}
