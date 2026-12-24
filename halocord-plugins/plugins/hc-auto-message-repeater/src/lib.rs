mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler as ui_hook;
use sunbird::plugin::{
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   host::{
      defer,
      now,
      sleep,
   },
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
      SwitchSpec,
      Value as SettingValue,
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
      current_place,
      mount,
      open_page,
      toast,
   },
};
use sunbird_sdk::Slot;

const LOCATION: &str = "location";
const OPEN_EDITOR: &str = "openEditor";
const VARIABLE: &str = "variableDelayEnabled";
const RANDOM_WORDS: &str = "randomWordsEnabled";
const WORD_LIST: &str = "wordList";

const BUTTON: u32 = 1;
const TICK: u32 = 2;
const PAGE: u32 = 10;
const ADD: u32 = 20;
const RESET: u32 = 21;
const START: u32 = 22;
/// Pairs of (message, delay) inputs per entry, by the entry's place in the list.
const FIELDS: u32 = 1000;
/// Delete buttons, one per entry place.
const DELETE: u32 = 5000;

const DEFAULT_WORDS: &str = "the and or but if while at by for with from into during including until against among throughout despite towards upon concerning of to in for on with at by from into during including until against among throughout despite towards upon concerning also however therefore moreover besides meanwhile otherwise nevertheless thus hence accordingly regardless although though even though because since unless until while where whereas wherever whether if provided that assuming that in order to so as to about above across after against along among around at before behind below beneath beside between beyond by down during except for from in inside into like near of off on onto out over past since through throughout to toward under underneath until up upon with within without agree allow announce appear argue arrange ask assert assume attend avoid believe bind blow break build buy call care carry catch cause change check claim clean clear climb close collect come compare complain confirm connect consider consist contain continue contribute control cook count cover create cross cry cut damage dance decide declare define deliver describe desire destroy determine develop die disagree discover discuss distinguish do draw drink drive eat enjoy enter establish estimate evaluate exist expect explain express fall feed feel fight fill find finish fly fold forget forgive freeze get give go grow guess hang happen have hear help hide hit hold hope hunt hurry identify imagine imply include indicate inform injure insist intend interrupt introduce invest invite join jump keep kick kill know lack laugh lead learn leave lend let lie like listen live look lose love make manage mark match mean meet miss move name need notice offer open order own pass pay pick place plan play point prefer prepare present press produce promise protect prove pull push put raise reach read receive recognize record refer refuse relax release remain remember remove repair repeat replace reply report represent request require respect respond rest return reveal ring rise roll run rush save say see sell send separate serve shake share shine shoot show shut sing sit sleep slide smile speak stand start stay step stop study succeed suffer suggest supply support suppose survive suspect take talk teach tell think throw touch trade train travel treat trust try turn understand use visit wait walk want warn wash watch wear win wish wonder work worry write write";

#[derive(Clone, sunbird_sdk::FromJson, sunbird_sdk::ToJson)]
struct Entry {
   id:      String,
   message: String,
   delay:   String,
}

#[derive(Clone, sunbird_sdk::FromJson, sunbird_sdk::ToJson)]
struct Store {
   items: Vec<Entry>,
}

struct Page {
   _page:  Mounted,
   list:   Node,
   rows:   Vec<Node>,
   start:  Node,
}

