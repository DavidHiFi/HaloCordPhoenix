//! Markdown Tables (Equicord's markdownTables): GitHub-style tables in messages.
//!
//! Phoenix shows table markdown as plain text lines and gives plugins no way to
//! draw a real table inside a message, so this draws the lined-up table under
//! the message instead, the same compromise as other text ports. The original's
//! Table/Raw toggle has no Phoenix counterpart, so there is nothing to hide; the
//! lined-up copy always shows while the plugin is on, up to the row cap.

mod logic;

use std::cell::RefCell;

use sunbird::plugin::{
   stores::drawn_message,
   ui::{
      Decorator,
      Piece,
      Rendered,
      decorate,
   },
};
use sunbird_sdk::Decoration;

const LINE: u32 = 1;

#[derive(sunbird_sdk::Settings)]
struct Options {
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
}

struct MarkdownTables;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway],
   description: "Lines a message's markdown table up neatly under the message",
   version: "0.1.0",
   author: "HaloCord (from Equicord's MarkdownTables by yafyx)",
)]
impl Plugin for MarkdownTables {
   async fn init() -> Result<(), String> {
      match decorate(LINE, Decoration::MessageContent.name(), 0) {
         Ok(held) => HELD.set(Some(held)),
         Err(err) => {
            sunbird::plugin::log::write(
               sunbird::plugin::log::Level::Warn,
               &format!("markdown-tables: no message line here ({})", err.name()),
            );
         },
      }
      Ok(())
   }

   fn render(_tag: u32, id: u64) -> Option<Rendered> {
      let drawn = drawn_message(id)?;
      let found = logic::tables(&drawn.content);
      if found.is_empty() {
         return None;
      }
      let most = logic::max_rows(Options::load().most);
      let mut pieces = Vec::new();
      for table in &found {
         if !pieces.is_empty() {
            pieces.push(Piece { text: "\n\n".to_owned(), color: None, icons: Vec::new() });
         }
         for line in logic::lines(table, most) {
            pieces.push(Piece { text: format!("{line}\n"), color: None, icons: Vec::new() });
         }
      }
      Some(Rendered { pieces, tint: None })
   }
}
