//! The dialog that picks which files and embeds the next forward carries.

use std::cell::RefCell;

use super::{
   UiEvent,
   id_of,
   logic::Parts,
   toast,
};
use crate::sunbird::plugin::{
   entities::Message,
   host::now,
   json::Value,
   ui::{
      Align,
      Button,
      ButtonStyle,
      Checkbox,
      Component,
      Dialog,
      DialogSize,
      Mounted,
      Node,
      Scroll,
      Space,
      Stack,
      Text,
      TextStyle,
      UiError,
      open_dialog,
   },
};

const ROOT: u32 = 10;
const SAVE: u32 = 11;
const CANCEL: u32 = 12;
const EVERYTHING: u32 = 13;
const PART: u32 = 100;

/// How long a choice waits for its forward.
const KEPT_MS: u64 = 10 * 60_000;
/// How long it lasts after the first send, for a forward to several places.
const USED_MS: u64 = 15_000;

#[derive(Clone, Copy)]
enum Part {
   Embed(u32),
   File(u64),
}

struct Row {
   part:  Part,
   label: String,
   on:    bool,
   node:  Node,
}

struct Open {
   message:    u64,
   rows:       Vec<Row>,
   everything: Node,
   all:        bool,
   _dialog:    Mounted,
}

struct Choice {
   message: u64,
   parts:   Parts,
   until:   u64,
}

thread_local! {
   static OPEN: RefCell<Option<Open>> = const { RefCell::new(None) };
   static CHOICE: RefCell<Option<Choice>> = const { RefCell::new(None) };
}

/// The parts picked for `message`, if any.
pub fn chosen(message: u64, at: u64) -> Option<Parts> {
   CHOICE.with_borrow_mut(|choice| {
      if choice.as_ref().is_some_and(|choice| choice.until < at) {
         *choice = None;
      }
      let choice = choice.as_mut().filter(|choice| choice.message == message)?;
      choice.until = choice.until.min(at + USED_MS);
      Some(choice.parts.clone())
   })
}

/// The message's own JSON, or that of the forward inside it.
fn parts_of(json: &Value) -> Vec<(Part, String)> {
   let inner = json
      .get("message_snapshots")
      .and_then(|list| list.items().into_iter().next()?.get("message"));
   let json = inner.as_ref().unwrap_or(json);
   let items = |key: &str| json.get(key).map(|list| list.items()).unwrap_or_default();
   let text = |value: &Value, key: &str| value.get(key)?.text().filter(|text| !text.is_empty());
   let files = items("attachments").into_iter().filter_map(|file| {
      let name = text(&file, "title").or_else(|| text(&file, "filename"))?;
      Some((Part::File(id_of(&file.get("id")?)?), name))
   });
   let embeds = (0_u32..).zip(items("embeds")).map(|(at, embed)| {
      let label = text(&embed, "title")
         .or_else(|| text(&embed.get("author")?, "name"))
         .or_else(|| text(&embed.get("provider")?, "name"))
         .or_else(|| text(&embed, "url"))
         .unwrap_or_else(|| format!("Embed {}", at + 1));
      (Part::Embed(at), label)
   });
   files.chain(embeds).collect()
}

pub fn has_parts(message: &Message) -> bool {
   let has = |message: &Message| !message.attachments().is_empty() || !message.embeds().is_empty();
   has(message) || message.snapshots().iter().any(has)
}

fn text(value: &str, style: TextStyle) -> Result<Node, UiError> {
   Node::create(ROOT, &Component::Text(Text { value: value.to_owned(), style, color: None }))
}

fn button(tag: u32, label: &str, style: ButtonStyle) -> Result<Node, UiError> {
   Node::create(tag, &Component::Button(Button {
      label: label.to_owned(),
      icon: None,
      style,
      active: false,
      disabled: false,
   }))
}

