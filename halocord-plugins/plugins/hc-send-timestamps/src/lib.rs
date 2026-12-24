mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::{
   messages_handler::Verdict,
   ui_handler::Event as UiEvent,
};
use sunbird::plugin::{
   host::{
      local_offset,
      now,
   },
   log::{
      Level,
      write,
   },
   messages::{
      SendHook,
      hook_send,
   },
   types::{
      Icon,
      Place,
   },
   ui::{
      Align,
      Button,
      ButtonStyle,
      Component,
      Dialog,
      DialogSize,
      Input,
      InputStyle,
      Mounted,
      Node,
      Select,
      SelectEntry,
      Space,
      Stack,
      Text,
      TextStyle,
      UiError,
      insert_composer,
      mount,
      open_dialog,
      toast,
   },
};
use sunbird_sdk::Slot;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "replaceMessageContents",
      title = "Replace timestamps in message contents",
      description = "Put a time in backticks, like `3:51`, `17:59` or `12:00 AM`, to send a timestamp for the next time the clock shows it. Use the calendar button to choose a date and format.",
      default = true
   )]
   replace: bool,
}

const ROOT: u32 = 0;
const OPEN: u32 = 1;
const DATE: u32 = 2;
const FORMAT: u32 = 3;
const INSERT: u32 = 4;
const CLOCK: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="currentColor" d="M19 3h-1V1h-2v2H8V1H6v2H5c-1.11 0-1.99.9-1.99 2L3 19a2 2 0 0 0 2 2h14c1.1 0 2-.9 2-2V5c0-1.1-.9-2-2-2zm0 16H5V8h14v11zM7 10h5v5H7v-5z"/></svg>"#;

/// The open picker.
struct Picker {
   _dialog: Mounted,
   select:  Node,
   preview: Node,
   insert:  Node,
   time:    logic::PickerTime,
   format:  String,
   display: logic::PickerDisplay,
}

thread_local! {
   static SEND: RefCell<Option<SendHook>> = const { RefCell::new(None) };
   static BUTTON: RefCell<Option<Mounted>> = const { RefCell::new(None) };
   static PICKER: RefCell<Option<Picker>> = const { RefCell::new(None) };
}

fn offset(at: i64) -> i64 {
   // The host takes unsigned milliseconds. A zone lookup near the epoch may
   // probe the preceding day, so use the earliest available offset there.
   u64::try_from(at.max(0))
      .ok()
      .and_then(|at| at.checked_mul(1_000))
      .and_then(local_offset)
      .map_or(0, i64::from)
}

fn format_select(labels: &[String; logic::FORMATS.len()], picked: &str) -> Select {
   Select {
      entries:  logic::FORMATS
         .iter()
         .zip(labels)
         .map(|(format, label)| SelectEntry { value: (*format).to_owned(), label: label.clone() })
         .collect(),
      selected: Some(picked.to_owned()),
   }
}

fn text(value: &str, style: TextStyle) -> Component {
   Component::Text(Text { value: value.to_owned(), style, color: None })
}

fn insert_button(disabled: bool) -> Component {
   Component::Button(Button {
      label: "Insert".to_owned(),
      icon: None,
      style: ButtonStyle::Primary,
      active: false,
      disabled,
   })
}

impl Picker {
   fn refresh(&mut self) {
      let now = now();
      let display = logic::picker_display(self.time.resolve(now), &self.format, now, offset);
      // The host already shows the user's selection. Refresh only its example labels.
      if display.labels != self.display.labels
         && self.select.update_select(&format_select(&display.labels, &self.format)).is_ok()
      {
         self.display.labels = display.labels;
      }
      if display.preview != self.display.preview && self.preview.update(&text(&display.preview, TextStyle::Body)).is_ok() {
         self.display.preview = display.preview;
      }
      if display.insert_disabled != self.display.insert_disabled
         && self.insert.update(&insert_button(display.insert_disabled)).is_ok()
      {
         self.display.insert_disabled = display.insert_disabled;
      }
   }
}

