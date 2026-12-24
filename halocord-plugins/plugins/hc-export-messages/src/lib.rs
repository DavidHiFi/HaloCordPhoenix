mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::commands_handler::Outcome;
use sunbird::plugin::{
   commands::{
      Command,
      register,
   },
   discord::get,
   entities::Message,
   host::local_offset,
   json::Value,
   log::{
      Level,
      write,
   },
   types::Place,
   ui::{
      Action,
      Choice,
      MessageAction,
      add_message_action,
      copy,
      save_file,
      toast,
   },
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "exportContacts",
      title = "Contacts export command",
      description = "Add /exportcontacts, which copies your friends, blocked people and friend requests to the clipboard as JSON. The web original only allowed this after opening the whole friends list; here the list is read when the command runs",
      default = false
   )]
   contacts: bool,
}

thread_local! {
   static ROW: RefCell<Option<Action>> = const { RefCell::new(None) };
   static COMMAND: RefCell<Option<Command>> = const { RefCell::new(None) };
}

fn place_command(shown: bool) {
   COMMAND.with_borrow_mut(|held| {
      *held = shown
         .then(|| register(1, "exportcontacts", "Copy your friends, blocked and request lists to the clipboard", None))
         .transpose()
         .inspect_err(|err| write(Level::Info, &format!("hc-export-messages: no /exportcontacts: {err:?}")))
         .ok()
         .flatten();
   });
}

fn embeds_of(message: &Message) -> Vec<(String, String, String)> {
   message
      .json()
      .get("embeds")
      .map(|list| {
         list.items()
            .into_iter()
            .map(|embed| {
               let text = |key: &str| embed.get(key).and_then(|value| value.text()).unwrap_or_default();
               (text("title"), text("description"), text("url"))
            })
            .collect()
      })
      .unwrap_or_default()
}

struct ExportMessages;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [discord_read],
   description: "Saves one message as a text file from its menu",
   version: "0.1.0",
   author: "DavidHiFi (from Equicord's ExportMessages)",
)]
impl Plugin for ExportMessages {
   async fn init() -> Result<(), String> {
      let row = MessageAction {
         row:         Choice {
            label:  "Export message".to_owned(),
            icon:   None,
            danger: false,
         },
         priority:    0,
         conditional: false,
         children:    Vec::new(),
      };
      let action = add_message_action(0, &row).map_err(|err| format!("message row: {}", err.name()))?;
      ROW.set(Some(action));
      place_command(Options::load().contacts);
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      if key == OptionsKey::Contacts {
         place_command(options.contacts);
      }
   }

   async fn message_action(_tag: u32, _child: Option<u32>, message: &Message) {
      let id = message.id().unwrap_or(0);
      let ms = logic::sent_ms(id);
      let offset = local_offset(ms).unwrap_or(0) / 60;
      let username = message.author().and_then(|user| user.username()).unwrap_or_default();
      let content = message.content().unwrap_or_default();
      let attachments: Vec<(String, String)> = message
         .attachments()
         .iter()
         .map(|file| {
            (
               file.filename().unwrap_or_default(),
               file.url().or_else(|| file.proxy_url()).unwrap_or_default(),
            )
         })
         .collect();
      let name = logic::file_name(id, ms);
      let text = logic::format_message(ms, offset, &username, &content, &attachments, &embeds_of(message));
      match save_file(name.clone(), text.into_bytes()).await {
         Ok(true) => toast(&format!("Message exported as {name}")),
         Ok(false) => toast("Message export cancelled"),
         Err(_) => toast("Failed to export message"),
      }
   }

   async fn command(_tag: u32, _args: String, _place: Place) -> Outcome {
      let reply = match get("/users/@me/relationships".to_owned()).await {
         Ok(reply) if (200..300).contains(&reply.status) => reply,
         _ => return Outcome::Reply("Could not read your contacts list".to_owned()),
      };
      let Some(list) = Value::parse(&reply.body).filter(|list| list.kind() == sunbird::plugin::json::Kind::Array) else {
         return Outcome::Reply("Could not read your contacts list".to_owned());
      };
      let rows: Vec<(u64, String, String)> = list
         .items()
         .into_iter()
         .filter_map(|item| {
            let kind = item.get("type").and_then(|value| value.unsigned())?;
            let user = item.get("user")?;
            let username = user.get("username").and_then(|value| value.text())?;
            let discriminator = user.get("discriminator").and_then(|value| value.text()).unwrap_or_default();
            Some((kind, username, discriminator))
         })
         .collect();
      copy(&logic::contacts_json(&rows));
      toast("Contacts copied to clipboard");
      Outcome::None
   }
}
