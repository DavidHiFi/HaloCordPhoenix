mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler as ui_hook;
use sunbird::plugin::{
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   host::now,
   log::{
      Level,
      write,
   },
   settings::{
      self,
      Choice as SettingChoice,
      Kind,
      Select as SettingSelect,
      Spec,
      Value as SettingValue,
   },
   storage,
   types::{
      Icon,
      Place,
   },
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
      Toggle,
      UiError,
      current_place,
      mount,
      open_page,
      toast,
   },
};
use sunbird_sdk::Slot;

const LOCATION: &str = "location";
const OPEN_EDITOR: &str = "openEditor";

const PAGE: u32 = 10;
const ADD: u32 = 20;
const RESET: u32 = 21;
/// Label, message and drawing inputs per entry, by the entry's place.
const FIELDS: u32 = 1000;
/// Enabled switches per entry place.
const ENABLED: u32 = 3000;
/// Delete buttons per entry place.
const DELETE: u32 = 5000;
/// The mounted buttons themselves, by the entry's place.
const BUTTONS: u32 = 7000;

const DEFAULT_SVG: &str = "<path fill=\"currentColor\" d=\"M20 2H4c-1.1 0-2 .9-2 2v12c0 1.1.9 2 2 2h4l4 4 4-4h4c1.1 0 2-.9 2-2V4c0-1.1-.9-2-2-2z\"/>";

#[derive(Clone, sunbird_sdk::FromJson, sunbird_sdk::ToJson)]
struct Entry {
   id:      String,
   label:   String,
   message: String,
   svg:     String,
   enabled: bool,
}

#[derive(Clone, sunbird_sdk::FromJson, sunbird_sdk::ToJson)]
struct Store {
   items: Vec<Entry>,
}

struct Page {
   _page: Mounted,
   list:  Node,
   rows:  Vec<Node>,
}