fn open() -> Result<(), UiError> {
   if PICKER.with_borrow(Option::is_some) {
      return Ok(());
   }
   let time = logic::PickerTime::Current;
   let now = now();
   let display = logic::picker_display(time.resolve(now), "", now, offset);
   let stack = || Stack { gap: Space::Sm, align: Align::Stretch, wrap: false };
   let root = Node::create(ROOT, &Component::Column(stack()))?;
   let date = Node::create(DATE, &Component::Input(Input {
      initial:     String::new(),
      placeholder: "YYYY-MM-DD HH:MM".to_owned(),
      style:       InputStyle::Plain,
      multiline:   false,
   }))?;
   let select = Node::create_select(FORMAT, &format_select(&display.labels, ""))?;
   let shown = Node::create(ROOT, &text(&display.preview, TextStyle::Body))?;
   root.insert(&Node::create(ROOT, &text("Date and time", TextStyle::Label))?, None);
   root.insert(&date, None);
   root.insert(&Node::create(ROOT, &text("Leave blank to use the current time.", TextStyle::Muted))?, None);
   root.insert(&Node::create(ROOT, &text("Timestamp Format", TextStyle::Label))?, None);
   root.insert(&select, None);
   root.insert(&Node::create(ROOT, &text("Preview", TextStyle::Label))?, None);
   root.insert(&shown, None);
   let footer = Node::create(ROOT, &Component::Row(Stack { gap: Space::Sm, align: Align::End, wrap: false }))?;
   let insert = Node::create(INSERT, &insert_button(display.insert_disabled))?;
   footer.insert(&insert, None);
   let dialog = open_dialog(
      &Dialog { title: "Timestamp Picker".to_owned(), subtitle: None, size: DialogSize::Small },
      &root,
      Some(&footer),
   )?;
   PICKER.set(Some(Picker {
      _dialog: dialog, select, preview: shown, insert, time, format: String::new(), display,
   }));
   Ok(())
}

fn insert() {
   let Some(mut stamp) = PICKER.with_borrow(|picker| {
      let picker = picker.as_ref()?;
      Some(logic::tag(picker.time.resolve(now())?, &picker.format))
   }) else {
      return;
   };
   stamp.push(' ');
   if let Err(err) = insert_composer(&stamp) {
      toast(&format!("Could not type the timestamp: {}", err.name()));
   } else {
      PICKER.set(None);
   }
}

struct SendTimestamps;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [messages],
   description: "Sends a time in backticks, like `13:37` or `1:37pm`, as a Discord timestamp, and adds a button with a date picker to the message box",
   version: "0.1.3",
   author: "DavidHiFi",
)]
impl Plugin for SendTimestamps {
   async fn init() -> Result<(), String> {
      SEND.set(Options::load().replace.then(|| hook_send(0)));
      let button = Component::Button(Button {
         label:    "Insert Timestamp".to_owned(),
         icon:     Some(Icon::Svg(CLOCK.to_owned())),
         style:    ButtonStyle::Icon,
         active:   false,
         disabled: false,
      });
      match Node::create(OPEN, &button).and_then(|node| mount(Slot::ComposerActions.name(), &node)) {
         Ok(mounted) => BUTTON.set(Some(mounted)),
         Err(err) => write(Level::Info, &format!("hc-send-timestamps: no message box button: {}", err.name())),
      }
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, settings: Options) {
      SEND.set(settings.replace.then(|| hook_send(0)));
   }

   fn send(_tag: u32, text: String, _place: Place) -> Verdict {
      let mut sent_at = None;
      logic::stamp(&text, |minutes| logic::next(minutes, *sent_at.get_or_insert_with(now), offset))
         .map_or(Verdict::Keep, Verdict::Replace)
   }

   async fn ui_event(tag: u32, event: UiEvent, _place: Place) {
      match (tag, event) {
         (OPEN, UiEvent::Press) => {
            if let Err(err) = open() {
               toast(&format!("Could not open the timestamp picker: {}", err.name()));
            }
         },
         (INSERT, UiEvent::Press) => insert(),
         (ROOT, UiEvent::Dismissed) => PICKER.set(None),
         (DATE, UiEvent::Input(text)) => PICKER.with_borrow_mut(|picker| {
            if let Some(picker) = picker {
               picker.time = logic::PickerTime::parse(&text, offset);
               picker.refresh();
            }
         }),
         (FORMAT, UiEvent::Input(format)) => PICKER.with_borrow_mut(|picker| {
            if let Some(picker) = picker
               && logic::FORMATS.contains(&format.as_str())
            {
               picker.format = format;
               picker.refresh();
            }
         }),
         _ => {},
      }
   }
}
