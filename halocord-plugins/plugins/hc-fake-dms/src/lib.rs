mod logic;

use std::cell::{
   Cell,
   RefCell,
};

use exports::sunbird::plugin::commands_handler::Outcome;
use hcs_logic::local::{
   self,
   Author,
   Local,
};
use sunbird::plugin::{
   commands::{
      Command,
      CommandError,
      register,
   },
   host::{
      current_user,
      now,
   },
   log::{
      Level,
      write,
   },
   rewrite::enqueue,
   types::Place,
};
use sunbird_sdk::Event;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "command",
      title = "The /fakedm command",
      description = "Put a message only you can see in the open chat",
      default = true
   )]
   command:   bool,
   #[setting(
      key = "senderName",
      title = "Sender name",
      description = "The name the message shows. Empty shows \"You\"",
      default = ""
   )]
   sender:    String,
   #[setting(
      key = "senderId",
      title = "Sender id",
      description = "The user id the message shows as. Empty is you",
      default = ""
   )]
   sender_id: String,
   #[setting(
      key = "mark",
      title = "Mark it local",
      description = "Add (local) to the end, so you remember it is not real",
      default = false
   )]
   mark:      bool,
   #[setting(
      key = "silent",
      title = "No sound",
      description = "Show it without a ping sound",
      default = true
   )]
   silent:    bool,
}

thread_local! {
   /// Keeps two messages in one millisecond apart.
   static SEQUENCE: Cell<u64> = const { Cell::new(0) };
   static COMMAND: RefCell<Option<Command>> = const { RefCell::new(None) };
}

fn place(shown: bool) {
   COMMAND.with_borrow_mut(|held| {
      if shown == held.is_some() {
         return;
      }
      let add = |name: &str| register(1, name, "Put a message only you can see in this chat", None);
      *held = shown
         .then(|| match add("fakedm") {
            Err(CommandError::Taken) => add("localdm"),
            result => result,
         })
         .transpose()
         .inspect_err(|err| write(Level::Info, &format!("hc-fake-dms: no /fakedm: {err:?}")))
         .ok()
         .flatten();
   });
}

fn fake(text: &str, place: Place) -> Result<(), String> {
   let channel = place.channel.ok_or("Open a chat first")?;
   let options = Options::load();
   let me = current_user();
   let named: Option<u64> = options.sender_id.trim().parse().ok();
   let id = logic::sender(named, me).ok_or("No sender: you are not signed in")?;
   let at = now();
   let sequence = SEQUENCE.get().wrapping_add(1);
   SEQUENCE.set(sequence);
   let shown = logic::name(&options.sender, "You");
   let content = logic::content(text, options.mark);
   if content.trim().is_empty() {
      return Err("Type the message after the command".to_owned());
   }
   let json = local::message_create(&Local {
      id: local::snowflake(at, sequence),
      channel,
      guild: place.guild,
      author: Author {
         id,
         username: shown,
         global_name: Some(shown),
         avatar: None,
         bot: false,
      },
      content: &content,
      flags: local::EPHEMERAL | if options.silent { local::SILENT } else { 0 },
      now_ms: at,
      reply_to: None,
   });
   enqueue(Event::MessageCreate.name(), &json).map_err(|err| format!("Discord refused it ({})", err.name()))
}

struct FakeDms;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [rewrite],
   description: "Puts a message in any chat that only you can see",
   version: "0.1.1",
   author: "DavidHiFi",
)]
impl Plugin for FakeDms {
   async fn init() -> Result<(), String> {
      place(Options::load().command);
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      if matches!(key, OptionsKey::Command) {
         place(options.command);
      }
   }

   async fn command(_tag: u32, args: String, place: Place) -> Outcome {
      match fake(&args, place) {
         Ok(()) => Outcome::None,
         Err(err) => Outcome::Reply(err),
      }
   }
}