#[derive(Default)]
struct State {
   entries:        Vec<Entry>,
   _button:        Option<(Node, Mounted)>,
   page:           Option<Page>,
   running:        bool,
   generation:     u64,
   due:            Vec<(String, u64)>,
   sequence:       usize,
   random_state:   u64,
   since_random:   u32,
   random_target:  u32,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn switch(key: &str, default: bool) -> bool {
   match settings::get(key) {
      SettingValue::Switch(on) => on,
      _ => default,
   }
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
   let toggle = |key: &str, title: &str, description: &str, default: bool| Spec {
      key: key.to_owned(),
      title: title.to_owned(),
      description: Some(description.to_owned()),
      kind: Kind::Switch(SwitchSpec { default, holds: None }),
   };
   settings::define(&[
      Spec {
         key: LOCATION.to_owned(),
         title: "Where the button goes".to_owned(),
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
         title: "Manage messages".to_owned(),
         description: Some("Open the page that edits the messages to repeat".to_owned()),
         kind: Kind::Button(None),
      },
      toggle(
         VARIABLE,
         "Wobble the delays",
         "Add a random 25 ms either way to each wait, like the original",
         true,
      ),
      toggle(
         RANDOM_WORDS,
         "Add filler sentences",
         "Send a random sentence as its own message every 1 to 5 repeats",
         false,
      ),
      Spec {
         key: WORD_LIST.to_owned(),
         title: "Filler words".to_owned(),
         description: Some("Words split by spaces that filler sentences are built from".to_owned()),
         kind: Kind::Text(DEFAULT_WORDS.to_owned()),
      },
   ]);
}

fn save() {
   let store = STATE.with_borrow(|state| Store { items: state.entries.clone() });
   if let Err(err) = sunbird::plugin::storage::set("entries", &store.to_json()) {
      write(Level::Warn, &format!("hc-auto-message-repeater: saving: {}", err.name()));
   }
}

fn load() {
   let mut items = Vec::new();
   if let Some(json) = sunbird::plugin::storage::get("entries")
      && let Some(store) = Store::parse(&json)
   {
      items = store.items;
   }
   STATE.with_borrow_mut(|state| state.entries = items);
}

const ICON_PLAY: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor"><path d="M8 5v14l11-7z"/></svg>"#;
const ICON_STOP: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor"><path d="M6 6h12v12H6z"/></svg>"#;

fn look(running: bool) -> Component {
   Component::Button(Button {
      label: if running {
         "Stop Auto Repeating".to_owned()
      } else {
         "Start Auto Repeating".to_owned()
      },
      icon: Some(if matches!(text_of(LOCATION, "chatbar").as_str(), "headerbar" | "channeltoolbar") {
         // The header bar draws only Discord's own icons.
         sunbird::plugin::types::Icon::Mana(if running { "Stop" } else { "Play" }.to_owned())
      } else {
         sunbird::plugin::types::Icon::Svg(if running { ICON_STOP } else { ICON_PLAY }.to_owned())
      }),
      style: ButtonStyle::Icon,
      active: running,
      disabled: false,
   })
}

/// The title bar is where HaloCord put header buttons. A Sunbird without that row has the channel
/// header.
fn attach(slot: Slot, title_bar: bool, node: &Node) -> Result<Mounted, sunbird::plugin::ui::UiError> {
   if title_bar && let Ok(mounted) = mount("title-bar", node) {
      return Ok(mounted);
   }
   mount(slot.name(), node)
}

fn sync_button() {
   let place = text_of(LOCATION, "chatbar");
   STATE.with_borrow_mut(|state| {
      state._button = None;
      let slot = match place.as_str() {
         "chatbar" => Slot::ComposerActions,
         "headerbar" | "channeltoolbar" => Slot::HeaderActions,
         _ => return,
      };
      let made = Node::create(BUTTON, &look(state.running))
         .map_err(|err| err.name().to_owned())
         .and_then(|node| attach(slot, place == "headerbar", &node).map(|mounted| (node, mounted)).map_err(|err| err.name().to_owned()));
      match made {
         Ok(button) => state._button = Some(button),
         Err(err) => write(Level::Info, &format!("hc-auto-message-repeater: no button: {err}")),
      }
   });
}

fn refresh_buttons() {
   let running = STATE.with_borrow(|state| state.running);
   STATE.with_borrow(|state| {
      if let Some((node, _)) = &state._button {
         let _ = node.update(&look(running));
      }
      if let Some(page) = &state.page {
         let _ = page.start.update(&look(running));
      }
   });
}

fn text(value: String, style: TextStyle) -> Component {
   Component::Text(Text { value, style, color: None })
}

fn stack(gap: Space, align: Align) -> Stack {
   Stack { gap, align, wrap: false }
}

fn entry_row(at: usize, entry: &Entry) -> Result<Node, UiError> {
   let base = FIELDS + at as u32 * 2;
   let card = Node::create(PAGE, &Component::Column(stack(Space::Sm, Align::Stretch)))?;
   let head = Node::create(PAGE, &Component::Row(stack(Space::Sm, Align::Center)))?;
   head.insert(&Node::create(PAGE, &text(format!("Message {}", at + 1), TextStyle::Label))?, None);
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
   card.insert(&Node::create(PAGE, &text("Message to send".to_owned(), TextStyle::Muted))?, None);
   card.insert(
      &Node::create(
         base,
         &Component::Input(Input {
            initial: entry.message.clone(),
            placeholder: "Enter message or command".to_owned(),
            style: InputStyle::Plain,
            multiline: false,
         }),
      )?,
      None,
   );
   card.insert(&Node::create(PAGE, &text("Delay, like 1s, 5m or 250ms".to_owned(), TextStyle::Muted))?, None);
   card.insert(
      &Node::create(
         base + 1,
         &Component::Input(Input {
            initial: entry.delay.clone(),
            placeholder: "1s".to_owned(),
            style: InputStyle::Plain,
            multiline: false,
         }),
      )?,
      None,
   );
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
         if let Ok(row) = entry_row(at, entry) {
            page.list.insert(&row, None);
            page.rows.push(row);
         }
      }
   });
}

