//! The pieces a plugin's window is built from, so every window lines up the same way. Include it
//! with `#[path = "../../shared/window.rs"] mod window;`.
//!
//! What Discord's dialogs do on Desktop, which these are written around: a button draws its label
//! and never its icon, only `Primary` and `Danger` look different from the rest, and a grid row
//! gives each child the width of its own content unless the child is a column.
#![allow(dead_code, reason = "each plugin uses its own share of these")]

use crate::sunbird::plugin::ui::{
   Align,
   Button,
   ButtonStyle,
   Component,
   Dialog,
   DialogSize,
   Image,
   Input,
   InputStyle,
   Mounted,
   Node,
   Scroll,
   Select,
   SelectEntry,
   Space,
   Stack,
   Text,
   TextStyle,
   Toggle,
   UiError,
   open_dialog,
};

pub type Made = Result<Node, UiError>;

/// The tag of everything that never answers a press.
pub const QUIET: u32 = u32::MAX;

fn filled(component: &Component, tag: u32, children: Vec<Node>) -> Made {
   let node = Node::create(tag, component)?;
   for child in &children {
      node.insert(child, None);
   }
   Ok(node)
}

pub fn row(gap: Space, children: Vec<Node>) -> Made {
   filled(&Component::Row(Stack { gap, align: Align::Center, wrap: false }), QUIET, children)
}

/// A row that goes on to the next line when it runs out of room.
pub fn wrapping(gap: Space, children: Vec<Node>) -> Made {
   filled(&Component::Row(Stack { gap, align: Align::Center, wrap: true }), QUIET, children)
}

pub fn column(gap: Space, children: Vec<Node>) -> Made {
   tagged_column(QUIET, gap, children)
}

/// A column with a tag, for a window's root, whose tag hears `Dismissed`.
pub fn tagged_column(tag: u32, gap: Space, children: Vec<Node>) -> Made {
   filled(&Component::Column(Stack { gap, align: Align::Stretch, wrap: false }), tag, children)
}

/// One cell of a `grid`, as wide as its neighbours, with its content in the middle.
pub fn cell(children: Vec<Node>) -> Made {
   filled(&Component::Column(Stack { gap: Space::Xs, align: Align::Center, wrap: false }), QUIET, children)
}

/// Even columns. The last row is filled up with empty cells, or its cells would be wider.
pub fn grid(max_height: Option<u32>, columns: u8, mut cells: Vec<Node>) -> Made {
   while columns > 1 && !cells.len().is_multiple_of(usize::from(columns)) {
      cells.push(cell(vec![text("", TextStyle::Muted)?])?);
   }
   filled(&Component::Scroll(Scroll { max_height, columns }), QUIET, cells)
}

pub fn scroll(max_height: u32, children: Vec<Node>) -> Made {
   filled(&Component::Scroll(Scroll { max_height: Some(max_height), columns: 1 }), QUIET, children)
}

pub fn text(value: &str, style: TextStyle) -> Made {
   Node::create(QUIET, &Component::Text(Text { value: value.to_owned(), style, color: None }))
}

pub fn coloured(value: &str, style: TextStyle, color: u32) -> Made {
   Node::create(QUIET, &Component::Text(Text { value: value.to_owned(), style, color: Some(color) }))
}

pub fn button(tag: u32, label: &str, style: ButtonStyle) -> Made {
   Node::create(tag, &Component::Button(Button {
      label: label.to_owned(),
      icon: None,
      style,
      active: false,
      disabled: false,
   }))
}

/// One of several buttons of which the picked one is lit.
pub fn pick(tag: u32, label: &str, picked: bool) -> Made {
   button(tag, label, if picked { ButtonStyle::Primary } else { ButtonStyle::Secondary })
}

pub fn image(url: &str, width: u32, height: u32) -> Made {
   Node::create(QUIET, &Component::Image(Image { url: url.to_owned(), width, height }))
}

pub fn input(tag: u32, initial: &str, placeholder: &str, multiline: bool) -> Made {
   Node::create(tag, &Component::Input(Input {
      initial: initial.to_owned(),
      placeholder: placeholder.to_owned(),
      style: InputStyle::Plain,
      multiline,
   }))
}

/// `entries` as value and label. Picks arrive as `Event::Input(value)`.
pub fn select(tag: u32, entries: &[(&str, &str)], selected: &str) -> Made {
   Node::create_select(tag, &Select {
      entries:  entries
         .iter()
         .map(|(value, label)| SelectEntry { value: (*value).to_owned(), label: (*label).to_owned() })
         .collect(),
      selected: Some(selected.to_owned()),
   })
}

pub fn toggle(tag: u32, label: &str, on: bool) -> Made {
   Node::create(tag, &Component::Toggle(Toggle { label: label.to_owned(), on }))
}

pub fn divider() -> Made {
   Node::create(QUIET, &Component::Divider)
}

/// A part of a window that is drawn anew by itself, so the rest keeps its scroll and its typing.
pub struct Area {
   holder: Node,
   body:   Node,
}

impl Area {
   pub fn new(body: Node) -> Result<Self, UiError> {
      let holder = column(Space::None, Vec::new())?;
      holder.insert(&body, None);
      Ok(Self { holder, body })
   }

   pub const fn node(&self) -> &Node {
      &self.holder
   }

   pub fn swap(&mut self, body: Node) {
      self.holder.insert(&body, None);
      self.holder.remove(&self.body);
      self.body = body;
   }
}

/// Opens `root` as a dialog. It closes when what this returns is dropped.
pub fn open(title: &str, size: DialogSize, root: &Node, footer: Option<&Node>) -> Result<Mounted, UiError> {
   open_dialog(&Dialog { title: title.to_owned(), subtitle: None, size }, root, footer)
}
