//! AntiGroup: leaves group chats as soon as someone else adds you to them.
//!
//! A new group chat (channel type 3) whose owner is not you is left after the
//! wait in the settings, unless the owner or anyone already in it is on your
//! whitelist. Your leaving message, when on, goes out first.

mod logic;

use std::cell::RefCell;

use sunbird::plugin::{
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::{
      current_user,
      sleep,
   },
   json::Value,
   log::{
      Level,
      write,
   },
   ui::notify,
};
use sunbird_sdk::Event;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "isEnabled",
      title = "Enabled inside the plugin",
      description = "Leave new group chats while this is on. The plugin's own switch above it turns the whole plugin on and off",
      default = true
   )]
   enabled:    bool,
   #[setting(
      key = "showNotifications",
      title = "Show notices",
      description = "A notice when a group is spotted, left, or could not be left",
      default = true
   )]
   notices:    bool,
   #[setting(
      key = "verboseLogs",
      title = "Detailed logs",
      description = "Write each step to HaloCord's console",
      default = true
   )]
   verbose:    bool,
   #[setting(
      key = "delay",
      title = "Wait before leaving (seconds)",
      description = "How long to wait after being added before the leaving message and exit",
      default = 1.0
   )]
   delay:      f64,
   #[setting(
      key = "whitelist",
      title = "People whose groups stay",
      description = "User ids, one per line or split with commas. A group stays when its owner or anyone in it is listed here",
      default = "",
      multiline
   )]
   whitelist:  String,
   #[setting(
      key = "autoReply",
      title = "Send a leaving message",
      description = "Post the message below in the group before leaving it",
      default = true
   )]
   auto_reply: bool,
   #[setting(
      key = "replyMessage",
      title = "Leaving message",
      description = "Sent in the group just before you leave",
      default = "I don't want to be added to groups. Please contact me privately."
   )]
   reply:      String,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   ChannelCreate,
}

thread_local! {
   static HOOKS: RefCell<Vec<Subscription>> = const { RefCell::new(Vec::new()) };
}

fn id(json: &Value, key: &str) -> Option<u64> {
   let value = json.get(key)?;
   value.text().and_then(|text| text.parse().ok()).or_else(|| value.unsigned())
}

fn say(options: &Options, text: &str) {
   if options.verbose {
      write(Level::Info, &format!("AntiGroup: {text}"));
   }
}

fn notice(options: &Options, title: &str, body: &str) {
   if options.notices {
      notify(title, Some(body), false);
   }
}

/// Sends the leaving message, waits half a second like the original, then leaves.
async fn leave(options: &Options, channel: u64, name: &str) {
   if options.auto_reply && !options.reply.trim().is_empty() {
      let sent = send(Write {
         method: WriteMethod::Post,
         path:   format!("/channels/{channel}/messages"),
         body:   Some(format!("{{\"content\":{}}}", logic::json_string(&options.reply))),
      })
      .await;
      match sent {
         Ok(response) if (200..300).contains(&response.status) => {
            say(options, "leaving message sent");
         },
         Ok(response) => {
            write(Level::Warn, &format!("AntiGroup: leaving message was refused ({})", response.status));
         },
         Err(err) => {
            write(Level::Warn, &format!("AntiGroup: leaving message failed ({err:?})"));
         },
      }
      sleep(500).await;
   }
   let left = send(Write {
      method: WriteMethod::Delete,
      path:   format!("/channels/{channel}"),
      body:   None,
   })
   .await;
   match left {
      Ok(response) if (200..300).contains(&response.status) => {
         say(options, &format!("left group {channel}"));
         notice(options, "AntiGroup: group left", &format!("You automatically left the group \"{name}\""));
      },
      // Already gone, for example you left it yourself during the wait.
      Ok(response) if response.status == 404 => {
         say(options, &format!("group {channel} was already gone"));
      },
      Ok(response) => {
         write(Level::Warn, &format!("AntiGroup: leaving was refused ({})", response.status));
         notice(options, "AntiGroup: could not leave", &format!("Unable to automatically leave the group \"{name}\""));
      },
      Err(err) => {
         write(Level::Warn, &format!("AntiGroup: leaving failed ({err:?})"));
         notice(options, "AntiGroup: could not leave", &format!("Unable to automatically leave the group \"{name}\""));
      },
   }
}

struct AntiGroup;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [gateway, discord_write],
   tags: Hook,
   description: "Leaves group chats as soon as someone else adds you to them",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
   warning: "Leaves the group and sends your leaving message on your account, without asking",
)]
impl Plugin for AntiGroup {
   async fn init() -> Result<(), String> {
      let hook = subscribe(
         Hook::ChannelCreate.into(),
         Event::ChannelCreate.name(),
         Filter {
            channel: None,
            guild:   None,
            author:  None,
         },
      )
      .map_err(|err| err.name().to_owned())?;
      HOOKS.set(vec![hook]);
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, _settings: Options) {}

   async fn gateway_event(_tag: Hook, payload: &Payload) {
      let options = Options::load();
      if !options.enabled {
         return;
      }
      let json = payload.json();
      let (Some(channel), Some(kind)) = (id(&json, "id"), json.get("type").and_then(|kind| kind.unsigned())) else {
         return;
      };
      let owner = id(&json, "owner_id");
      let recipients: Vec<u64> = json
         .get("recipients")
         .map(|list| list.items())
         .unwrap_or_default()
         .iter()
         .filter_map(|person| id(person, "id"))
         .collect();
      let whitelist = logic::parse_ids(&options.whitelist);
      if !logic::should_leave(kind, owner, current_user(), &recipients, &whitelist) {
         say(&options, &format!("channel {channel} checked, staying"));
         return;
      }
      let name = json
         .get("name")
         .and_then(|name| name.text())
         .filter(|name| !name.is_empty())
         .unwrap_or_else(|| "Unnamed group".to_owned());
      say(&options, &format!("new group {channel} from someone else, leaving after the wait"));
      notice(
         &options,
         "AntiGroup: group detected",
         &format!("You were added to the group \"{name}\". Leaving it shortly"),
      );
      sleep(logic::delay_ms(options.delay)).await;
      leave(&options, channel, &name).await;
   }
}
