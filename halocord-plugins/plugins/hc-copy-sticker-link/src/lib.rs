mod logic;

use logic::{picture_size, sticker_link};
use std::{cell::RefCell, collections::HashSet};

use hcs_logic::StickerFormat;
use sunbird::plugin::{
   entities::{Message, StickerFormat as Format, StickerItem},
   types::Icon,
   ui::{Action, Choice, MessageAction, add_message_action, choose, copy, open_url, toast},
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "label",
      title = "Menu row label",
      description = "The text of the row on a message's menu",
      default = "Copy Sticker Link"
   )]
   label: String,
   #[setting(
      key = "size",
      title = "Picture size",
      description = "Round picture width up to a supported size from 16 to 4096 pixels. Use 0 for a plain link",
      default = 512.0
   )]
   size: f64,
   #[setting(
      key = "toast",
      title = "Say when copied",
      description = "Show a short note after the link is copied",
      default = true
   )]
   toast: bool,
   #[setting(
      key = "open",
      title = "Open Sticker Link",
      description = "Show a menu row to open a sticker link in your browser",
      default = true
   )]
   open: bool,
}

const COPY: u32 = 0;
const OPEN: u32 = 1;

thread_local! {
   static COPY_ROW: RefCell<Option<Action>> = const { RefCell::new(None) };
   static OPEN_ROW: RefCell<Option<Action>> = const { RefCell::new(None) };
}

fn add_row(tag: u32, label: String) -> Result<Action, String> {
   let row = MessageAction {
      row: Choice {
         label,
         icon: Some(Icon::Mana("link".to_owned())),
         danger: false,
      },
      priority: 0,
      conditional: true,
      children: Vec::new(),
   };
   add_message_action(tag, &row).map_err(|err| format!("message row: {}", err.name()))
}

const fn format(format: Format) -> StickerFormat {
   match format {
      Format::Png => StickerFormat::Png,
      Format::Apng => StickerFormat::Apng,
      Format::Lottie => StickerFormat::Lottie,
      Format::Gif => StickerFormat::Gif,
   }
}

fn message_stickers(message: &Message) -> Vec<StickerItem> {
   let mut stickers = message.sticker_items();
   for snapshot in message.snapshots() {
      stickers.extend(snapshot.sticker_items());
   }
   let mut seen = HashSet::new();
   stickers.retain(|sticker| seen.insert(sticker.id));
   stickers
}

async fn pick_sticker(stickers: &[StickerItem]) -> Option<&StickerItem> {
   if stickers.len() < 2 {
      return stickers.first();
   }
   let rows = stickers
      .iter()
      .map(|sticker| Choice {
         label: sticker.name.clone(),
         icon: None,
         danger: false,
      })
      .collect();
   let selected = choose(Some("Which sticker?".to_owned()), None, rows).await?;
   stickers.get(selected as usize)
}

struct CopyStickerLink;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [],
   description: "Copies and opens sticker links from messages",
   version: "0.1.2",
   author: "DavidHiFi",
)]
impl Plugin for CopyStickerLink {
   async fn init() -> Result<(), String> {
      let options = Options::load();
      let copy = add_row(COPY, options.label)?;
      let open = options
         .open
         .then(|| add_row(OPEN, "Open Sticker Link".to_owned()))
         .transpose()?;
      COPY_ROW.set(Some(copy));
      OPEN_ROW.set(open);
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      match key {
         OptionsKey::Label => {
            if let Ok(row) = add_row(COPY, settings.label) {
               COPY_ROW.set(Some(row));
            }
         }
         OptionsKey::Open => {
            if settings.open {
               if let Ok(row) = add_row(OPEN, "Open Sticker Link".to_owned()) {
                  OPEN_ROW.set(Some(row));
               }
            } else {
               OPEN_ROW.set(None);
            }
         }
         _ => {}
      }
   }

   fn action_visible(_tag: u32, message: &Message) -> bool {
      !message.sticker_items().is_empty()
         || message
            .snapshots()
            .into_iter()
            .any(|snapshot| !snapshot.sticker_items().is_empty())
   }

   async fn message_action(tag: u32, _child: Option<u32>, message: &Message) {
      let options = Options::load();
      if !matches!(tag, COPY | OPEN) || (tag == OPEN && !options.open) {
         return;
      }
      let stickers = message_stickers(message);
      let Some(sticker) = pick_sticker(&stickers).await else {
         return;
      };
      let url = sticker_link(
         sticker.id,
         format(sticker.format),
         picture_size(options.size),
      );
      if tag == OPEN {
         if open_url(&url).is_err() {
            toast("Couldn't open the sticker link");
         }
      } else {
         copy(&url);
         if options.toast {
            toast("Link copied!");
         }
      }
   }
}
