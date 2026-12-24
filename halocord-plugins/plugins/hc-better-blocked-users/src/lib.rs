mod logic;

use std::{
   cell::RefCell,
   collections::HashMap,
};

use exports::sunbird::plugin::ui_handler::Event as UiEvent;
use logic::Person;
use sunbird::plugin::{
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   json::Value,
   settings::{
      self,
      Kind,
      Spec,
      SwitchSpec,
   },
   types::Place,
   ui::{
      Align,
      Button,
      ButtonStyle,
      Component,
      Input,
      InputStyle,
      Mounted,
      Node,
      Scroll,
      Space,
      Stack,
      Text,
      TextStyle,
      UiError,
      copy,
      open_page,
      toast,
   },
};
use sunbird_sdk::Event;

const OPEN: &str = "openList";
const USERNAMES: &str = "showUsernames";
const MENTION: &str = "copyMention";

const READY: u32 = 1;
const ADD: u32 = 2;
const REMOVE: u32 = 3;
const PAGE: u32 = 10;
const SEARCH: u32 = 11;
/// Copy buttons are tagged from here, one per row shown.
const ROW: u32 = 1000;
/// Discord's relationship type for a block.
const BLOCKED: u64 = 2;

struct Page {
   _page: Mounted,
   list:  Node,
   count: Node,
   rows:  Vec<Node>,
   shown: Vec<Person>,
}

