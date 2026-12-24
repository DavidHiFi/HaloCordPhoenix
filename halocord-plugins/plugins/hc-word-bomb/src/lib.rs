mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler::Event;
use logic::{
   ALPHABET,
   Mode,
   Rules,
};
use sunbird::plugin::{
   http::{
      Method,
      Request,
      fetch,
   },
   json::Value as Json,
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
      Space,
      Stack,
      Text,
      TextStyle,
      UiError,
      copy,
      mount,
      open_page,
      toast,
   },
};
use sunbird_sdk::Slot;

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Language {
   #[choice(value = "en", label = "English (Datamuse)")]
   English,
   #[choice(value = "fr", label = "French (open word lists)")]
   French,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum PlayMode {
   #[choice(value = "normal", label = "Normal")]
   Normal,
   #[choice(value = "pro", label = "Pro: long words")]
   Pro,
   #[choice(value = "noob", label = "Noob: short words")]
   Noob,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "language",
      title = "Language",
      description = "Where the words come from",
      default = Language::English
   )]
   language:    Language,
   #[setting(
      key = "playMode",
      title = "Word length",
      description = "Normal, long words only, or short words only",
      default = PlayMode::Normal
   )]
   mode:        PlayMode,
   #[setting(
      key = "noSpace",
      title = "Single words only",
      description = "Leave out words with a space or a hyphen",
      default = true
   )]
   no_space:    bool,
   #[setting(
      key = "suggestions",
      title = "Words shown",
      description = "How many words to offer for each syllable, 1 to 10",
      default = 5.0
   )]
   suggestions: f64,
   #[setting(
      key = "copyOnPick",
      title = "Copy the word you pick",
      description = "Put the picked word on the clipboard, ready to paste into the game",
      default = true
   )]
   copy:        bool,
   #[setting(
      key = "showIcon",
      title = "Button in the title bar",
      description = "Show a Word Bomb button at the top right, beside the window buttons",
      default = true
   )]
   icon:        bool,
}

const BUTTON: u32 = 0;
const ROOT: u32 = 1;
const SYLLABLE: u32 = 2;
const NOT_ACCEPTED: u32 = 3;
const RESET: u32 = 4;
const QUIET: u32 = 5;
const PICK: u32 = 100;
const FRENCH_LISTS: [&str; 2] = [
   "https://raw.githubusercontent.com/words/an-array-of-french-words/master/index.json",
   "https://raw.githubusercontent.com/nightcordoff/dicofr/refs/heads/main/dico.txt",
];

struct Page {
   _mounted: Mounted,
   status:   Node,
   picks:    Node,
   shown:    Vec<Node>,
}

struct State {
   button:   Option<Mounted>,
   page:     Option<Page>,
   syllable: String,
   words:    Vec<String>,
   french:   Vec<String>,
   missing:  String,
   bad:      Vec<String>,
   /// The words played, with the letters that were missing before each.
   history:  Vec<(String, String)>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State {
      button:   None,
      page:     None,
      syllable: String::new(),
      words:    Vec::new(),
      french:   Vec::new(),
      missing:  ALPHABET.to_owned(),
      bad:      Vec::new(),
      history:  Vec::new(),
   });
}

fn text(value: String, style: TextStyle) -> Component {
   Component::Text(Text { value, style, color: None })
}

fn button(label: &str, style: ButtonStyle) -> Component {
   Component::Button(Button {
      label: label.to_owned(),
      icon: None,
      style,
      active: false,
      disabled: false,
   })
}

fn stack(column: bool) -> Component {
   let stack = Stack { gap: Space::Sm, align: Align::Stretch, wrap: !column };
   if column { Component::Column(stack) } else { Component::Row(stack) }
}

fn sync_button(options: &Options) {
   STATE.with_borrow_mut(|state| state.button = None);
   if !options.icon {
      return;
   }
   let look = Component::Button(Button {
      label:    "Word Bomb".to_owned(),
      icon:     Some(Icon::Mana("Trophy".to_owned())),
      style:    ButtonStyle::Icon,
      active:   false,
      disabled: false,
   });
   match Node::create(BUTTON, &look).and_then(|node| mount("title-bar", &node).or_else(|_| mount(Slot::HeaderActions.name(), &node))) {
      Ok(mounted) => STATE.with_borrow_mut(|state| state.button = Some(mounted)),
      Err(err) => toast(&format!("Word Bomb has no button: {}", err.name())),
   }
}

fn status_line(state: &State, note: &str) -> String {
   let missing = if state.missing.len() == ALPHABET.len() {
      "all 26".to_owned()
   } else {
      state.missing.to_uppercase()
   };
   format!("{note}\nLetters still to use: {missing}")
}

fn set_status(note: &str) {
   STATE.with_borrow(|state| {
      if let Some(page) = &state.page {
         let _ = page.status.update(&text(status_line(state, note), TextStyle::Muted));
      }
   });
}

fn open() -> Result<(), UiError> {
   let root = Node::create(ROOT, &stack(true))?;
   let hint = "Type the syllable the game shows and press Enter. Pick the word you play, so the \
               alphabet tracker knows which letters are left.";
   root.insert(&Node::create(QUIET, &text(hint.to_owned(), TextStyle::Muted))?, None);
   let input = Input {
      initial:     String::new(),
      placeholder: "Syllable, like ti".to_owned(),
      style:       InputStyle::Search,
      multiline:   false,
   };
   root.insert(&Node::create(SYLLABLE, &Component::Input(input))?, None);
   let picks = Node::create(QUIET, &stack(false))?;
   root.insert(&picks, None);
   let status = STATE.with_borrow(|state| status_line(state, "Ready"));
   let status = Node::create(QUIET, &text(status, TextStyle::Muted))?;
   root.insert(&status, None);
   let actions = Node::create(QUIET, &stack(false))?;
   let reroll = button("Not accepted", ButtonStyle::Secondary);
   actions.insert(&Node::create(NOT_ACCEPTED, &reroll)?, None);
   actions.insert(&Node::create(RESET, &button("Reset alphabet", ButtonStyle::Ghost))?, None);
   root.insert(&actions, None);
   let mounted = open_page("Word Bomb", &root)?;
   STATE.with_borrow_mut(|state| {
      state.page = Some(Page { _mounted: mounted, status, picks, shown: Vec::new() });
   });
   Ok(())
}

