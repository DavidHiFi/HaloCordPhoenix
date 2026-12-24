mod logic;

use std::cell::{
   Cell,
   RefCell,
};

use exports::sunbird::plugin::ui_handler::Event;
use logic::{
   Day,
   Note,
};
use sunbird::plugin::{
   commands::{
      Argument,
      Command,
      Outcome,
      declare,
   },
   host::{
      defer,
      local_offset,
      now,
      sleep,
   },
   json::Value,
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
      Dialog,
      DialogSize,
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
      mount,
      notify,
      open_dialog,
      toast,
   },
};
use sunbird_sdk::Slot;

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Location {
   #[choice(value = "header", label = "A button in the title bar")]
   Header,
   #[choice(value = "command", label = "Only the /calendar command")]
   Command,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Stamp {
   #[choice(value = "F", label = "Full date and time")]
   Full,
   #[choice(value = "f", label = "Short date and time")]
   Short,
   #[choice(value = "R", label = "Relative, like in 2 hours")]
   Relative,
   #[choice(value = "D", label = "Date only")]
   Date,
   #[choice(value = "t", label = "Time only")]
   Time,
}

impl Stamp {
   const fn letter(self) -> char {
      match self {
         Self::Full => 'F',
         Self::Short => 'f',
         Self::Relative => 'R',
         Self::Date => 'D',
         Self::Time => 't',
      }
   }
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "location",
      title = "Where to open it",
      description = "/calendar always works; this adds the title bar button too",
      default = Location::Header
   )]
   location:   Location,
   #[setting(
      key = "weekStartsOnMonday",
      title = "Weeks start on Monday",
      description = "Start each week on Monday instead of Sunday",
      default = false
   )]
   monday:     bool,
   #[setting(
      key = "showWeekNumbers",
      title = "Show week numbers",
      description = "Print the week's number beside each week",
      default = false
   )]
   week_numbers: bool,
   #[setting(
      key = "use24h",
      title = "24-hour clock",
      description = "Show times like 14:30 instead of 2:30 pm",
      default = false
   )]
   use_24h:    bool,
   #[setting(
      key = "defaultRemind",
      title = "Remind me before",
      description = "Minutes before a note's time to remind you, 0 to 1440. Below 0 turns reminders off",
      default = -1.0
   )]
   remind:     f64,
   #[setting(
      key = "stickyReminders",
      title = "Reminders stay until closed",
      description = "Keep a reminder on screen until you close it instead of letting it fade",
      default = true
   )]
   sticky:     bool,
   #[setting(
      key = "timestampStyle",
      title = "Copied timestamp style",
      description = "How the Discord timestamp a note copies shows to others",
      default = Stamp::Full
   )]
   stamp:      Stamp,
}

const KEY: &str = "notes";
const OPEN: u32 = 0;
const ROOT: u32 = 1;
const CLOSE: u32 = 2;
const PREV: u32 = 3;
const NEXT: u32 = 4;
const TODAY: u32 = 5;
const ENTRY: u32 = 6;
const ADD: u32 = 7;
const EXPORT: u32 = 8;
/// Day buttons are tagged from here plus the day of the month.
const DAY: u32 = 100;
/// Note buttons are tagged from here: two per note on the picked day, copy timestamp and remove.
const NOTE: u32 = 1000;
const CHECK_MS: u32 = 30_000;

#[derive(Default)]
struct State {
   button:  Option<Mounted>,
   command: Option<Command>,
   dialog:  Option<Mounted>,
   year:    i32,
   month:   u32,
   picked:  Option<Day>,
   typed:   String,
   shown:   Vec<Note>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
   static GENERATION: Cell<u64> = const { Cell::new(0) };
}

fn offset() -> i32 {
   local_offset(now()).unwrap_or(0)
}

fn today() -> Day {
   logic::today(now(), offset())
}