#[derive(Default)]
struct State {
   blocked: HashMap<u64, Person>,
   names:   HashMap<u64, (String, String)>,
   hooks:   Vec<Subscription>,
   page:    Option<Page>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn switch(key: &str, default: bool) -> bool {
   match settings::get(key) {
      settings::Value::Switch(on) => on,
      _ => default,
   }
}

fn define() {
   let toggle = |key: &str, title: &str, description: &str, default: bool| Spec {
      key:         key.to_owned(),
      title:       title.to_owned(),
      description: Some(description.to_owned()),
      kind:        Kind::Switch(SwitchSpec { default, holds: None }),
   };
   settings::define(&[
      Spec {
         key:         OPEN.to_owned(),
         title:       "Open the blocked list".to_owned(),
         description: Some("A page listing everyone you blocked, with a search box".to_owned()),
         kind:        Kind::Button(None),
      },
      toggle(USERNAMES, "Show usernames", "Show each person's @username under their name", true),
      toggle(MENTION, "Copy as a mention", "The copy button copies a mention in place of the plain ID", false),
   ]);
}

fn id(json: &Value, key: &str) -> Option<u64> {
   let value = json.get(key)?;
   value.text().and_then(|text| text.parse().ok()).or_else(|| value.unsigned())
}

fn learn(state: &mut State, user: &Value) {
   let Some(user_id) = id(user, "id") else {
      return;
   };
   let username = user.get("username").and_then(|name| name.text()).unwrap_or_default();
   let name = user
      .get("global_name")
      .and_then(|name| name.text())
      .filter(|name| !name.is_empty())
      .unwrap_or_else(|| username.clone());
   state.names.insert(user_id, (name, username));
}

fn relationship(state: &mut State, json: &Value) {
   if let Some(user) = json.get("user") {
      learn(state, &user);
   }
   let Some(user) = id(json, "user_id").or_else(|| id(json, "id")) else {
      return;
   };
   if json.get("type").and_then(|kind| kind.unsigned()) != Some(BLOCKED) {
      state.blocked.remove(&user);
      return;
   }
   let (name, username) = state
      .names
      .get(&user)
      .cloned()
      .unwrap_or_else(|| (format!("User {user}"), String::new()));
   state.blocked.insert(user, Person { id: user, name, username });
}

fn text(value: String, style: TextStyle) -> Component {
   Component::Text(Text { value, style, color: None })
}

fn stack(gap: Space, align: Align) -> Stack {
   Stack { gap, align, wrap: false }
}

fn row(at: usize, person: &Person, usernames: bool) -> Result<Node, UiError> {
   let row = Node::create(PAGE, &Component::Row(stack(Space::Md, Align::Center)))?;
   let names = Node::create(PAGE, &Component::Column(stack(Space::None, Align::Start)))?;
   names.insert(&Node::create(PAGE, &text(person.name.clone(), TextStyle::Body))?, None);
   if usernames && !person.username.is_empty() {
      names.insert(&Node::create(PAGE, &text(format!("@{}", person.username), TextStyle::Muted))?, None);
   }
   row.insert(&names, None);
   row.insert(
      &Node::create(ROW + at as u32, &Component::Button(Button {
         label:    "Copy ID".to_owned(),
         icon:     None,
         style:    ButtonStyle::Secondary,
         active:   false,
         disabled: false,
      }))?,
      None,
   );
   Ok(row)
}

/// Puts the people matching `query` in the open page's list.
fn fill(state: &mut State, query: &str) {
   let everyone: Vec<Person> = state.blocked.values().cloned().collect();
   let usernames = switch(USERNAMES, true);
   let Some(page) = &mut state.page else {
      return;
   };
   for old in page.rows.drain(..) {
      page.list.remove(&old);
   }
   page.shown = logic::search(&everyone, query);
   let _ = page.count.update(&text(logic::count(page.shown.len(), everyone.len()), TextStyle::Muted));
   for (at, person) in page.shown.iter().enumerate() {
      if let Ok(node) = row(at, person, usernames) {
         page.list.insert(&node, None);
         page.rows.push(node);
      }
   }
}

fn open() -> Result<(), UiError> {
   let root = Node::create(PAGE, &Component::Column(stack(Space::Md, Align::Stretch)))?;
   root.insert(
      &Node::create(SEARCH, &Component::Input(Input {
         initial:     String::new(),
         placeholder: "Search blocked people".to_owned(),
         style:       InputStyle::Search,
         multiline:   false,
      }))?,
      None,
   );
   let count = Node::create(PAGE, &text(String::new(), TextStyle::Muted))?;
   root.insert(&count, None);
   let list = Node::create(PAGE, &Component::Scroll(Scroll { max_height: None, columns: 1 }))?;
   root.insert(&list, None);
   let page = open_page("Blocked people", &root)?;
   STATE.with_borrow_mut(|state| {
      state.page = Some(Page { _page: page, list, count, rows: Vec::new(), shown: Vec::new() });
      fill(state, "");
   });
   Ok(())
}

struct BetterBlockedUsers;

#[sunbird_sdk::plugin(
   platform: "desktop",
   grants: [gateway],
   description: "A searchable page of everyone you blocked, opened from this plugin's settings",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for BetterBlockedUsers {
   async fn init() -> Result<(), String> {
      define();
      let all = || Filter { channel: None, guild: None, author: None };
      let gateway = |err: sunbird::plugin::gateway::GatewayError| err.name().to_owned();
      let mut hooks = Vec::new();
      for (tag, event) in [
         (READY, Event::Ready.name()),
         (ADD, Event::RelationshipAdd.name()),
         (ADD, Event::RelationshipUpdate.name()),
         (REMOVE, Event::RelationshipRemove.name()),
      ] {
         hooks.push(subscribe(tag, event, all()).map_err(gateway)?);
      }
      STATE.with_borrow_mut(|state| state.hooks = hooks);
      Ok(())
   }

   async fn setting_pressed(key: String) {
      if key == OPEN
         && let Err(err) = open() {
            toast(&format!("Could not open the blocked list ({})", err.name()));
         }
   }

   async fn gateway_event(tag: u32, payload: &Payload) {
      let json = payload.json();
      STATE.with_borrow_mut(|state| {
         match tag {
            READY => {
               state.blocked.clear();
               for user in json.get("users").map(|list| list.items()).unwrap_or_default() {
                  learn(state, &user);
               }
               for each in json.get("relationships").map(|list| list.items()).unwrap_or_default() {
                  relationship(state, &each);
               }
            },
            ADD => relationship(state, &json),
            REMOVE => {
               if let Some(user) = id(&json, "id").or_else(|| id(&json, "user_id")) {
                  state.blocked.remove(&user);
               }
            },
            _ => {},
         }
      });
   }

   async fn ui_event(tag: u32, event: UiEvent, _place: Place) {
      match (tag, event) {
         (SEARCH, UiEvent::Input(query) | UiEvent::Submit(query)) => {
            STATE.with_borrow_mut(|state| fill(state, &query));
         },
         (PAGE, UiEvent::Dismissed) => STATE.with_borrow_mut(|state| state.page = None),
         (at, UiEvent::Press) if at >= ROW => {
            let person = STATE.with_borrow(|state| {
               state.page.as_ref().and_then(|page| page.shown.get((at - ROW) as usize).cloned())
            });
            if let Some(person) = person {
               let what = if switch(MENTION, false) { format!("<@{}>", person.id) } else { person.id.to_string() };
               copy(&what);
               toast(&format!("Copied {}", person.name));
            }
         },
         _ => {},
      }
   }
}
