mod logic;

use std::cell::RefCell;

use sunbird::plugin::{
   entities::Message,
   ui::{
      Action,
      Choice,
      MessageAction,
      add_message_action,
      open_url,
      toast,
   },
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "forceGoogleProvider",
      title = "Google viewer for Office files",
      description = "Open Word, Excel and PowerPoint files in Google's viewer instead of Microsoft's",
      default = false
   )]
   force_google: bool,
}

thread_local! {
   static ROW: RefCell<Option<Action>> = const { RefCell::new(None) };
}

/// The first attachment a viewer can take and its size from the raw message,
/// which the typed attachment does not carry.
fn preview(message: &Message, options: &Options) -> Option<(String, bool)> {
   let attachments = message.attachments();
   let raw = message.json();
   for (index, attachment) in attachments.iter().enumerate() {
      let Some(url) = attachment.url().or_else(|| attachment.proxy_url()) else {
         continue;
      };
      let size = raw
         .get("attachments")
         .and_then(|list| list.items().into_iter().nth(index))
         .and_then(|item| item.get("size").and_then(|size| size.unsigned()));
      if let Some(found) = logic::viewer(&url, options.force_google, size) {
         return Some(found);
      }
   }
   None
}

struct FilePreview;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [],
   description: "Opens PDF, Office and 3D files from a message in a viewer page",
   version: "0.1.0",
   author: "DavidHiFi (from TestCord's FilePreview)",
)]
impl Plugin for FilePreview {
   async fn init() -> Result<(), String> {
      let row = MessageAction {
         row:         Choice {
            label:  "Preview File".to_owned(),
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
      preview(message, &Options::load()).is_some()
   }

   async fn message_action(_tag: u32, _child: Option<u32>, message: &Message) {
      let Some((view, too_big)) = preview(message, &Options::load()) else {
         return;
      };
      if too_big {
         toast("Warning: File is over 10MB. The preview may fail to load.");
      }
      if open_url(&view).is_err() {
         toast("Could not open the file preview");
      }
   }
}
