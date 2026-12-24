mod logic;

use std::cell::RefCell;

use sunbird::plugin::{
   entities::Message,
   ui::{
      Action,
      Choice,
      MessageAction,
      add_message_action,
      choose,
      copy,
      toast,
   },
};

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Click {
   #[choice(value = "Left", label = "Show the decoded text first")]
   Left,
   #[choice(value = "Right", label = "Copy the decoded text first")]
   Right,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(key = "clickMethod", title = "Main row", description = "Which of the two rows comes first under Decode Base64", default = Click::Left)]
   click:     Click,
   #[setting(key = "printable", title = "Text only", description = "Leave out decoded pieces that hold control characters, which are almost always binary", default = true)]
   printable: bool,
   #[setting(key = "label", title = "Row label", description = "The message menu row", default = "Decode Base64")]
   label:     String,
}

const ROW: u32 = 1;
const SHOW: u32 = 0;
const COPY: u32 = 1;
/// Buttons a dialog takes.
const MOST_BUTTONS: usize = 3;
/// Characters of one piece shown in the dialog.
const MOST_SHOWN: usize = 1500;

thread_local! {
   static ROW_HANDLE: RefCell<Option<Action>> = const { RefCell::new(None) };
}

fn order(click: Click) -> [u32; 2] {
   if click == Click::Left { [SHOW, COPY] } else { [COPY, SHOW] }
}

fn place_row(options: &Options) {
   ROW_HANDLE.with_borrow_mut(|row| *row = None);
   let children = order(options.click)
      .into_iter()
      .map(|kind| Choice {
         label:  if kind == SHOW { "Decode Base64".to_owned() } else { "Copy Decoded".to_owned() },
         icon:   None,
         danger: false,
      })
      .collect();
   let action = MessageAction {
      row: Choice { label: options.label.clone(), icon: None, danger: false },
      priority: 0,
      conditional: true,
      children,
   };
   match add_message_action(ROW, &action) {
      Ok(row) => ROW_HANDLE.with_borrow_mut(|handle| *handle = Some(row)),
      Err(err) => toast(&format!("Decode Base64: no message menu row here ({})", err.name())),
   }
}

fn cut(text: &str) -> String {
   match text.char_indices().nth(MOST_SHOWN) {
      Some((end, _)) => format!("{}...", &text[..end]),
      None => text.to_owned(),
   }
}

struct DecodeBase64;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [],
   description: "Decodes base64 in a message and shows or copies the text",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for DecodeBase64 {
   async fn init() -> Result<(), String> {
      place_row(&Options::load());
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, settings: Options) {
      place_row(&settings);
   }

   fn action_visible(_tag: u32, message: &Message) -> bool {
      message.content().is_some_and(|text| !logic::candidates(&text).is_empty())
   }

   async fn message_action(_tag: u32, child: Option<u32>, message: &Message) {
      let options = Options::load();
      let pieces = logic::decoded(&message.content().unwrap_or_default(), options.printable);
      if pieces.is_empty() {
         toast("No base64 text in this message");
         return;
      }
      let kind = order(options.click)[child.unwrap_or(0) as usize % 2];
      if kind == COPY {
         copy(&pieces.join("\n"));
         toast("Decoded content copied");
         return;
      }
      let body = pieces
         .iter()
         .enumerate()
         .map(|(index, piece)| format!("{}. {}", index + 1, cut(piece)))
         .collect::<Vec<_>>()
         .join("\n\n");
      let buttons = pieces
         .iter()
         .take(MOST_BUTTONS)
         .enumerate()
         .map(|(index, _)| Choice { label: format!("Copy Decoded Content {}", index + 1), icon: None, danger: false })
         .collect();
      if let Some(picked) = choose(Some("Decoded Base64 Content".to_owned()), Some(body), buttons).await
         && let Some(piece) = pieces.get(picked as usize)
      {
         copy(piece);
         toast("Decoded content copied");
      }
   }
}
