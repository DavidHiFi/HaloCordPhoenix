mod logic;

use std::cell::RefCell;

use logic::Reply;
use sunbird::plugin::{
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   entities::Message,
   log::{
      Level,
      write,
   },
   ui::{
      Action,
      Choice as Row,
      Icon,
      MessageAction,
      add_message_action,
      toast,
   },
};

#[derive(Clone, Copy, sunbird_sdk::Choice)]
enum Press {
   #[choice(value = "repeat", label = "Repeat")]
   Repeat,
   #[choice(value = "reply", label = "Repeat and reply")]
   Reply,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "replyRow",
      title = "Repeat and reply",
      description = "Add a second row that sends the copy as a reply to the original",
      default = true
   )]
   reply_row:   bool,
   #[setting(
      key = "press",
      title = "On phones",
      description = "What pressing Repeat does where menus have no second row",
      default = Press::Repeat
   )]
   press:       Press,
   #[setting(
      key = "pingOnReply",
      title = "Ping on reply",
      description = "Ping the original author when repeating as a reply",
      default = false
   )]
   ping:        bool,
   #[setting(
      key = "attachments",
      title = "List files",
      description = "Add the message's files, and files in forwarded messages, as links",
      default = true
   )]
   attachments: bool,
   #[setting(
      key = "stickers",
      title = "Repeat stickers",
      description = "Send the message's stickers again",
      default = true
   )]
   stickers:    bool,
}

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {
   Repeat,
}

const ICON: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 -960 960 960"><path d="m274-200 34 34q12 12 11.5 28T308-110q-12 12-28.5 12.5T251-109L148-212q-6-6-8.5-13t-2.5-15q0-8 2.5-15t8.5-13l103-103q12-12 28.5-11.5T308-370q11 12 11.5 28T308-314l-34 34h406v-120q0-17 11.5-28.5T720-440q17 0 28.5 11.5T760-400v120q0 33-23.5 56.5T680-200H274Zm412-480H280v120q0 17-11.5 28.5T240-520q-17 0-28.5-11.5T200-560v-120q0-33 23.5-56.5T280-760h406l-34-34q-12-12-11.5-28t11.5-28q12-12 28.5-12.5T709-851l103 103q6 6 8.5 13t2.5 15q0 8-2.5 15t-8.5 13L709-589q-12 12-28.5 11.5T652-590q-11-12-11.5-28t11.5-28l34-34Z"/></svg>"#;

thread_local! {
   static ACTION: RefCell<Option<Action>> = const { RefCell::new(None) };
}

fn row(label: &str) -> Row {
   Row {
      label:  label.to_owned(),
      icon:   Some(Icon::Svg(ICON.to_owned())),
      danger: false,
   }
}

fn offer(options: &Options) -> Result<(), String> {
   ACTION.set(None);
   let children = if options.reply_row {
      vec![row("Repeat"), row("Repeat and Reply")]
   } else {
      Vec::new()
   };
   let action = add_message_action(Hook::Repeat.into(), &MessageAction {
      row: row("Repeat"),
      priority: 0,
      conditional: true,
      children,
   })
   .map_err(|err| err.name().to_owned())?;
   ACTION.set(Some(action));
   Ok(())
}

fn files(message: &Message) -> Vec<(String, String)> {
   let mut all = message.attachments();
   for snapshot in message.snapshots() {
      all.extend(snapshot.attachments());
   }
   all.iter()
      .filter_map(|file| Some((file.filename().unwrap_or_default(), file.url()?)))
      .collect()
}

struct RepeatMessages;

#[sunbird_sdk::plugin(
   settings: Options,
   tags: Hook,
   grants: [discord_write],
   description: "Adds Repeat to the message menu to send a message again, or send it again as a reply",
   version: "0.1.0",
   author: "HaloCord (from Equicord's RepeatMessages by Tolgchu and thororen)",
   enabled: false,
)]
impl Plugin for RepeatMessages {
   async fn init() -> Result<(), String> {
      offer(&Options::load())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      if let OptionsKey::ReplyRow = key
         && let Err(err) = offer(&options)
      {
         write(Level::Warn, &format!("menu row not added: {err}"));
      }
   }

   fn action_visible(_tag: Hook, message: &Message) -> bool {
      message.content().is_some_and(|text| !text.is_empty())
         || !message.attachments().is_empty()
         || !message.sticker_items().is_empty()
         || !message.snapshots().is_empty()
   }

   async fn message_action(_tag: Hook, child: Option<u32>, message: &Message) {
      let options = Options::load();
      let (Some(id), Some(channel)) = (message.id(), message.channel()) else {
         return;
      };
      let as_reply = match child {
         Some(index) => index == 1,
         None => matches!(options.press, Press::Reply),
      };
      let mut text = message.content().unwrap_or_default();
      if text.is_empty()
         && let Some(snapshot) = message.snapshots().first()
      {
         text = snapshot.content().unwrap_or_default();
      }
      let listed = if options.attachments { files(message) } else { Vec::new() };
      let content = logic::content(&text, &listed);
      if logic::length(&content) > logic::LIMIT {
         toast("Too long to repeat");
         return;
      }
      let stickers: Vec<u64> = if options.stickers {
         message.sticker_items().iter().map(|item| item.id).collect()
      } else {
         Vec::new()
      };
      if content.is_empty() && stickers.is_empty() {
         toast("Nothing to repeat");
         return;
      }
      let reply = as_reply.then_some(Reply {
         channel,
         message: id,
         ping: options.ping,
      });
      let request = Write {
         method: WriteMethod::Post,
         path:   format!("/channels/{channel}/messages"),
         body:   Some(logic::body(&content, &stickers, reply.as_ref())),
      };
      match send(request).await {
         Ok(response) if (200..300).contains(&response.status) => {},
         Ok(response) => toast(&format!("Discord refused the repeat ({})", response.status)),
         Err(err) => toast(&format!("Could not repeat: {}", err.name())),
      }
   }
}
