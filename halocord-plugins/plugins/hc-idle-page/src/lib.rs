//! TestCord's IdlePage: a blank page with your own text, on idle or on demand.

mod logic;

use std::cell::{
   Cell,
   RefCell,
};

use exports::sunbird::plugin::ui_handler::Event as UiEvent;
use sunbird::plugin::{
   commands::{
      Argument,
      Command,
      Outcome,
      declare,
   },
   host::{
      defer,
      sleep,
   },
   log::{
      Level,
      write,
   },
   types::Place,
   ui::{
      Align,
      Button,
      ButtonStyle,
      Component,
      Dialog,
      DialogSize,
      Mounted,
      Node,
      Space,
      Stack,
      Text,
      TextStyle,
      UiError,
      open_dialog,
      seconds_since_input,
   },
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "textColor",
      title = "Text color",
      description = "Hex color of the text on the idle page",
      default = "#b4f9f8"
   )]
   text_color: String,
   #[setting(key = "text", title = "Text", description = "string to display on the idle page", default = "")]
   text:       String,
   #[setting(key = "onIdle", title = "On idle", description = "activate on idle", default = false)]
   on_idle:    bool,
}

const PAGE: u32 = 1;
const CLOSE: u32 = 2;
const WATCH: u32 = 3;
/// Discord marks you idle after ten minutes untouched.
const IDLE_SECONDS: u64 = 600;
/// Checking once a minute is plenty for a ten minute idle.
const CHECK_MS: u32 = 60_000;

#[derive(Default)]
struct State {
   command: Option<Command>,
   page:    Option<Mounted>,
   /// True once this idle stretch has shown the page, so it opens once per stretch.
   shown:   bool,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
   static GENERATION: Cell<u64> = const { Cell::new(0) };
}

fn open() -> Result<(), UiError> {
   let options = Options::load();
   let root = Node::create(PAGE, &Component::Column(Stack { gap: Space::Lg, align: Align::Center, wrap: false }))?;
   let words = if options.text.trim().is_empty() { "\u{00A0}".to_owned() } else { options.text.clone() };
   root.insert(
      &Node::create(PAGE, &Component::Text(Text {
         value: words,
         style: TextStyle::Heading,
         color: Some(logic::argb(&options.text_color).unwrap_or(logic::DEFAULT_TEXT)),
      }))?,
      None,
   );
   let footer = Node::create(PAGE, &Component::Row(Stack { gap: Space::Sm, align: Align::End, wrap: false }))?;
   footer.insert(
      &Node::create(CLOSE, &Component::Button(Button {
         label:    "Close".to_owned(),
         icon:     None,
         style:    ButtonStyle::Secondary,
         active:   false,
         disabled: false,
      }))?,
      None,
   );
   let dialog = Dialog { title: String::new(), subtitle: None, size: DialogSize::Large };
   let page = open_dialog(&dialog, &root, Some(&footer))?;
   STATE.with_borrow_mut(|state| state.page = Some(page));
   Ok(())
}

fn show() {
   if let Err(err) = open() {
      write(Level::Info, &format!("hc-idle-page: no page: {}", err.name()));
   }
}

fn watch(on: bool) {
   let generation = GENERATION.get() + 1;
   GENERATION.set(generation);
   if on {
      defer(WATCH, generation);
   }
}

struct IdlePage;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   description: "Shows a blank page with your own words when you go idle",
   version: "0.1.1",
   author: "HaloCord (from TestCord's IdlePage by x2b)",
   enabled: false,
)]
impl Plugin for IdlePage {
   async fn init() -> Result<(), String> {
      let command = declare(0, "idlepage", "Shows the idle page", None, &[]).map_err(|err| format!("{err:?}"))?;
      STATE.with_borrow_mut(|state| state.command = Some(command));
      watch(Options::load().on_idle);
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      if key == OptionsKey::OnIdle {
         watch(options.on_idle);
      }
   }

   async fn command_with(_tag: u32, _arguments: Vec<Argument>, _place: Place) -> Outcome {
      show();
      Outcome::None
   }

   async fn deferred(_tag: u32, generation: u64) {
      while GENERATION.get() == generation {
         if let Ok(seconds) = seconds_since_input() {
            let idle = seconds >= IDLE_SECONDS;
            let open_now = STATE.with_borrow_mut(|state| {
               let fresh = idle && !state.shown && state.page.is_none();
               state.shown = idle && (state.shown || fresh);
               fresh
            });
            if open_now {
               show();
            }
         }
         sleep(CHECK_MS).await;
      }
   }

   async fn ui_event(tag: u32, event: UiEvent, _place: Place) {
      let close = matches!((tag, &event), (CLOSE, UiEvent::Press) | (PAGE, UiEvent::Dismissed));
      if close {
         STATE.with_borrow_mut(|state| state.page = None);
      }
   }
}