fn build(message: u64, parts: Vec<(Part, String)>) -> Result<Open, UiError> {
   let stack = |align| Stack { gap: Space::Sm, align, wrap: false };
   let before = chosen_now(message);
   let root = Node::create(ROOT, &Component::Column(stack(Align::Stretch)))?;
   let all = before.is_none();
   let everything = Node::create_checkbox(EVERYTHING, &Checkbox {
      label:   "Forward everything".to_owned(),
      checked: all,
   })?;
   root.insert(&everything, None);
   let hint = "Message text will not be forwarded when this option is disabled";
   root.insert(&text(hint, TextStyle::Muted)?, None);
   let list = Node::create(ROOT, &Component::Scroll(Scroll { max_height: Some(320), columns: 1 }))?;
   let mut rows = Vec::with_capacity(parts.len());
   for (tag, (part, label)) in (PART..).zip(parts) {
      let on = before.as_ref().is_none_or(|parts| match part {
         Part::Embed(at) => parts.embeds.contains(&at),
         Part::File(id) => parts.attachments.contains(&id),
      });
      let node = Node::create_checkbox(tag, &Checkbox { label: label.clone(), checked: on })?;
      list.insert(&node, None);
      rows.push(Row { part, label, on, node });
   }
   root.insert(&list, None);
   let footer = Node::create(ROOT, &Component::Row(stack(Align::End)))?;
   footer.insert(&button(CANCEL, "Cancel", ButtonStyle::Secondary)?, None);
   footer.insert(&button(SAVE, "Save", ButtonStyle::Primary)?, None);
   let dialog = Dialog {
      title:    "Choose what to forward".to_owned(),
      subtitle: Some("Your choice is used the next time you forward this message.".to_owned()),
      size:     DialogSize::Small,
   };
   let dialog = open_dialog(&dialog, &root, Some(&footer))?;
   Ok(Open { message, rows, everything, all, _dialog: dialog })
}

fn chosen_now(message: u64) -> Option<Parts> {
   CHOICE.with_borrow(|choice| {
      choice.as_ref().filter(|choice| choice.message == message).map(|choice| choice.parts.clone())
   })
}

pub fn open(message: &Message) {
   let parts = parts_of(&message.json());
   let Some(id) = message.id().filter(|_| !parts.is_empty()) else {
      toast("That message has no files or embeds to pick from.");
      return;
   };
   match build(id, parts) {
      Ok(open) => OPEN.set(Some(open)),
      Err(_) => toast("Couldn't open the forward choices."),
   }
}

fn save(open: &Open) {
   if open.all {
      CHOICE.set(None);
      return;
   }
   let mut parts = Parts::default();
   for row in open.rows.iter().filter(|row| row.on) {
      match row.part {
         Part::Embed(at) => parts.embeds.push(at),
         Part::File(id) => parts.attachments.push(id),
      }
   }
   CHOICE.set(Some(Choice { message: open.message, parts, until: now() + KEPT_MS }));
   toast("Saved. Now forward the message.");
}

fn toggled(open: &mut Open, tag: u32, on: bool) {
   if tag == EVERYTHING {
      open.all = on;
      if on {
         for row in &mut open.rows {
            row.on = true;
            let _ = row.node.update_checkbox(&Checkbox { label: row.label.clone(), checked: true });
         }
      }
      return;
   }
   let Some(row) = tag.checked_sub(PART).and_then(|at| open.rows.get_mut(at as usize)) else {
      return;
   };
   row.on = on;
   if !on && open.all {
      open.all = false;
      let _ = open.everything.update_checkbox(&Checkbox {
         label:   "Forward everything".to_owned(),
         checked: false,
      });
   }
}

pub fn event(tag: u32, event: &UiEvent) {
   match (tag, event) {
      (SAVE, UiEvent::Press) => {
         if let Some(open) = OPEN.take() {
            save(&open);
         }
      },
      (CANCEL, UiEvent::Press) | (ROOT, UiEvent::Dismissed) => OPEN.set(None),
      (tag, UiEvent::Toggled(on)) => OPEN.with_borrow_mut(|open| {
         if let Some(open) = open {
            toggled(open, tag, *on);
         }
      }),
      _ => {},
   }
}