fn load() -> Vec<Note> {
   let Some(list) = storage::get(KEY).and_then(|text| Value::parse(&text)) else {
      return Vec::new();
   };
   let small = |note: &Value, key: &str| {
      note.get(key).and_then(|inner| inner.unsigned()).and_then(|value| u32::try_from(value).ok())
   };
   list
      .items()
      .iter()
      .filter_map(|note| {
         Some(Note {
            // Ids are saved as text so they survive JSON number rounding.
            id:       note.get("id")?.text()?.parse().ok()?,
            day:      logic::parse_date(&note.get("date")?.text()?)?,
            time:     small(note, "time"),
            text:     note.get("text").and_then(|inner| inner.text()).unwrap_or_default(),
            remind:   small(note, "remind"),
            reminded: note.get("reminded").and_then(|inner| inner.boolean()).unwrap_or(false),
         })
      })
      .collect()
}

fn store(notes: &[Note]) {
   if storage::set(KEY, &logic::save(notes)).is_err() {
      toast("Calendar: could not save your notes");
   }
}

fn stack(gap: Space, align: Align, wrap: bool) -> Stack {
   Stack {
      gap,
      align,
      wrap,
   }
}

fn text(value: String, style: TextStyle) -> Result<Node, UiError> {
   Node::create(ROOT, &Component::Text(Text {
      value,
      style,
      color: None,
   }))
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

fn sorted_for(notes: &[Note], day: Day) -> Vec<Note> {
   let mut list: Vec<Note> = notes.iter().filter(|note| note.day == day).cloned().collect();
   list.sort_by_key(|note| (note.time.unwrap_or(u32::MAX), note.id));
   list
}

fn build(state: &mut State, options: &Options) -> Result<(Node, Node), UiError> {
   let notes = load();
   let now_day = today();
   let root = Node::create(ROOT, &Component::Column(stack(Space::Sm, Align::Stretch, false)))?;

   let bar = Node::create(ROOT, &Component::Row(stack(Space::Sm, Align::Center, false)))?;
   bar.insert(&button(PREV, "<", ButtonStyle::Secondary)?, None);
   let title = logic::MONTHS.get(state.month as usize - 1).copied().unwrap_or("");
   bar.insert(&text(format!("{title} {}", state.year), TextStyle::Heading)?, None);
   bar.insert(&button(NEXT, ">", ButtonStyle::Secondary)?, None);
   bar.insert(&button(TODAY, "Today", ButtonStyle::Ghost)?, None);
   root.insert(&bar, None);

   let columns: u8 = if options.week_numbers { 8 } else { 7 };
   let grid = Node::create(ROOT, &Component::Scroll(Scroll {
      max_height: None,
      columns,
   }))?;
   let names = if options.monday {
      ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
   } else {
      ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"]
   };
   if options.week_numbers {
      grid.insert(&text("Wk".to_owned(), TextStyle::Label)?, None);
   }
   for name in names {
      grid.insert(&text(name.to_owned(), TextStyle::Label)?, None);
   }
   for (week, cells) in logic::grid(state.year, state.month, options.monday) {
      if options.week_numbers {
         grid.insert(&text(week.to_string(), TextStyle::Muted)?, None);
      }
      for cell in cells {
         let Some(date) = cell else {
            grid.insert(&text(String::new(), TextStyle::Muted)?, None);
            continue;
         };
         let day = Day {
            year:  state.year,
            month: state.month,
            day:   date,
         };
         let marked = notes.iter().any(|note| note.day == day);
         let label = if marked { format!("{date} •") } else { date.to_string() };
         let style = if state.picked == Some(day) {
            ButtonStyle::Primary
         } else if day == now_day {
            ButtonStyle::Secondary
         } else {
            ButtonStyle::Ghost
         };
         grid.insert(&button(DAY + date, &label, style)?, None);
      }
   }
   root.insert(&grid, None);
   root.insert(&Node::create(ROOT, &Component::Divider)?, None);

   state.shown.clear();
   if let Some(day) = state.picked {
      root.insert(&text(logic::date_text(day), TextStyle::Heading)?, None);
      state.shown = sorted_for(&notes, day);
      if state.shown.is_empty() {
         root.insert(&text("Nothing on this day.".to_owned(), TextStyle::Muted)?, None);
      }
      for (at, note) in state.shown.iter().enumerate() {
         let row = Node::create(ROOT, &Component::Row(stack(Space::Sm, Align::Center, true)))?;
         let when = note.time.map(|time| logic::show_time(time, options.use_24h));
         let line = match when {
            Some(when) => format!("{when}  {}", note.text),
            None => note.text.clone(),
         };
         row.insert(&text(line, TextStyle::Body)?, None);
         let base = NOTE + 2 * at as u32;
         row.insert(&button(base, "Copy timestamp", ButtonStyle::Ghost)?, None);
         row.insert(&button(base + 1, "Remove", ButtonStyle::Ghost)?, None);
         root.insert(&row, None);
      }
      let entry = Node::create(ENTRY, &Component::Input(Input {
         initial:     state.typed.clone(),
         placeholder: "Add a note, like 14:30 Call Sam".to_owned(),
         style:       InputStyle::Plain,
         multiline:   false,
      }))?;
      let add = Node::create(ROOT, &Component::Row(stack(Space::Sm, Align::Center, false)))?;
      add.insert(&entry, None);
      add.insert(&button(ADD, "Add", ButtonStyle::Primary)?, None);
      root.insert(&add, None);
   } else {
      root.insert(&text("Pick a day to see or add notes.".to_owned(), TextStyle::Muted)?, None);
   }

   let footer = Node::create(ROOT, &Component::Row(stack(Space::Sm, Align::End, false)))?;
   footer.insert(&button(EXPORT, "Copy all notes", ButtonStyle::Secondary)?, None);
   footer.insert(&button(CLOSE, "Close", ButtonStyle::Primary)?, None);
   Ok((root, footer))
}

fn show() {
   let options = Options::load();
   STATE.with_borrow_mut(|state| {
      state.dialog = None;
      let opened = build(state, &options).and_then(|(root, footer)| {
         open_dialog(
            &Dialog {
               title:    "Calendar".to_owned(),
               subtitle: None,
               size:     DialogSize::Medium,
            },
            &root,
            Some(&footer),
         )
      });
      match opened {
         Ok(dialog) => state.dialog = Some(dialog),
         Err(err) => toast(&format!("Calendar: could not open ({})", err.name())),
      }
   });
}

fn open() {
   let day = today();
   STATE.with_borrow_mut(|state| {
      state.year = day.year;
      state.month = day.month;
      state.picked = Some(day);
      state.typed.clear();
   });
   show();
}

fn add(typed: &str) {
   let Some(day) = STATE.with_borrow(|state| state.picked) else {
      return;
   };
   let (time, words) = logic::split_note(typed);
   if words.is_empty() {
      toast("Calendar: type the note first");
      return;
   }
   let before = Options::load().remind;
   let mut notes = load();
   notes.push(Note {
      id: now(),
      day,
      time,
      text: words,
      remind: (before >= 0.0).then(|| before.min(1440.0) as u32),
      reminded: false,
   });
   store(&notes);
   STATE.with_borrow_mut(|state| state.typed.clear());
   show();
}

fn note_press(tag: u32) {
   let at = ((tag - NOTE) / 2) as usize;
   let Some(note) = STATE.with_borrow(|state| state.shown.get(at).cloned()) else {
      return;
   };
   if (tag - NOTE) % 2 == 0 {
      let unix = logic::unix(note.day, note.time.unwrap_or(0), offset());
      copy(&format!("<t:{unix}:{}>", Options::load().stamp.letter()));
      toast("Timestamp copied");
   } else {
      let mut notes = load();
      notes.retain(|kept| kept.id != note.id);
      store(&notes);
      show();
   }
}

fn move_month(by: i32) {
   STATE.with_borrow_mut(|state| {
      (state.year, state.month) = logic::shift(state.year, state.month, by);
      state.picked = None;
   });
   show();
}

/// Sends any reminder that is due.
fn check() {
   let at = i64::try_from(now() / 1000).unwrap_or(0);
   let offset = offset();
   let mut notes = load();
   let mut changed = false;
   let options = Options::load();
   for note in &mut notes {
      if logic::due(note, at, offset) {
         note.reminded = true;
         changed = true;
         let when = note
            .time
            .map(|time| logic::show_time(time, options.use_24h))
            .unwrap_or_default();
         let body = format!("{} {when}", logic::date_text(note.day));
         notify(&format!("Reminder: {}", note.text), Some(&body), options.sticky);
      }
   }
   if changed {
      store(&notes);
   }
}

fn sync(options: &Options) {
   let button = (options.location == Location::Header)
      .then(|| {
         Node::create(OPEN, &Component::Button(Button {
            label:    "Calendar".to_owned(),
            icon:     Some(Icon::Mana("Calendar".to_owned())),
            style:    ButtonStyle::Icon,
            active:   false,
            disabled: false,
         }))
         .and_then(|node| mount("title-bar", &node).or_else(|_| mount(Slot::HeaderActions.name(), &node)))
         .ok()
      })
      .flatten();
   STATE.with_borrow_mut(|state| state.button = button);
}

struct Calendar;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [],
   description: "A month calendar with notes per day, reminders and Discord timestamps, from a title bar button or /calendar",
   version: "0.1.3",
   author: "DavidHiFi",
)]
impl Plugin for Calendar {
   async fn init() -> Result<(), String> {
      sync(&Options::load());
      let command = declare(0, "calendar", "Open your calendar", None, &[])
         .map_err(|err| format!("/calendar: {err:?}"))?;
      STATE.with_borrow_mut(|state| state.command = Some(command));
      let generation = GENERATION.get() + 1;
      GENERATION.set(generation);
      defer(0, generation);
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      if matches!(key, OptionsKey::Location) {
         sync(&settings);
      }
   }