async fn fetch_text(url: &str) -> Option<String> {
   let request = Request { method: Method::Get, url: url.to_owned(), headers: vec![], body: None };
   let response = fetch(request).await.ok()?;
   (response.status == 200).then(|| String::from_utf8_lossy(&response.body).into_owned())
}

async fn english(syllable: &str) -> Vec<String> {
   let Some(body) = fetch_text(&logic::datamuse_url(syllable)).await else {
      return Vec::new();
   };
   let found = Json::parse(&body)
      .map(|json| json.items())
      .unwrap_or_default()
      .into_iter()
      .filter_map(|entry| entry.get("word")?.text());
   let mut words = Vec::new();
   logic::clean(found, &mut words);
   words
}

async fn french() -> Vec<String> {
   let cached = STATE.with_borrow(|state| state.french.clone());
   if !cached.is_empty() {
      return cached;
   }
   set_status("Loading the French word lists");
   let mut words = Vec::new();
   for url in FRENCH_LISTS {
      let Some(body) = fetch_text(url).await else {
         continue;
      };
      if let Some(json) = Json::parse(&body).filter(|_| url.ends_with(".json")) {
         logic::clean(json.items().into_iter().filter_map(|word| word.text()), &mut words);
      } else {
         logic::clean(body.lines().map(str::to_owned), &mut words);
      }
   }
   STATE.with_borrow_mut(|state| state.french = words.clone());
   words
}

fn show_picks(found: &[String]) -> Result<(), UiError> {
   STATE.with_borrow_mut(|state| -> Result<(), UiError> {
      let Some(page) = &mut state.page else {
         return Ok(());
      };
      for old in page.shown.drain(..) {
         page.picks.remove(&old);
      }
      for (index, word) in (0_u32..).zip(found) {
         let style = if index == 0 { ButtonStyle::Primary } else { ButtonStyle::Pill };
         let node = Node::create(PICK + index, &button(word, style))?;
         page.picks.insert(&node, None);
         page.shown.push(node);
      }
      Ok(())
   })
}

async fn search() {
   let options = Options::load();
   let syllable = STATE.with_borrow(|state| state.syllable.trim().to_lowercase());
   if syllable.is_empty() {
      return;
   }
   let words = match options.language {
      Language::English => english(&syllable).await,
      Language::French => french().await,
   };
   let count = options.suggestions.clamp(1.0, 10.0) as usize;
   let mode = match options.mode {
      PlayMode::Normal => Mode::Normal,
      PlayMode::Pro => Mode::Pro,
      PlayMode::Noob => Mode::Noob,
   };
   let found = STATE.with_borrow_mut(|state| {
      let rules =
         Rules { mode, no_space: options.no_space, bad: &state.bad, missing: &state.missing };
      let found = logic::pick(&words, &syllable, &rules, count);
      state.words = found.clone();
      found
   });
   if let Err(err) = show_picks(&found) {
      toast(&format!("Word Bomb could not show the words: {}", err.name()));
   }
   set_status(if found.is_empty() { "No words found" } else { "Pick the word you play" });
}

fn play(index: usize) {
   let Some(word) = STATE.with_borrow(|state| state.words.get(index).cloned()) else {
      return;
   };
   if Options::load().copy {
      copy(&word);
   }
   STATE.with_borrow_mut(|state| {
      state.history.push((word.clone(), state.missing.clone()));
      state.missing = logic::after(&state.missing, &word);
   });
   set_status(&format!("Played {word}"));
}

async fn not_accepted() {
   let undone = STATE.with_borrow_mut(|state| {
      let (word, missing) = state.history.pop()?;
      state.missing = missing;
      state.bad.push(word.clone());
      Some(word)
   });
   if undone.is_some() {
      search().await;
   }
}

struct WordBomb;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [http],
   description: "Finds words for word-bomb games from a syllable and tracks the letters left",
   version: "0.1.2",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for WordBomb {
   async fn init() -> Result<(), String> {
      sync_button(&Options::load());
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      if matches!(key, OptionsKey::Icon) {
         sync_button(&options);
      }
   }

   async fn ui_event(tag: u32, event: Event, _place: Place) {
      match (tag, event) {
         (BUTTON, Event::Press) => {
            let open = STATE.with_borrow(|state| state.page.is_some());
            if !open && let Err(err) = self::open() {
               toast(&format!("Word Bomb could not open: {}", err.name()));
            }
         },
         (ROOT, Event::Dismissed) => STATE.with_borrow_mut(|state| state.page = None),
         (SYLLABLE, Event::Input(text)) => STATE.with_borrow_mut(|state| state.syllable = text),
         (SYLLABLE, Event::Submit(text)) => {
            STATE.with_borrow_mut(|state| state.syllable = text);
            search().await;
         },
         (NOT_ACCEPTED, Event::Press) => not_accepted().await,
         (RESET, Event::Press) => {
            STATE.with_borrow_mut(|state| {
               state.missing = ALPHABET.to_owned();
               state.history.clear();
               state.bad.clear();
            });
            set_status("Alphabet reset");
         },
         (tag, Event::Press) if tag >= PICK => {
            play((tag - PICK) as usize);
         },
         _ => {},
      }
   }
}