#[derive(Default)]
struct State {
   entries: Vec<Entry>,
   mounted: Vec<(Node, Mounted)>,
   page:    Option<Page>,
   sequence: usize,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn text_of(key: &str, default: &str) -> String {
   match settings::get(key) {
      SettingValue::Text(text) => text,
      _ => default.to_owned(),
   }
}

fn define() {
   let place = |value: &str, label: &str| SettingChoice {
      value: value.to_owned(),
      label: label.to_owned(),
   };
   settings::define(&[
      Spec {
         key: LOCATION.to_owned(),
         title: "Where the buttons go".to_owned(),
         description: Some("Beside the message box, in the title bar, in the channel header, or nowhere".to_owned()),
         kind: Kind::Select(SettingSelect {
            options: vec![
               place("chatbar", "Beside the message box"),
               place("headerbar", "In the title bar"),
               place("channeltoolbar", "In the channel header"),
               place("disabled", "Nowhere"),
            ],
            default: "chatbar".to_owned(),
         }),
      },
      Spec {
         key: OPEN_EDITOR.to_owned(),
         title: "Manage buttons".to_owned(),
         description: Some("Open the page that edits your buttons".to_owned()),
         kind: Kind::Button(None),
      },
   ]);
}

fn save() {
   let store = STATE.with_borrow(|state| Store { items: state.entries.clone() });
   if let Err(err) = storage::set("buttons", &store.to_json()) {
      write(Level::Warn, &format!("hc-chat-buttons-plus: saving: {}", err.name()));
   }
}

fn load() {
   let mut items = Vec::new();
   if let Some(json) = storage::get("buttons")
      && let Some(store) = Store::parse(&json)
   {
      items = store.items;
   }
   STATE.with_borrow_mut(|state| state.entries = items);
}

fn slot_for(place: &str) -> Option<Slot> {
   match place {
      "chatbar" => Some(Slot::ComposerActions),
      "headerbar" | "channeltoolbar" => Some(Slot::HeaderActions),
      _ => None,
   }
}

/// The title bar is where HaloCord put header buttons. A Sunbird without that row has the channel
/// header.
fn attach(slot: Slot, title_bar: bool, node: &Node) -> Result<Mounted, sunbird::plugin::ui::UiError> {
   if title_bar && let Ok(mounted) = mount("title-bar", node) {
      return Ok(mounted);
   }
   mount(slot.name(), node)
}

/// Puts every switched-on button where the location setting says.
fn sync_buttons() {
   let place = text_of(LOCATION, "chatbar");
   STATE.with_borrow_mut(|state| {
      state.mounted.clear();
      let Some(slot) = slot_for(&place) else {
         return;
      };
      let mut made = Vec::new();
      for (index, entry) in state.entries.iter().enumerate() {
         if !entry.enabled {
            continue;
         }
         let look = Component::Button(Button {
            label: entry.label.clone(),
            icon: Some(Icon::Svg(logic::icon_svg(&entry.svg))),
            style: ButtonStyle::Icon,
            active: false,
            disabled: false,
         });
         match Node::create(BUTTONS + index as u32, &look)
            .and_then(|node| attach(slot, place == "headerbar", &node).map(|mounted| (node, mounted)))
         {
            Ok(pair) => made.push(pair),
            Err(err) => write(Level::Info, &format!("hc-chat-buttons-plus: button {} refused: {}", entry.label, err.name())),
         }
      }
      state.mounted = made;
   });
}

fn text(value: String, style: TextStyle) -> Component {
   Component::Text(Text { value, style, color: None })
}

fn stack(gap: Space, align: Align) -> Stack {
   Stack { gap, align, wrap: false }
}

fn entry_card(at: usize, entry: &Entry) -> Result<Node, UiError> {
   let base = FIELDS + at as u32 * 3;
   let card = Node::create(PAGE, &Component::Column(stack(Space::Sm, Align::Stretch)))?;
   let head = Node::create(PAGE, &Component::Row(stack(Space::Sm, Align::Center)))?;
   head.insert(&Node::create(PAGE, &text(format!("Button {}", at + 1), TextStyle::Label))?, None);
   head.insert(
      &Node::create(
         ENABLED + at as u32,
         &Component::Toggle(Toggle { label: "Enabled".to_owned(), on: entry.enabled }),
      )?,
      None,
   );
   head.insert(
      &Node::create(
         DELETE + at as u32,
         &Component::Button(Button {
            label: "Delete".to_owned(),
            icon: None,
            style: ButtonStyle::Danger,
            active: false,
            disabled: false,
         }),
      )?,
      None,
   );
   card.insert(&head, None);
   fn field(card: &Node, tag: u32, hint: &str, initial: &str, multiline: bool) -> Result<(), UiError> {
      card.insert(
         &Node::create(
            tag,
            &Component::Input(Input {
               initial: initial.to_owned(),
               placeholder: hint.to_owned(),
               style: InputStyle::Plain,
               multiline,
            }),
         )?,
         None,
      );
      Ok(())
   }
   card.insert(&Node::create(PAGE, &text("Button label (its tooltip)".to_owned(), TextStyle::Muted))?, None);
   field(&card, base, "Button label/tooltip", &entry.label, false)?;
   card.insert(&Node::create(PAGE, &text("Message to send".to_owned(), TextStyle::Muted))?, None);
   field(&card, base + 1, "Message to send when clicked", &entry.message, true)?;
   card.insert(&Node::create(PAGE, &text("Icon drawing, in a 24 by 24 box. Use currentColor for the fill".to_owned(), TextStyle::Muted))?, None);
   field(&card, base + 2, "<path fill=\"currentColor\" d=\"...\"/>", &entry.svg, true)?;
   Ok(card)
}

fn fill() {
   STATE.with_borrow_mut(|state| {
      let Some(page) = &mut state.page else {
         return;
      };
      for old in page.rows.drain(..) {
         page.list.remove(&old);
      }
      for (at, entry) in state.entries.clone().iter().enumerate() {
         if let Ok(card) = entry_card(at, entry) {
            page.list.insert(&card, None);
            page.rows.push(card);
         }
      }
   });
}

fn open_editor() -> Result<(), UiError> {
   let root = Node::create(PAGE, &Component::Column(stack(Space::Md, Align::Stretch)))?;
   root.insert(&Node::create(PAGE, &text("Each button sends its message in the open chat when pressed. Changes save as you type.".to_owned(), TextStyle::Muted))?, None);
   let list = Node::create(PAGE, &Component::Scroll(Scroll { max_height: None, columns: 1 }))?;
   root.insert(&list, None);
   let controls = Node::create(PAGE, &Component::Row(stack(Space::Sm, Align::Center)))?;
   controls.insert(
      &Node::create(
         ADD,
         &Component::Button(Button {
            label: "Add Button".to_owned(),
            icon: None,
            style: ButtonStyle::Primary,
            active: false,
            disabled: false,
         }),
      )?,
      None,
   );
   controls.insert(
      &Node::create(
         RESET,
         &Component::Button(Button {
            label: "Reset All".to_owned(),
            icon: None,
            style: ButtonStyle::Danger,
            active: false,
            disabled: false,
         }),
      )?,
      None,
   );
   root.insert(&controls, None);
   let page = open_page("Chat Buttons Plus", &root)?;
   STATE.with_borrow_mut(|state| {
      state.page = Some(Page { _page: page, list, rows: Vec::new() });
   });
   fill();
   Ok(())
}

async fn press(at: usize) {
   let entry = STATE.with_borrow(|state| state.entries.get(at).cloned());
   let Some(entry) = entry else {
      return;
   };
   let Some(channel) = current_place().channel else {
      toast("Open a channel first");
      return;
   };
   let request = Write {
      method: WriteMethod::Post,
      path: format!("/channels/{channel}/messages"),
      body: Some(logic::body(&entry.message)),
   };
   if let Err(err) = send(request).await {
      toast(&format!("Could not send ({})", err.name()));
   }
}

struct ChatButtonsPlus;

#[sunbird_sdk::plugin(
   platform: "desktop",
   grants: [discord_write],
   description: "Your own buttons that each send a message you choose",
   version: "0.1.1",
   author: "HaloCord (from TestCord's ChatButtonsPlus)",
)]
impl Plugin for ChatButtonsPlus {
   async fn init() -> Result<(), String> {
      define();
      load();
      sync_buttons();
      Ok(())
   }