   async fn command_with(_tag: u32, _arguments: Vec<Argument>, _place: Place) -> Outcome {
      open();
      Outcome::None
   }

   async fn ui_event(tag: u32, event: Event, _place: Place) {
      match (tag, event) {
         (OPEN, Event::Press) => open(),
         (ROOT, Event::Dismissed) | (CLOSE, Event::Press) => STATE.with_borrow_mut(|state| {
            state.dialog = None;
            state.shown.clear();
         }),
         (PREV, Event::Press) => move_month(-1),
         (NEXT, Event::Press) => move_month(1),
         (TODAY, Event::Press) => open(),
         (ENTRY, Event::Input(typed)) => STATE.with_borrow_mut(|state| state.typed = typed),
         (ENTRY, Event::Submit(typed)) => add(&typed),
         (ADD, Event::Press) => {
            let typed = STATE.with_borrow(|state| state.typed.clone());
            add(&typed);
         }
         (EXPORT, Event::Press) => {
            copy(&logic::save(&load()));
            toast("All notes copied as text");
         }
         (tag, Event::Press) if (DAY + 1..=DAY + 31).contains(&tag) => {
            STATE.with_borrow_mut(|state| {
               state.picked = Some(Day {
                  year:  state.year,
                  month: state.month,
                  day:   tag - DAY,
               });
               state.typed.clear();
            });
            show();
         }
         (tag, Event::Press) if tag >= NOTE => note_press(tag),
         _ => {}
      }
   }

   async fn deferred(_tag: u32, generation: u64) {
      loop {
         if GENERATION.get() != generation {
            return;
         }
         check();
         sleep(CHECK_MS).await;
      }
   }
}
