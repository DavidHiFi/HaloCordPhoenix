//! Hide Messages (Equicord's hideMessages by yash): a Hide row on a message's
//! menu that removes it from your screen until Discord restarts.
//!
//! Nothing is sent to Discord. The original also had a Hide button on the
//! hover bar (with a switch to remove it) and a Hide DM row; Phoenix gives
//! plugins no hover bar slot and no way to filter the DM list, so only the
//! menu row is ported.

use std::cell::RefCell;

use sunbird::plugin::{
   entities::Message,
   log::{
      Level,
      write,
   },
   rewrite::{
      LocalOverride,
      hide_message,
   },
   types::Icon,
   ui::{
      Action,
      Choice,
      MessageAction,
      add_message_action,
      toast,
   },
};

const ROW_HIDE: u32 = 1;
const ICON: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="#a6adc8" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M10.7 5.1A10.7 10.7 0 0 1 21.9 11.7a1 1 0 0 1 0 .6 10.7 10.7 0 0 1-1.4 2.5M14.1 14.2a3 3 0 0 1-4.2-4.2M17.5 17.5A10.7 10.7 0 0 1 2.1 12.3a1 1 0 0 1 0-.6A10.7 10.7 0 0 1 6.5 6.5M2 2l20 20"/></svg>"##;

thread_local! {
   static ROW: RefCell<Option<Action>> = const { RefCell::new(None) };
   /// Each hidden message stays hidden while its handle is kept.
   static HIDDEN: RefCell<Vec<LocalOverride>> = const { RefCell::new(Vec::new()) };
}

struct HideMessages;

#[sunbird_sdk::plugin(
   platform: "desktop",
   grants: [rewrite],
   enabled: false,
   description: "Temporarily hide messages until you restart",
   version: "0.1.1",
   author: "HaloCord (from Equicord's HideMessages by yash)",
)]
impl Plugin for HideMessages {
   async fn init() -> Result<(), String> {
      let row = MessageAction {
         row:         Choice { label: "Hide".to_owned(), icon: Some(Icon::Svg(ICON.to_owned())), danger: false },
         priority:    0,
         conditional: false,
         children:    Vec::new(),
      };
      let placed = add_message_action(ROW_HIDE, &row).map_err(|err| format!("message row: {}", err.name()))?;
      ROW.set(Some(placed));
      Ok(())
   }

   async fn message_action(tag: u32, _child: Option<u32>, message: &Message) {
      if tag != ROW_HIDE {
         return;
      }
      let (Some(channel), Some(id)) = (message.channel(), message.id()) else {
         toast("This message has no id to hide");
         return;
      };
      match hide_message(channel, id).await {
         Ok(kept) => HIDDEN.with_borrow_mut(|hidden| hidden.push(kept)),
         Err(err) => {
            write(Level::Info, &format!("hide-messages: {err}"));
            toast("Could not hide this message");
         },
      }
   }
}
