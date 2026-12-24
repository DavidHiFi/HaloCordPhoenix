mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler::Event;
use logic::Bookmark;
use sunbird::plugin::{
   commands::{
      Argument,
      Command,
      Outcome,
      declare,
   },
   entities::Message,
   host::now,
   json::Value,
   storage,
   types::Place,
   ui::{
      Action,
      Align,
      Button,
      ButtonStyle,
      Choice,
      Component,
      Dialog,
      DialogSize,
      MessageAction,
      Mounted,
      Node,
      Scroll,
      Shortcut,
      Space,
      Stack,
      Text,
      TextStyle,
      UiError,
      add_message_action,
      add_shortcut,
      choose,
      copy,
      open_dialog,
      open_url,
      toast,
   },
};

#[derive(Clone, Copy, sunbird_sdk::Choice)]
enum OpenWith {
   #[choice(value = "app", label = "Discord")]
   App,
   #[choice(value = "browser", label = "Your browser")]
   Browser,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "shortcut",
      title = "Open bookmarks shortcut",
      description = "Keys that open the list, like Ctrl+Shift+B. Empty turns it off",
      default = "Ctrl+Shift+B"
   )]
   shortcut: String,
   #[setting(
      key = "previewLength",
      title = "Preview length",
      description = "How many letters of each message the list shows, 20 to 500",
      default = 120.0
   )]
   preview:  f64,
   #[setting(
      key = "maxBookmarks",
      title = "Most bookmarks kept",
      description = "The oldest go once the list is this long, 10 to 5000",
      default = 1000.0
   )]
   cap:      f64,
   #[setting(
      key = "openWith",
      title = "Open messages in",
      description = "Where Open takes you",
      default = OpenWith::App
   )]
   open:     OpenWith,
   #[setting(
      key = "listHeight",
      title = "List height",
      description = "The tallest the list grows before it scrolls, in pixels",
      default = 480.0
   )]
   height:   f64,
   #[setting(
      key = "confirmClear",
      title = "Ask before clearing",
      description = "Ask before Clear all empties the list",
      default = true
   )]
   confirm:  bool,
}

const KEY: &str = "bookmarks";
const SAVE: u32 = 0;
const UNSAVE: u32 = 1;
const ROOT: u32 = 2;
const CLOSE: u32 = 3;
const CLEAR: u32 = 4;
const KEYS: u32 = 5;
/// Row buttons are tagged from here: three per bookmark, open, copy link and remove.
const ROW: u32 = 1000;

