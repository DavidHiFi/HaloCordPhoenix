//! Markdown Tables (Equicord's markdownTables): GitHub-style tables in messages.
//!
//! Phoenix shows a table as plain text lines, so this draws it lined up in a code block under the
//! message. The Table and Raw buttons of the original are one row on the message's menu, which
//! "Hide the Table/Raw toggle" takes away.

mod logic;

use std::{
   cell::RefCell,
   collections::BTreeSet,
};

use sunbird::plugin::{
   stores::drawn_message,
   entities::Message,
   ui::{
      Action,
      Choice,
      Decorator,
      MessageAction,
      Piece,
      Rendered,
      add_message_action,
      decorate,
   },
};
use sunbird_sdk::Decoration;

const LINE: u32 = 1;
const SHOW_RAW: u32 = 2;
const SHOW_TABLE: u32 = 3;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "hideToggle",
      title = "Hide the Table/Raw toggle",
      description = "Always show the tables, without the row on a message's menu that switches one off",
      default = true
   )]
   hide: bool,
   #[setting(
      key = "maxRows",
      title = "Most rows shown",
      description = "How many table rows the lined-up copy shows at most (5 to 500)",
      default = 50.0
   )]
   most: f64,
}

thread_local! {
   static HELD: RefCell<Option<Decorator>> = const { RefCell::new(None) };
   static ROWS: RefCell<Vec<Action>> = const { RefCell::new(Vec::new()) };
   /// The messages switched to their raw text.
   static RAW: RefCell<BTreeSet<u64>> = const { RefCell::new(BTreeSet::new()) };
}

/// Draws `id` again, or every message without one.
fn redraw(id: Option<u64>) {
   HELD.with_borrow(|held| {
      if let Some(held) = held {
         held.invalidate(id);
      }
   });
}

fn place_rows(hide: bool) {
   ROWS.take();
   if hide {
      RAW.take();
      return;
   }
   let mut rows = Vec::new();
   for (tag, label) in [(SHOW_RAW, "Show Raw"), (SHOW_TABLE, "Show Table")] {
      let row = MessageAction {
         row:         Choice { label: label.to_owned(), icon: None, danger: false },
         priority:    0,
         conditional: true,
         children:    Vec::new(),
      };
      if let Ok(placed) = add_message_action(tag, &row) {
         rows.push(placed);
      }
   }
   ROWS.set(rows);
}

struct MarkdownTables;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway],
   description: "Draws a message's markdown table lined up under the message",
   version: "0.2.0",
   author: "HaloCord (from Equicord's MarkdownTables by yafyx)",
)]
impl Plugin for MarkdownTables {
   async fn init() -> Result<(), String> {
      match decorate(LINE, Decoration::MessageContentMarkup.name(), 0) {
         Ok(held) => HELD.set(Some(held)),
         Err(err) => {
            sunbird::plugin::log::write(
               sunbird::plugin::log::Level::Warn,
               &format!("markdown-tables: no message line here ({})", err.name()),
            );
         },
      }
      place_rows(Options::load().hide);
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, options: Options) {
      place_rows(options.hide);
      redraw(None);
   }

   fn action_visible(tag: u32, message: &Message) -> bool {
      let Some(id) = message.id() else { return false };
      let raw = RAW.with_borrow(|raw| raw.contains(&id));
      raw == (tag == SHOW_TABLE)
         && message.content().is_some_and(|content| !logic::tables(&content).is_empty())
   }

   async fn message_action(tag: u32, _child: Option<u32>, message: &Message) {
      let Some(id) = message.id() else { return };
      RAW.with_borrow_mut(|raw| {
         if tag == SHOW_RAW {
            raw.insert(id);
         } else {
            raw.remove(&id);
         }
      });
      redraw(Some(id));
   }

   fn render(_tag: u32, id: u64) -> Option<Rendered> {
      if RAW.with_borrow(|raw| raw.contains(&id)) {
         return None;
      }
      let found = logic::tables(&drawn_message(id)?.content);
      if found.is_empty() {
         return None;
      }
      let most = logic::max_rows(Options::load().most);
      let blocks: Vec<String> = found.iter().map(|table| logic::block(table, most)).collect();
      let piece = Piece { text: blocks.join("\n"), color: None, icons: Vec::new() };
      Some(Rendered { pieces: vec![piece], tint: None })
   }
}