   async fn setting_changed(key: String, _value: SettingValue) {
      if key == LOCATION {
         sync_buttons();
      }
   }

   async fn setting_pressed(key: String) {
      if key == OPEN_EDITOR
         && let Err(err) = open_editor()
      {
         toast(&format!("Could not open the buttons page ({})", err.name()));
      }
   }

   async fn ui_event(tag: u32, event: ui_hook::Event, _place: Place) {
      match (tag, event) {
         (at, ui_hook::Event::Press) if at >= BUTTONS => press((at - BUTTONS) as usize).await,
         (ADD, ui_hook::Event::Press) => {
            STATE.with_borrow_mut(|state| {
               state.sequence += 1;
               state.entries.push(Entry {
                  id: format!("{}-{}", now(), state.sequence),
                  label: "New Button".to_owned(),
                  message: "Hello!".to_owned(),
                  svg: DEFAULT_SVG.to_owned(),
                  enabled: true,
               });
            });
            save();
            fill();
            sync_buttons();
         },
         (RESET, ui_hook::Event::Press) => {
            STATE.with_borrow_mut(|state| state.entries.clear());
            save();
            fill();
            sync_buttons();
         },
         (PAGE, ui_hook::Event::Dismissed) => {
            STATE.with_borrow_mut(|state| state.page = None);
         },
         (at, ui_hook::Event::Input(text) | ui_hook::Event::Submit(text)) if (FIELDS..ENABLED).contains(&at) => {
            let index = ((at - FIELDS) / 3) as usize;
            let field = (at - FIELDS) % 3;
            let mut changed = false;
            STATE.with_borrow_mut(|state| {
               if let Some(entry) = state.entries.get_mut(index) {
                  match field {
                     0 => {
                        entry.label = text.trim().to_owned();
                        if entry.label.is_empty() {
                           entry.label = "Button".to_owned();
                        }
                        changed = true;
                     },
                     1 => {
                        entry.message = text;
                        changed = true;
                     },
                     _ => {
                        if logic::valid_svg(&text) {
                           entry.svg = text.trim().to_owned();
                           changed = true;
                        }
                     },
                  }
               }
            });
            if changed {
               save();
               sync_buttons();
            }
         },
         (at, ui_hook::Event::Toggled(on)) if (ENABLED..DELETE).contains(&at) => {
            let index = (at - ENABLED) as usize;
            STATE.with_borrow_mut(|state| {
               if let Some(entry) = state.entries.get_mut(index) {
                  entry.enabled = on;
               }
            });
            save();
            sync_buttons();
         },
         (at, ui_hook::Event::Press) if (DELETE..BUTTONS).contains(&at) => {
            let index = (at - DELETE) as usize;
            STATE.with_borrow_mut(|state| {
               if index < state.entries.len() {
                  state.entries.remove(index);
               }
            });
            save();
            fill();
            sync_buttons();
         },
         _ => {},
      }
   }
}
