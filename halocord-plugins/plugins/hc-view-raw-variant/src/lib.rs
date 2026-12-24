mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler::Event;
use logic::Thing;
use sunbird::plugin::{
   discord::get,
   json::Value,
   types::{
      Icon,
      Place,
   },
   ui::{
      Action,
      Align,
      Button,
      ButtonStyle,
      Choice,
      Component,
      MenuAction,
      MenuTarget,
      Mounted,
      Node,
      Space,
      Stack,
      Text,
      TextStyle,
      add_menu_action,
      copy,
      open_page,
      toast,
   },
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "users",
      title = "On people",
      description = "Add View raw to a person's right-click menu",
      default = true
   )]
   users:    bool,
   #[setting(
      key = "channels",
      title = "On channels",
      description = "Add View raw to a channel's right-click menu",
      default = true
   )]
   channels: bool,
   #[setting(
      key = "servers",
      title = "On servers",
      description = "Add View raw to a server's right-click menu",
      default = true
   )]
   servers:  bool,
}

const ROOT: u32 = 0;
const COPY_JSON: u32 = 1;
const COPY_ID: u32 = 2;

/// The second row under View raw copies at once; the first opens the viewer.
const COPY: u32 = 1;

struct Page {
   _mounted: Mounted,
   json:     String,
   id:       String,
}

thread_local! {
   static ROWS: RefCell<Vec<Action>> = const { RefCell::new(Vec::new()) };
   static PAGE: RefCell<Option<Page>> = const { RefCell::new(None) };
}

fn choice(label: &str) -> Choice {
   Choice { label: label.to_owned(), icon: None, danger: false }
}

fn add_rows() -> Result<(), String> {
   let options = Options::load();
   let mut rows = Vec::new();
   for (on, target) in [
      (options.users, MenuTarget::User),
      (options.channels, MenuTarget::Channel),
      (options.servers, MenuTarget::Guild),
   ] {
      if !on {
         continue;
      }
      let row = MenuAction {
         row:         Choice {
            label:  "View raw".to_owned(),
            icon:   Some(Icon::Mana("AngleBrackets".to_owned())),
            danger: false,
         },
         priority:    0,
         conditional: false,
         children:    vec![choice("View raw"), choice("Copy raw JSON")],
      };
      rows.push(add_menu_action(ROOT, target, &row).map_err(|err| err.name().to_owned())?);
   }
   ROWS.set(rows);
   Ok(())
}

fn text_node(value: &str, style: TextStyle) -> Result<Node, String> {
   let text = Text { value: value.to_owned(), style, color: None };
   Node::create(ROOT, &Component::Text(text)).map_err(|err| err.name().to_owned())
}

fn button(label: &str, tag: u32) -> Result<Node, String> {
   Node::create(tag, &Component::Button(Button {
      label:    label.to_owned(),
      icon:     None,
      style:    ButtonStyle::Secondary,
      active:   false,
      disabled: false,
   }))
   .map_err(|err| err.name().to_owned())
}

fn show(title: &str, json: String, id: u64) -> Result<(), String> {
   let column = Stack { gap: Space::Md, align: Align::Stretch, wrap: false };
   let root = Node::create(ROOT, &Component::Column(column)).map_err(|err| err.name())?;
   let row = Stack { gap: Space::Sm, align: Align::Center, wrap: true };
   let actions = Node::create(ROOT, &Component::Row(row)).map_err(|err| err.name())?;
   actions.insert(&button("Copy raw JSON", COPY_JSON)?, None);
   actions.insert(&button("Copy ID", COPY_ID)?, None);
   root.insert(&actions, None);
   let code = text_node(&json, TextStyle::Code)?;
   code.set_code_highlight(true).map_err(|err| err.name())?;
   root.insert(&code, None);
   let mounted = open_page(title, &root).map_err(|err| err.name())?;
   PAGE.set(Some(Page { _mounted: mounted, json, id: id.to_string() }));
   Ok(())
}

struct ViewRawVariant;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [discord_read],
   description: "Adds View raw to the right-click menu of people, channels and servers",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for ViewRawVariant {
   async fn init() -> Result<(), String> {
      add_rows()
   }

   async fn setting_changed(_key: OptionsKey, _options: Options) {
      ROWS.set(Vec::new());
      if let Err(err) = add_rows() {
         toast(&format!("View Raw Variant: {err}"));
      }
   }

   async fn ui_event(tag: u32, event: Event, _place: Place) {
      if matches!(event, Event::Dismissed) && tag == ROOT {
         PAGE.set(None);
         return;
      }
      if !matches!(event, Event::Press) {
         return;
      }
      PAGE.with_borrow(|page| {
         let Some(page) = page.as_ref() else {
            return;
         };
         match tag {
            COPY_JSON => {
               copy(&page.json);
               toast("Copied raw JSON");
            },
            COPY_ID => {
               copy(&page.id);
               toast("Copied ID");
            },
            _ => {},
         }
      });
   }

   async fn menu_action(_tag: u32, child: Option<u32>, target: MenuTarget, id: u64) {
      let thing = match target {
         MenuTarget::User => Thing::User,
         MenuTarget::Channel => Thing::Channel,
         MenuTarget::Guild => Thing::Server,
      };
      let response = match get(logic::path(thing, id)).await {
         Ok(response) if response.status == 200 => response,
         Ok(response) => {
            toast(&format!("View raw: Discord said {}", response.status));
            return;
         },
         Err(err) => {
            toast(&format!("View raw: {}", err.name()));
            return;
         },
      };
      let Some(found) = Value::parse(&response.body) else {
         toast("View raw: Discord sent something that is not JSON");
         return;
      };
      let json = found.to_pretty_text();
      if child == Some(COPY) {
         copy(&json);
         toast("Copied raw JSON");
         return;
      }
      let name = ["global_name", "name", "username"]
         .iter()
         .find_map(|key| found.get(key).and_then(|value| value.text()))
         .filter(|name| !name.is_empty());
      if let Err(err) = show(&logic::title(thing, name.as_deref()), json, id) {
         toast(&format!("View raw: {err}"));
      }
   }
}
