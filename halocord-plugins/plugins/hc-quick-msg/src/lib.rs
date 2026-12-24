mod logic;

use std::cell::{
   Cell,
   RefCell,
};

use exports::sunbird::plugin::ui_handler;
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
   types::{
      Icon,
      Place,
   },
   ui::{
      Button,
      ButtonStyle,
      Component,
      Mounted,
      Node,
      composer,
      current_place,
      insert_composer,
      mount,
      toast,
   },
};
use sunbird_sdk::Slot;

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

const COMMAND_TAG: u32 = 0;
const BUTTON_TAG: u32 = 1;

/// The original's lightning bolt.
const BOLT: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor"><path d="M13 2L3 14h7l-1 8 10-12h-7l1-8z"/></svg>"#;

thread_local! {
   static COMMAND: RefCell<Option<Command>> = const { RefCell::new(None) };
   static BUTTON: RefCell<Option<(Node, Mounted)>> = const { RefCell::new(None) };
   /// The draft being sent, so a second press can't send it twice.
   static SENDING: Cell<bool> = const { Cell::new(false) };
}

/// Puts the button beside the message box, in every kind of chat.
fn place_button() {
   let look = Component::Button(Button {
      label:    "Quick Send & Delete".to_owned(),
      icon:     Some(Icon::Svg(BOLT.to_owned())),
      style:    ButtonStyle::Icon,
      active:   false,
      disabled: false,
   });
   let placed = Node::create(BUTTON_TAG, &look)
      .and_then(|node| mount(Slot::ComposerActions.name(), &node).map(|mounted| (node, mounted)));
   match placed {
      Ok(button) => BUTTON.set(Some(button)),
      Err(err) => write(Level::Warn, &format!("quick-msg: no button: {}", err.name())),
   }
}

/// Empties the message box once `sent` went out of it. Phoenix only lets a plugin replace what is
/// selected, so text that isn't all selected stays. False when it is still there.
fn clear(channel: u64, sent: &str) -> bool {
   if current_place().channel != Some(channel) {
      return true;
   }
   let Some(draft) = composer().filter(|draft| draft.text == sent) else {
      return true;
   };
   logic::all_selected(&draft.text, draft.start, draft.end) && insert_composer("").is_ok()
}

/// Sends what is typed in the open chat and deletes it, as a press on the original's button does.
/// An empty box does nothing.
async fn press(place: Place) {
   let Some(channel) = place.channel.or_else(|| current_place().channel) else {
      return;
   };
   let draft = composer().map(|draft| draft.text).unwrap_or_default();
   if draft.trim().is_empty() {
      return;
   }
   if SENDING.replace(true) {
      return;
   }
   let sent = post(&draft, channel).await;
   let cleared = sent.is_err() || clear(channel, &draft);
   SENDING.set(false);
   let result = match sent {
      Ok(id) => remove(id, channel).await,
      Err(reason) => Err(reason),
   };
   match result {
      Ok(()) if !cleared => toast("Sent and deleted. Your text is still in the message box."),
      Ok(()) if Options::load().show_toast => toast("Quick message sent and deleted"),
      Ok(()) => {},
      Err(reason) => {
         write(Level::Warn, &format!("quick-msg: {reason}"));
         toast(&reason);
      },
   }
}

/// Sends `content` to `channel`; the new message's id.
async fn post(content: &str, channel: u64) -> Result<u64, String> {
   if let Some(problem) = logic::problem(content) {
      return Err(problem.to_owned());
   }
   let options = Options::load();
   let request = Write {
      method: WriteMethod::Post,
      path:   format!("/channels/{channel}/messages"),
      body:   Some(logic::message_body(content, options.suppress_notifications, now())),
   };
   let response = send(request).await.map_err(|err| format!("couldn't send: {}", err.name()))?;
   if !(200..300).contains(&response.status) {
      return Err(format!("Discord refused it ({})", response.status));
   }
   Value::parse(&response.body)
      .and_then(|body| body.get("id"))
      .and_then(|id| id.text().and_then(|text| text.parse().ok()).or_else(|| id.unsigned()))
      .ok_or_else(|| "sent, but Discord gave no id to delete".to_owned())
}

/// Deletes message `id` once the wait in the settings is over.
async fn remove(id: u64, channel: u64) -> Result<(), String> {
   let wait = logic::whole(Options::load().delete_delay, 0, logic::MAX_DELAY_MS);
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
   warning: "Sends and deletes messages as you when you press its button or use /quickmsg",
   description: "Adds a button by the message box that sends what you typed and instantly deletes it. /quickmsg does the same",
   version: "0.2.0",
   author: "DavidHiFi",
)]
impl Plugin for QuickMsg {
   async fn init() -> Result<(), String> {
      let command = declare(
         COMMAND_TAG,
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
      place_button();
      Ok(())
   }

   async fn ui_event(tag: u32, event: ui_handler::Event, place: Place) {
      if tag == BUTTON_TAG && matches!(event, ui_handler::Event::Press) {
         press(place).await;
      }
   }

   async fn command_with(_tag: u32, arguments: Vec<Argument>, place: Place) -> Outcome {
      let text = arguments.into_iter().find_map(|argument| match argument.value {
         CommandValue::Text(text) => Some(text),
         _ => None,
      });
      let Some(channel) = place.channel else {
         return Outcome::Reply("Open a channel first".to_owned());
      };
      let result = match post(text.as_deref().unwrap_or_default(), channel).await {
         Ok(id) => remove(id, channel).await,
         Err(reason) => Err(reason),
      };
      match result {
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