fn open_editor() -> Result<(), UiError> {
   let root = Node::create(PAGE, &Component::Column(stack(Space::Md, Align::Stretch)))?;
   root.insert(&Node::create(PAGE, &text("Messages to repeat, each with its own delay. Changes save as you type.".to_owned(), TextStyle::Muted))?, None);
   let list = Node::create(PAGE, &Component::Scroll(Scroll { max_height: None, columns: 1 }))?;
   root.insert(&list, None);
   let controls = Node::create(PAGE, &Component::Row(stack(Space::Sm, Align::Center)))?;
   let start = Node::create(START, &look(STATE.with_borrow(|state| state.running)))?;
   controls.insert(&start, None);
   controls.insert(
      &Node::create(
         ADD,
         &Component::Button(Button {
            label: "Add Message".to_owned(),
            icon: None,
            style: ButtonStyle::Secondary,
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
   let page = open_page("Auto Message Repeater", &root)?;
   STATE.with_borrow_mut(|state| {
      state.page = Some(Page { _page: page, list, rows: Vec::new(), start });
   });
   fill();
   Ok(())
}

async fn post(text: &str) -> bool {
   let Some(channel) = current_place().channel else {
      return false;
   };
   let request = Write {
      method: WriteMethod::Post,
      path: format!("/channels/{channel}/messages"),
      body: Some(logic::body(text)),
   };
   match send(request).await {
      Ok(response) if (200..300).contains(&response.status) => true,
      Ok(response) => {
         write(Level::Warn, &format!("hc-auto-message-repeater: Discord refused a repeat ({})", response.status));
         false
      },
      Err(err) => {
         write(Level::Warn, &format!("hc-auto-message-repeater: repeat failed: {}", err.name()));
         false
      },
   }
}

async fn send_entry(entry: &Entry) {
   if !post(&entry.message).await {
      return;
   }
   if !switch(RANDOM_WORDS, false) {
      return;
   }
   let due_filler = STATE.with_borrow_mut(|state| {
      state.since_random += 1;
      if state.random_target == 0 {
         state.random_target = 1 + (logic::next_random(&mut state.random_state) % 5) as u32;
      }
      state.since_random >= state.random_target
   });
   if due_filler {
      sleep(500).await;
      let sentence = {
         let words = text_of(WORD_LIST, DEFAULT_WORDS);
         STATE.with_borrow_mut(|state| logic::random_sentence(&words, &mut state.random_state))
      };
      let _ = post(&sentence).await;
      STATE.with_borrow_mut(|state| {
         state.since_random = 0;
         state.random_target = 1 + (logic::next_random(&mut state.random_state) % 5) as u32;
      });
   }
}

fn entry_delay(entry_id: &str) -> u64 {
   let delay_text = STATE.with_borrow(|state| {
      state
         .entries
         .iter()
         .find(|entry| entry.id == entry_id)
         .map(|entry| entry.delay.clone())
         .unwrap_or_else(|| "1s".to_owned())
   });
   let parsed = logic::parse_delay(&delay_text);
   STATE.with_borrow_mut(|state| logic::next_delay(parsed, switch(VARIABLE, true), &mut state.random_state))
}

fn alive(generation: u64) -> bool {
   STATE.with_borrow(|state| state.running && state.generation == generation)
}

async fn ticker(generation: u64) {
   let entries = STATE.with_borrow(|state| state.entries.clone());
   for (at, entry) in entries.iter().enumerate() {
      if at > 0 {
         sleep(100).await;
      }
      if !alive(generation) {
         return;
      }
      send_entry(entry).await;
      let delay = entry_delay(&entry.id);
      STATE.with_borrow_mut(|state| {
         if let Some(slot) = state.due.iter_mut().find(|(id, _)| id == &entry.id) {
            slot.1 = now() + delay;
         }
      });
   }
   loop {
      if !alive(generation) {
         return;
      }
      let next = STATE.with_borrow(|state| state.due.iter().map(|(_, at)| *at).min());
      let Some(next) = next else {
         return;
      };
      let wait = next.saturating_sub(now()).min(3_600_000);
      sleep(wait as u32).await;
      if !alive(generation) {
         return;
      }
      let firing: Vec<Entry> = {
         let at = now();
         let ids: Vec<String> = STATE.with_borrow_mut(|state| {
            let mut ids = Vec::new();
            for (id, due) in state.due.iter_mut() {
               if *due <= at {
                  ids.push(id.clone());
                  *due = u64::MAX;
               }
            }
            ids
         });
         let all = STATE.with_borrow(|state| state.entries.clone());
         all.into_iter().filter(|entry| ids.contains(&entry.id)).collect()
      };
      for entry in &firing {
         if !alive(generation) {
            return;
         }
         send_entry(entry).await;
         let delay = entry_delay(&entry.id);
         STATE.with_borrow_mut(|state| {
            if let Some(slot) = state.due.iter_mut().find(|(id, _)| *id == entry.id) {
               slot.1 = now() + delay;
            }
         });
      }
   }
}

fn toggle_start() {
   let running = STATE.with_borrow(|state| state.running);
   if running {
      STATE.with_borrow_mut(|state| {
         state.running = false;
         state.generation += 1;
         state.due.clear();
         state.since_random = 0;
      });
      refresh_buttons();
      toast("Auto repeating stopped");
      return;
   }
   let entries = STATE.with_borrow(|state| state.entries.clone());
   if entries.is_empty() {
      toast("Add a message first with Manage messages in this plugin's settings");
      return;
   }
   if current_place().channel.is_none() {
      toast("Open a channel first");
      return;
   }
   let generation = STATE.with_borrow_mut(|state| {
      state.running = true;
      state.generation += 1;
      state.sequence += 1;
      if state.random_state == 0 {
         state.random_state = now() ^ 0xA570_2024;
      }
      state.since_random = 0;
      state.random_target = 1 + (logic::next_random(&mut state.random_state) % 5) as u32;
      state.due = state.entries.iter().map(|entry| (entry.id.clone(), 0)).collect();
      state.generation
   });
   refresh_buttons();
   toast("Auto repeating started in this channel");
   defer(TICK, generation);
}

struct AutoMessageRepeater;

#[sunbird_sdk::plugin(
   platform: "desktop",
   grants: [discord_write],
   description: "Repeats your messages in the open channel on a timer, with filler sentences",
   version: "0.1.2",
   author: "HaloCord (from TestCord's AutoMessageRepeater)",
   enabled: false,
)]
impl Plugin for AutoMessageRepeater {
   async fn init() -> Result<(), String> {
      define();
      load();
      sync_button();
      Ok(())
   }

   async fn setting_changed(key: String, _value: SettingValue) {
      if key == LOCATION {
         sync_button();
      }
   }

   async fn setting_pressed(key: String) {
      if key == OPEN_EDITOR
         && let Err(err) = open_editor()
      {
         toast(&format!("Could not open the repeater page ({})", err.name()));
      }
   }

   async fn deferred(tag: u32, id: u64) {
      if tag == TICK {
         ticker(id).await;
      }
   }

   async fn ui_event(tag: u32, event: ui_hook::Event, _place: Place) {
      match (tag, event) {
         (BUTTON, ui_hook::Event::Press) => toggle_start(),
         (START, ui_hook::Event::Press) => toggle_start(),
         (ADD, ui_hook::Event::Press) => {
            STATE.with_borrow_mut(|state| {
               state.sequence += 1;
               state.entries.push(Entry {
                  id: format!("{}-{}", now(), state.sequence),
                  message: "Hello!".to_owned(),
                  delay: "1s".to_owned(),
               });
            });
            save();
            fill();
         },
         (RESET, ui_hook::Event::Press) => {
            STATE.with_borrow_mut(|state| state.entries.clear());
            save();
            fill();
         },
         (PAGE, ui_hook::Event::Dismissed) => {
            STATE.with_borrow_mut(|state| state.page = None);
         },
         (at, ui_hook::Event::Input(text) | ui_hook::Event::Submit(text)) if (FIELDS..DELETE).contains(&at) => {
            let index = ((at - FIELDS) / 2) as usize;
            let is_delay = (at - FIELDS) % 2 == 1;
            STATE.with_borrow_mut(|state| {
               if let Some(entry) = state.entries.get_mut(index) {
                  if is_delay {
                     entry.delay = text;
                  } else {
                     entry.message = text;
                  }
               }
            });
            save();
         },
         (at, ui_hook::Event::Press) if at >= DELETE => {
            let index = (at - DELETE) as usize;
            STATE.with_borrow_mut(|state| {
               if index < state.entries.len() {
                  state.entries.remove(index);
               }
            });
            save();
            fill();
         },
         _ => {},
      }
   }
}
