use std::cell::{
   Cell,
   RefCell,
};

use sunbird::plugin::{
   entities::Message,
   types::Icon,
   ui::{
      Action,
      Choice,
      MessageAction,
      add_message_action,
      composer,
      current_place,
      insert_composer,
      toast,
   },
};

mod logic;

const DEFAULT_BOTS: bool = true;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "label",
      title = "Menu row label",
      description = "The text of the row on a message's menu",
      default = logic::DEFAULT_LABEL
   )]
   label: String,
   #[setting(
      key = "space",
      title = "Add a space after",
      description = "Leave a space after the mention so you can keep typing",
      default = true
   )]
   space: bool,
   #[setting(
      key = "bots",
      title = "Show on bot messages",
      description = "Offer the row on messages sent by bots too",
      default = DEFAULT_BOTS
   )]
   bots:  bool,
}

thread_local! {
   static ROW: RefCell<Option<Action>> = const { RefCell::new(None) };
   static INCLUDE_BOTS: Cell<bool> = const { Cell::new(DEFAULT_BOTS) };
}

fn add_row(label: String) -> Result<(), String> {
   let row = MessageAction {
      row:         Choice {
         label: logic::menu_label(label),
         icon: Some(Icon::Mana("At".to_owned())),
         danger: false,
      },
      priority:    0,
      conditional: true,
      children:    Vec::new(),
   };
   let action = add_message_action(0, &row).map_err(|err| format!("message row: {}", err.name()))?;
   // Releasing the old handle removes its row, so keep it until registration succeeds.
   ROW.set(Some(action));
   Ok(())
}

fn mention_target(message: &Message, include_bots: bool) -> Option<u64> {
   logic::mention_target(
      message.channel(),
      || current_place().channel,
      || {
         let author = message.author()?;
         logic::mentionable_author(author.id(), include_bots, || author.bot())
      },
      // Reading the composer copies its draft across the host boundary.
      || composer().is_some(),
   )
}

struct QuickMention;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [],
   description: "Adds Quick Mention to messages, typing the author's mention into your message box",
   version: "0.1.2",
   author: "DavidHiFi",
)]
impl Plugin for QuickMention {
   async fn init() -> Result<(), String> {
      let options = Options::load();
      INCLUDE_BOTS.set(options.bots);
      add_row(options.label)
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      INCLUDE_BOTS.set(settings.bots);
      if matches!(key, OptionsKey::Label) {
         let _ = add_row(settings.label);
      }
   }

   fn action_visible(_tag: u32, message: &Message) -> bool {
      mention_target(message, INCLUDE_BOTS.get()).is_some()
   }

   async fn message_action(_tag: u32, _child: Option<u32>, message: &Message) {
      let options = Options::load();
      let Some(id) = mention_target(message, options.bots) else {
         toast("Quick Mention isn't available for this message");
         return;
      };
      let text = hcs_logic::mention_insert(id, options.space);
      if let Err(err) = insert_composer(&text) {
         toast(&format!("Quick Mention: {}", err.name()));
      }
   }
}
