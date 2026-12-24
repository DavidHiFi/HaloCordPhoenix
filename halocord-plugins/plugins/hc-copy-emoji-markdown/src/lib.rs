//! Copy Emoji Markdown (Vencord's CopyEmojiMarkdown): copies emojis as the text Discord sends for
//! them, like `<:blobcatcozy:1026533070955872337>`.
//!
//! The original adds its row to the menu on an emoji in the emoji picker. Phoenix gives plugins no
//! row on that menu, so the row sits on the menu of a message holding custom emojis instead.

mod logic;

use std::cell::RefCell;

use sunbird::plugin::{
   entities::Message,
   ui::{
      Action,
      Choice,
      MessageAction,
      add_message_action,
      copy,
      toast,
   },
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "copyUnicode",
      title = "Copy unicode",
      description = "Copy the raw unicode character instead of :name: for default emojis (👽)",
      default = true
   )]
   copy_unicode: bool,
}

thread_local! {
   static ROW: RefCell<Option<Action>> = const { RefCell::new(None) };
}

struct CopyEmojiMarkdown;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [],
   enabled: false,
   description: "Allows you to copy emojis as formatted string (<:blobcatcozy:1026533070955872337>)",
   version: "0.1.0",
   author: "HaloCord (from Vencord's CopyEmojiMarkdown by HappyEnderman and Vishnya)",
)]
impl Plugin for CopyEmojiMarkdown {
   async fn init() -> Result<(), String> {
      let row = MessageAction {
         row:         Choice {
            label:  "Copy Emoji Markdown".to_owned(),
            icon:   None,
            danger: false,
         },
         priority:    0,
         conditional: true,
         children:    Vec::new(),
      };
      let action = add_message_action(0, &row).map_err(|err| format!("message row: {}", err.name()))?;
      ROW.set(Some(action));
      Ok(())
   }

   fn action_visible(_tag: u32, message: &Message) -> bool {
      let unicode = Options::load().copy_unicode;
      message.content().is_some_and(|text| logic::copy_text(&text, unicode).is_some())
   }

   async fn message_action(_tag: u32, _child: Option<u32>, message: &Message) {
      let unicode = Options::load().copy_unicode;
      match message.content().and_then(|text| logic::copy_text(&text, unicode)) {
         Some(text) => {
            copy(&text);
            toast("Success! Copied emoji markdown.");
         },
         None => toast("This message has no emojis"),
      }
   }
}