#[derive(Default)]
struct State {
   rows:     Vec<Action>,
   command:  Option<Command>,
   shortcut: Option<Mounted>,
   dialog:   Option<Mounted>,
   shown:    Vec<Bookmark>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

fn load() -> Vec<Bookmark> {
   let Some(list) = storage::get(KEY).and_then(|text| Value::parse(&text)) else {
      return Vec::new();
   };
   let number = |mark: &Value, key: &str| mark.get(key)?.text()?.parse::<u64>().ok();
   list
      .items()
      .iter()
      .filter_map(|mark| {
         Some(Bookmark {
            id:      number(mark, "id")?,
            channel: number(mark, "channel")?,
            guild:   number(mark, "guild"),
            author:  mark.get("author").and_then(|inner| inner.text()).unwrap_or_default(),
            preview: mark.get("preview").and_then(|inner| inner.text()).unwrap_or_default(),
            saved:   mark.get("saved").and_then(|inner| inner.unsigned()).unwrap_or(0),
         })
      })
      .collect()
}

fn store(list: &[Bookmark]) {
   if storage::set(KEY, &logic::save(list)).is_err() {
      toast("Bookmarks: could not save the list");
   }
}

fn row(label: &str, conditional: bool, danger: bool) -> MessageAction {
   MessageAction {
      row: Choice {
         label: label.to_owned(),
         icon: None,
         danger,
      },
      priority: 0,
      conditional,
      children: Vec::new(),
   }
}

fn shortcut(options: &Options) -> Option<Mounted> {
   let keys = parse_keys(&options.shortcut)?;
   add_shortcut(KEYS, &keys).ok()
}

fn parse_keys(text: &str) -> Option<Shortcut> {
   let mut keys = Shortcut {
      key:   String::new(),
      ctrl:  false,
      shift: false,
      alt:   false,
   };
   for part in text.split('+').map(str::trim).filter(|part| !part.is_empty()) {
      match part.to_ascii_lowercase().as_str() {
         "ctrl" | "control" | "cmd" | "command" => keys.ctrl = true,
         "shift" => keys.shift = true,
         "alt" | "option" => keys.alt = true,
         _ if keys.key.is_empty() => keys.key = part.to_ascii_uppercase(),
         _ => return None,
      }
   }
   (!keys.key.is_empty() && (keys.ctrl || keys.alt)).then_some(keys)
}

fn stack(gap: Space, align: Align) -> Stack {
   Stack {
      gap,
      align,
      wrap: false,
   }
}

fn text(value: String, style: TextStyle) -> Component {
   Component::Text(Text {
      value,
      style,
      color: None,
   })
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

fn build(list: &[Bookmark], options: &Options) -> Result<(Node, Node), UiError> {
   let root = Node::create(ROOT, &Component::Column(stack(Space::Sm, Align::Stretch)))?;
   if list.is_empty() {
      root.insert(
         &Node::create(ROOT, &text("No bookmarks yet. Use Bookmark on a message's menu.".to_owned(), TextStyle::Muted))?,
         None,
      );
   } else {
      let scroll = Node::create(ROOT, &Component::Scroll(Scroll {
         max_height: Some(options.height.clamp(160.0, 2000.0) as u32),
         columns:    1,
      }))?;
      let limit = options.preview.clamp(20.0, 500.0) as usize;
      for (at, mark) in list.iter().enumerate() {
         let card = Node::create(ROOT, &Component::Column(stack(Space::Xs, Align::Stretch)))?;
         let who = if mark.author.is_empty() { "Someone".to_owned() } else { mark.author.clone() };
         card.insert(&Node::create(ROOT, &text(who, TextStyle::Muted))?, None);
         let body = if mark.preview.is_empty() { "(no text)".to_owned() } else { logic::preview(&mark.preview, limit) };
         card.insert(&Node::create(ROOT, &text(body, TextStyle::Body))?, None);
         let buttons = Node::create(ROOT, &Component::Row(stack(Space::Xs, Align::Start)))?;
         let base = ROW + 3 * at as u32;
         buttons.insert(&button(base, "Open", ButtonStyle::Secondary)?, None);
         buttons.insert(&button(base + 1, "Copy link", ButtonStyle::Ghost)?, None);
         buttons.insert(&button(base + 2, "Remove", ButtonStyle::Ghost)?, None);
         card.insert(&buttons, None);
         scroll.insert(&card, None);
         scroll.insert(&Node::create(ROOT, &Component::Divider)?, None);
      }
      root.insert(&scroll, None);
   }
   let footer = Node::create(ROOT, &Component::Row(stack(Space::Sm, Align::End)))?;
   if !list.is_empty() {
      footer.insert(&button(CLEAR, "Clear all", ButtonStyle::Danger)?, None);
   }
   footer.insert(&button(CLOSE, "Close", ButtonStyle::Primary)?, None);
   Ok((root, footer))
}

fn show() {
   let list = load();
   let options = Options::load();
   STATE.with_borrow_mut(|state| state.dialog = None);
   let opened = build(&list, &options).and_then(|(root, footer)| {
      open_dialog(
         &Dialog {
            title:    "Bookmarks".to_owned(),
            subtitle: Some(format!("{} saved", list.len())),
            size:     DialogSize::Medium,
         },
         &root,
         Some(&footer),
      )
   });
   match opened {
      Ok(dialog) => STATE.with_borrow_mut(|state| {
         state.dialog = Some(dialog);
         state.shown = list;
      }),
      Err(err) => toast(&format!("Bookmarks: could not open the list ({})", err.name())),
   }
}

fn close() {
   STATE.with_borrow_mut(|state| {
      state.dialog = None;
      state.shown.clear();
   });
}

fn saved(id: u64) -> bool {
   load().iter().any(|mark| mark.id == id)
}

struct Bookmarks;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [],
   description: "Privately bookmark messages, past Discord's 50-pin limit, then open them again from /bookmarks or a shortcut",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for Bookmarks {
   async fn init() -> Result<(), String> {
      let mut rows = Vec::new();
      for (tag, label, danger) in [(SAVE, "Bookmark", false), (UNSAVE, "Remove Bookmark", true)] {
         rows.push(add_message_action(tag, &row(label, true, danger)).map_err(|err| format!("{label}: {}", err.name()))?);
      }
      let command = declare(0, "bookmarks", "Open your saved bookmarks", None, &[])
         .map_err(|err| format!("/bookmarks: {err:?}"))?;
      let keys = shortcut(&Options::load());
      STATE.with_borrow_mut(|state| {
         state.rows = rows;
         state.command = Some(command);
         state.shortcut = keys;
      });
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      if matches!(key, OptionsKey::Shortcut) {
         STATE.with_borrow_mut(|state| state.shortcut = None);
         let keys = shortcut(&settings);
         STATE.with_borrow_mut(|state| state.shortcut = keys);
      }
   }

   async fn command_with(_tag: u32, _arguments: Vec<Argument>, _place: Place) -> Outcome {
      show();
      Outcome::None
   }

   fn action_visible(tag: u32, message: &Message) -> bool {
      let Some(id) = message.id() else {
         return false;
      };
      (tag == SAVE) != saved(id)
   }

   async fn message_action(tag: u32, _child: Option<u32>, message: &Message) {
      let (Some(id), Some(channel)) = (message.id(), message.channel()) else {
         toast("Bookmarks: this message has no id yet");
         return;
      };
      let options = Options::load();
      let mut list = load();
      if tag == UNSAVE {
         logic::remove(&mut list, id);
         store(&list);
         toast("Bookmark removed");
         return;
      }
      let mark = Bookmark {
         id,
         channel,
         guild: message.guild(),
         author: message.author().and_then(|author| author.username()).unwrap_or_default(),
         preview: logic::preview(&message.content().unwrap_or_default(), 500),
         saved: now(),
      };
      logic::add(&mut list, mark, options.cap.clamp(10.0, 5000.0) as usize);
      store(&list);
      toast("Bookmarked");
   }

   async fn ui_event(tag: u32, event: Event, _place: Place) {
      match (tag, event) {
         (KEYS, Event::Press) => show(),
         (ROOT, Event::Dismissed) | (CLOSE, Event::Press) => close(),
         (CLEAR, Event::Press) => {
            if Options::load().confirm {
               let yes = Choice {
                  label: "Clear all".to_owned(),
                  icon: None,
                  danger: true,
               };
               let picked = choose(Some("Clear every bookmark?".to_owned()), Some("This can't be undone.".to_owned()), vec![yes]).await;
               if picked != Some(0) {
                  return;
               }
            }
            store(&[]);
            close();
            toast("Bookmarks cleared");
         },
         (at, Event::Press) if at >= ROW => {
            let index = ((at - ROW) / 3) as usize;
            let Some(mark) = STATE.with_borrow(|state| state.shown.get(index).cloned()) else {
               return;
            };
            match (at - ROW) % 3 {
               0 => {
                  let app = matches!(Options::load().open, OpenWith::App);
                  if open_url(&logic::link(&mark, app)).is_err() {
                     copy(&logic::link(&mark, false));
                     toast("Could not open it, so the link is copied");
                  } else {
                     close();
                  }
               },
               1 => {
                  copy(&logic::link(&mark, false));
                  toast("Link copied");
               },
               _ => {
                  let mut list = load();
                  logic::remove(&mut list, mark.id);
                  store(&list);
                  show();
               },
            }
         },
         _ => {},
      }
   }
}
