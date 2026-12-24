use std::{
   cell::{Cell, RefCell},
   collections::HashMap,
};

use crate::sunbird::plugin::ui::{
   Align, Button, ButtonStyle, Component, Mounted, Node, Scroll, Space, Stack, Text, TextStyle,
   UiError, navigate, open_page, toast,
};

use crate::{Entry, Pins, UiEvent, account_pins, groups, save_pins};

#[derive(Clone)]
enum Action {
   Open(u64),
   Toggle(String),
}

struct Page {
   account: u64,
   root_tag: u32,
   root: Node,
   content: Node,
   actions: HashMap<u32, Action>,
   entries: HashMap<u64, Entry>,
   selected: Option<u64>,
   _mount: Mounted,
}

thread_local! {
   static PAGE: RefCell<Option<Page>> = const { RefCell::new(None) };
   static TAG: Cell<u32> = const { Cell::new(1000) };
}

fn tag() -> u32 {
   TAG.with(|tag| {
      let next = tag.get();
      tag.set(next.wrapping_add(1));
      next
   })
}

fn text(label: &str, style: TextStyle) -> Result<Node, UiError> {
   Node::create(0, &Component::Text(Text { value: label.to_owned(), style, color: None }))
}

fn button(label: &str, path: &str, active: bool, action: Action, actions: &mut HashMap<u32, Action>) -> Result<Node, UiError> {
   let tag = tag();
   let button = Node::create(tag, &Component::Button(Button {
      label: label.to_owned(), icon: Some(crate::icon(path)), style: ButtonStyle::Secondary,
      active, disabled: false,
   }))?;
   actions.insert(tag, action);
   Ok(button)
}

fn contents(pins: &Pins, entries: &HashMap<u64, Entry>, selected: Option<u64>) -> Result<(Node, HashMap<u32, Action>), UiError> {
   let list = Node::create(0, &Component::Column(Stack {
      gap: Space::Sm, align: Align::Stretch, wrap: false,
   }))?;
   let mut actions = HashMap::new();
   let groups = groups(pins, entries);
   if groups.is_empty() {
      list.insert(&text("Right-click a person you chat with and choose Pin DM.", TextStyle::Muted)?, None);
   }
   for (index, group) in groups.into_iter().enumerate() {
      let heading = format!("{} ({})", group.name, group.entries.len());
      if index < pins.categories.len() {
         let path = if group.collapsed { "M9 5l7 7-7 7" } else { "M5 9l7 7 7-7" };
         list.insert(&button(&heading, path, false, Action::Toggle(group.name.to_owned()), &mut actions)?, None);
      } else {
         list.insert(&text(&heading, TextStyle::Heading)?, None);
      }
      for entry in group.visible(selected) {
         let path = "M5 4h14a2 2 0 0 1 2 2v10a2 2 0 0 1-2 2H9l-6 4V6a2 2 0 0 1 2-2Z";
         list.insert(&button(entry.label(), path, Some(entry.channel) == selected, Action::Open(entry.channel), &mut actions)?, None);
      }
   }
   Ok((list, actions))
}

pub fn show(account: u64, pins: &Pins, entries: HashMap<u64, Entry>, selected: Option<u64>) -> Result<(), UiError> {
   let root_tag = tag();
   let root = Node::create(root_tag, &Component::Scroll(Scroll { max_height: None, columns: 1 }))?;
   let (content, actions) = contents(pins, &entries, selected)?;
   root.insert(&content, None);
   close();
   let mount = open_page("Pin DMs", &root)?;
   PAGE.with_borrow_mut(|page| *page = Some(Page {
      account, root_tag, root, content, actions, entries, selected, _mount: mount,
   }));
   Ok(())
}

pub fn close() {
   PAGE.with_borrow_mut(|page| *page = None);
}

pub fn on_event(tag: u32, event: UiEvent) {
   let opened = PAGE.with_borrow_mut(|state| {
      let page = state.as_mut()?;
      if tag == page.root_tag && matches!(event, UiEvent::Dismissed) {
         *state = None;
         return None;
      }
      if !matches!(event, UiEvent::Press) {
         return None;
      }
      let pins = account_pins(page.account)?;
      match page.actions.get(&tag)?.clone() {
         Action::Open(channel) => return Some(channel),
         Action::Toggle(name) => toggle(page, pins, &name),
      }
      None
   });
   if let Some(channel) = opened {
      match navigate(None, channel, None) {
         Ok(()) => close(),
         Err(_) => toast("Could not open this DM."),
      }
   }
}

fn toggle(page: &mut Page, mut pins: Pins, name: &str) {
   let Some(index) = pins.category(name) else { return };
   pins.categories[index].collapsed = !pins.categories[index].collapsed;
   let Ok((content, actions)) = contents(&pins, &page.entries, page.selected) else {
      toast("Could not update Pin DMs.");
      return;
   };
   if let Err(message) = save_pins(page.account, pins) {
      toast(message);
      return;
   }
   page.root.remove(&page.content);
   page.root.insert(&content, None);
   page.content = content;
   page.actions = actions;
}
