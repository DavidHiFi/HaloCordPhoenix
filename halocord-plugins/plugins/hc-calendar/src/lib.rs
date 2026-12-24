mod logic;
#[path = "../../shared/title_bar.rs"]
mod title_bar;
#[path = "../../shared/window.rs"]
mod window;

use std::{
   cell::{
      Cell,
      RefCell,
   },
   collections::HashMap,
};

use exports::sunbird::plugin::ui_handler::Event;
use logic::{
   Day,
   Note,
   Repeat,
   Start,
};
use sunbird::plugin::{
   commands::{
      Argument,
      Command,
      Outcome,
      declare,
      pick_files,
   },
   host::{
      defer,
      local_offset,
      now,
      sleep,
   },
   http::{
      Method,
      Request,
      fetch,
   },
   json::Value,
   storage,
   types::{
      Icon,
      Place,
   },
   ui::{
      Button,
      ButtonStyle,
      Component,
      DialogSize,
      Mounted,
      Node,
      Space,
      TextStyle,
      UiError,
      copy,
      notify,
      save_file,
      toast,
   },
};
use window::{
   Area,
   Made,
};

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Location {
   #[choice(value = "header", label = "A button in the title bar")]
   Header,
   #[choice(value = "command", label = "Only the /calendar command")]
   Command,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Category {
   #[choice(value = "personal", label = "Personal")]
   Personal,
   #[choice(value = "work", label = "Work")]
   Work,
   #[choice(value = "event", label = "Event")]
   Event,
   #[choice(value = "reminder", label = "Reminder")]
   Reminder,
   #[choice(value = "birthday", label = "Birthday")]
   Birthday,
   #[choice(value = "other", label = "Other")]
   Other,
}

impl Category {
   const fn name(self) -> &'static str {
      match self {
         Self::Personal => "personal",
         Self::Work => "work",
         Self::Event => "event",
         Self::Reminder => "reminder",
         Self::Birthday => "birthday",
         Self::Other => "other",
      }
   }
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
   #[choice(value = "d", label = "Date only, in numbers")]
   Numbers,
   #[choice(value = "t", label = "Time only")]
   Time,
   #[choice(value = "T", label = "Time only, with seconds")]
   Seconds,
   #[choice(value = "U", label = "Unix time, just the number")]
   Unix,
}

impl Stamp {
   const fn letter(self) -> char {
      match self {
         Self::Full => 'F',
         Self::Short => 'f',
         Self::Relative => 'R',
         Self::Date => 'D',
         Self::Numbers => 'd',
         Self::Time => 't',
         Self::Seconds => 'T',
         Self::Unix => 'U',
      }
   }
}

const FORMATS: [(&str, &str); 8] = [
   ("f", "Short date and time"),
   ("F", "Long date and time"),
   ("d", "Short date"),
   ("D", "Long date"),
   ("t", "Time"),
   ("T", "Long time"),
   ("R", "Relative"),
   ("U", "Unix timestamp"),
];

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "location",
      title = "Where to open it",
      description = "/calendar always works; this adds the title bar button too",
      default = Location::Header
   )]
   location:     Location,
   #[setting(
      key = "weekStartsOnMonday",
      title = "Weeks start on Monday",
      description = "Start each week on Monday instead of Sunday",
      default = false
   )]
   monday:       bool,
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
      description = "Show times like 14:30 instead of 2:30pm",
      default = false
   )]
   use_24h:      bool,
   #[setting(
      key = "defaultCategory",
      title = "Category of new notes",
      description = "The category a new note starts with",
      default = Category::Personal
   )]
   category:     Category,
   #[setting(
      key = "defaultRemind",
      title = "Remind me before",
      description = "Minutes before a new note's time to remind you, 0 to 1440. Below 0 turns reminders off",
      default = -1.0
   )]
   remind:       f64,
   #[setting(
      key = "stickyReminders",
      title = "Reminders stay until closed",
      description = "Keep a reminder on screen until you close it instead of letting it fade",
      default = true
   )]
   sticky:       bool,
   #[setting(
      key = "timestampStyle",
      title = "Timestamp style of new notes",
      description = "How the Discord timestamp a note copies shows to others. Each note can have its own",
      default = Stamp::Full
   )]
   stamp:        Stamp,
   #[setting(
      key = "googleCalendarUrl",
      title = "Google Calendar address",
      description = "The secret iCal address from your Google Calendar settings. Anyone who has it can read that calendar",
      default = "",
      secret
   )]
   google:       String,
   #[setting(
      key = "autoSyncGoogle",
      title = "Sync Google Calendar on open",
      description = "Read your Google events again each time you open the calendar",
      default = true
   )]
   auto_sync:    bool,
}

const KEY: &str = "notes";
const GOOGLE: &str = "googleNotes";
const SYNCED: &str = "googleSynced";

const OPEN: u32 = 0;
const ROOT: u32 = 1;
const SEARCH: u32 = 2;
const ENTRY: u32 = 3;
const TIME: u32 = 4;
const CATEGORY: u32 = 5;
const COLOR: u32 = 6;
const FORMAT: u32 = 7;
const REPEAT: u32 = 8;
const REMIND: u32 = 9;
const URL: u32 = 10;
/// Buttons are tagged from here, each with an action of its own.
const ACTIONS: u32 = 100;

const REMINDERS: u32 = 0;
const SYNC: u32 = 1;
const CHECK_MS: u32 = 30_000;
const MOST_FOUND: usize = 15;

#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
   Month,
   Edit(u64),
   Google,
   Ask(Question),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Question {
   ClearDay,
   ClearAll,
   Import,
}

#[derive(Clone, Copy)]
enum Action {
   Close,
   Show(View),
   Shift(i32),
   Today,
   Months,
   Month(u32),
   Day(Day),
   Filter(Option<&'static str>),
   ClearSearch,
   Details,
   At(u32),
   Add,
   Tools,
   Copy(u64),
   Duplicate(u64),
   Delete(u64),
   SaveEdit,
   SaveJson,
   SaveIcs,
   Sync,
   ClearGoogle,
   Yes(Question),
}

/// The note being written, or changed.
struct Draft {
   text:     String,
   time:     String,
   category: String,
   color:    u32,
   format:   char,
   repeat:   Repeat,
   remind:   Option<u32>,
}

impl Draft {
   fn new(options: &Options) -> Self {
      let category = options.category.name();
      Self {
         text:     String::new(),
         time:     String::new(),
         category: category.to_owned(),
         color:    logic::category(category).1,
         format:   options.stamp.letter(),
         repeat:   Repeat::Never,
         remind:   remind_by_default(options),
      }
   }

   fn of(note: &Note, options: &Options) -> Self {
      Self {
         text:     note.text.clone(),
         time:     note.time.map(|time| logic::show_time(time, options.use_24h)).unwrap_or_default(),
         category: note.category.clone(),
         color:    note.color,
         format:   note.format,
         repeat:   note.repeat,
         remind:   note.remind,
      }
   }

   /// The time in the time box, which wins, or the one the text starts with, and the text.
   fn read(&self) -> Result<(Option<u32>, String), &'static str> {
      let typed = self.time.trim();
      let (time, text) = if typed.is_empty() {
         logic::split_note(&self.text)
      } else {
         let time = logic::clock(typed).ok_or("write the time like 14:30 or 2:30pm")?;
         (Some(time), self.text.trim().to_owned())
      };
      if text.is_empty() { Err("type the note first") } else { Ok((time, text)) }
   }
}

/// The parts of the month view that change by themselves.
struct Parts {
   found:   Area,
   left:    Area,
   heading: Area,
   entry:   Node,
   details: Area,
   preview: Area,
   list:    Area,
}

struct Open {
   dialog:  Option<Mounted>,
   body:    Area,
   footer:  Area,
   parts:   Option<Parts>,
   search:  Option<Node>,
   actions: HashMap<u32, Action>,
   next:    u32,
   options: Options,
   view:    View,
   year:    i32,
   month:   u32,
   picked:  Day,
   query:   String,
   filter:  Option<&'static str>,
   months:  bool,
   more:    bool,
   tools:   bool,
   draft:   Draft,
   url:     String,
   status:  String,
   import:  Vec<Note>,
}

#[derive(Default)]
struct State {
   button:  Option<Mounted>,
   command: Option<Command>,
   notes:   Vec<Note>,
   google:  Vec<Note>,
   syncing: bool,
   last_id: u64,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
   static WINDOW: RefCell<Option<Open>> = const { RefCell::new(None) };
   static GENERATION: Cell<u64> = const { Cell::new(0) };
}

fn offset() -> i32 {
   local_offset(now()).unwrap_or(0)
}

fn today() -> Day {
   logic::today(now(), offset())
}

/// Unix seconds of a time on a day here, with the clock change that day falls under.
fn moment(day: Day, minutes: u32) -> i64 {
   let guess = logic::unix(day, minutes, offset());
   let there = u64::try_from(guess).ok().and_then(|at| local_offset(at * 1000));
   logic::unix(day, minutes, there.unwrap_or_else(offset))
}

/// The day and time here at `at` unix seconds.
fn local(at: i64) -> (Day, u32) {
   let there = u64::try_from(at).ok().and_then(|at| local_offset(at * 1000)).unwrap_or(0);
   let here = at + i64::from(there);
   (logic::day_at(here.div_euclid(86_400)), u32::try_from(here.rem_euclid(86_400) / 60).unwrap_or(0))
}

#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "held between 0 and a day")]
fn remind_by_default(options: &Options) -> Option<u32> {
   (options.remind >= 0.0).then(|| options.remind.min(1440.0) as u32)
}

fn words(row: &Value, key: &str) -> Option<String> {
   row.get(key).and_then(|inner| inner.text())
}

fn small(row: &Value, key: &str) -> Option<u32> {
   row.get(key).and_then(|inner| inner.unsigned()).and_then(|value| u32::try_from(value).ok())
}

/// What storage and an exported file say the same way about a note.
fn note_from(row: &Value, id: u64, day: Day, repeat: &str) -> Option<Note> {
   let category = words(row, "category").unwrap_or_else(|| "personal".to_owned());
   Some(Note {
      id,
      day,
      time: None,
      text: words(row, "text")?,
      remind: None,
      reminded: None,
      color: words(row, "color")
         .and_then(|color| logic::read_color(&color))
         .unwrap_or_else(|| logic::category(&category).1),
      category,
      format: words(row, "format").and_then(|format| format.chars().next()).unwrap_or('F'),
      repeat: words(row, repeat).map(|name| Repeat::read(&name)).unwrap_or_default(),
      location: String::new(),
      google: false,
   })
}

fn stored(list: &Value, google: bool) -> Vec<Note> {
   let read = |row: &Value| {
      let day = logic::parse_date(&words(row, "date")?)?;
      // Ids are saved as text so they survive JSON number rounding.
      let note = note_from(row, words(row, "id")?.parse().ok()?, day, "repeat")?;
      let last = words(row, "remindedOn").and_then(|day| logic::parse_date(&day));
      let once = row.get("reminded").and_then(|inner| inner.boolean()).unwrap_or(false);
      Some(Note {
         time: small(row, "time"),
         remind: small(row, "remind"),
         reminded: last.or_else(|| once.then_some(day)),
         location: words(row, "location").unwrap_or_default(),
         google,
         ..note
      })
   };
   list.items().iter().filter_map(read).collect()
}

fn load(key: &str) -> Vec<Note> {
   storage::get(key)
      .and_then(|text| Value::parse(&text))
      .map(|list| stored(&list, key == GOOGLE))
      .unwrap_or_default()
}

/// The notes of a file: ours, or the one TestCord's Calendar writes, which has days by date.
fn imported(text: &str) -> Option<Vec<Note>> {
   let json = Value::parse(text)?;
   let days = json.entries();
   let mut notes = if days.is_empty() { stored(&json, false) } else { Vec::new() };
   for (date, rows) in days {
      let day = logic::parse_date(&date)?;
      for row in rows.items() {
         let Some(note) = note_from(&row, 0, day, "recurring") else {
            continue;
         };
         let all_day = row.get("allDay").and_then(|inner| inner.boolean()).unwrap_or(false);
         let at = row.get("timestamp").and_then(|inner| inner.integer());
         notes.push(Note {
            time: at.filter(|_| !all_day).map(|at| local(at.div_euclid(1000)).1),
            remind: small(&row, "reminderMinutes"),
            location: words(&row, "googleLocation").unwrap_or_default(),
            ..note
         });
      }
   }
   for note in &mut notes {
      note.id = new_id();
   }
   (!notes.is_empty()).then_some(notes)
}

fn new_id() -> u64 {
   STATE.with_borrow_mut(|state| {
      state.last_id = now().max(state.last_id + 1);
      state.last_id
   })
}

fn store(key: &str) {
   let saved = STATE.with_borrow(|state| {
      let notes = if key == GOOGLE { &state.google } else { &state.notes };
      storage::set(key, &logic::save(notes))
   });
   if saved.is_err() {
      toast("Calendar: could not save your notes");
   }
}

fn find(id: u64) -> Option<Note> {
   STATE.with_borrow(|state| state.notes.iter().chain(&state.google).find(|note| note.id == id).cloned())
}

/// Every note that comes up on `day`, the timed ones last to first by their time.
fn notes_on(state: &State, day: Day, filter: Option<&str>) -> Vec<Note> {
   let mut list: Vec<Note> = state
      .notes
      .iter()
      .chain(&state.google)
      .filter(|note| note.on(day) && filter.is_none_or(|name| name == note.category))
      .cloned()
      .collect();
   list.sort_by_key(|note| (note.time, note.id));
   list
}

fn stamp(day: Day, time: Option<u32>, format: char) -> String {
   let at = moment(day, time.unwrap_or(logic::MORNING));
   if format == 'U' { at.to_string() } else { format!("<t:{at}:{format}>") }
}

fn plural(count: usize, what: &str) -> String {
   format!("{count} {what}{}", if count == 1 { "" } else { "s" })
}

impl Open {
   fn act(&mut self, action: Action, label: &str, style: ButtonStyle) -> Made {
      let tag = self.next;
      self.next += 1;
      self.actions.insert(tag, action);
      window::button(tag, label, style)
   }

   fn pick(&mut self, action: Action, label: &str, picked: bool) -> Made {
      self.act(action, label, if picked { ButtonStyle::Primary } else { ButtonStyle::Secondary })
   }

   fn found(&mut self) -> Made {
      let query = self.query.trim().to_lowercase();
      let mut rows = Vec::new();
      if self.tools {
         let mut tools = vec![
            self.act(Action::SaveJson, "Export JSON", ButtonStyle::Secondary)?,
            self.act(Action::SaveIcs, "Export ICS (iCal)", ButtonStyle::Secondary)?,
            self.act(Action::Show(View::Ask(Question::Import)), "Import JSON", ButtonStyle::Secondary)?,
            self.act(Action::Show(View::Google), "Google Calendar sync", ButtonStyle::Secondary)?,
         ];
         if !self.options.google.trim().is_empty() {
            tools.push(self.act(Action::Sync, "Sync Google now", ButtonStyle::Secondary)?);
         }
         let clear = Action::Show(View::Ask(Question::ClearAll));
         tools.push(self.act(clear, "Clear all notes", ButtonStyle::Danger)?);
         rows.push(window::wrapping(Space::Sm, tools)?);
      }
      if query.is_empty() {
         return window::column(Space::Sm, rows);
      }
      let found: Vec<Note> = STATE.with_borrow(|state| {
         state
            .notes
            .iter()
            .chain(&state.google)
            .filter(|note| note.found(&query))
            .take(MOST_FOUND)
            .cloned()
            .collect()
      });
      if found.is_empty() {
         let none = format!("No notes found matching \"{}\"", self.query.trim());
         rows.push(window::text(&none, TextStyle::Muted)?);
         return window::column(Space::Sm, rows);
      }
      let mut lines = Vec::new();
      for note in found {
         let label = logic::category(&note.category).0;
         let first = note.text.lines().next().unwrap_or_default();
         lines.push(window::row(Space::Sm, vec![
            self.act(Action::Day(note.day), &logic::date_text(note.day), ButtonStyle::Secondary)?,
            window::coloured(label, TextStyle::Label, note.color)?,
            window::text(&logic::short(first, 70), TextStyle::Body)?,
         ])?);
      }
      rows.push(window::scroll(200, lines)?);
      window::column(Space::Sm, rows)
   }

   fn months(&mut self) -> Made {
      let mut cells = Vec::new();
      for (number, name) in (1_u32..).zip(logic::MONTHS) {
         let short = name.get(..3).unwrap_or(name);
         let button = self.pick(Action::Month(number), short, number == self.month)?;
         cells.push(window::cell(vec![button])?);
      }
      window::column(Space::Sm, vec![
         window::row(Space::Sm, vec![
            self.act(Action::Shift(-12), "<", ButtonStyle::Secondary)?,
            window::text(&self.year.to_string(), TextStyle::Heading)?,
            self.act(Action::Shift(12), ">", ButtonStyle::Secondary)?,
         ])?,
         window::grid(None, 4, cells)?,
      ])
   }

   fn days(&mut self) -> Made {
      let numbers = self.options.week_numbers;
      let mut cells = Vec::new();
      if numbers {
         cells.push(window::cell(vec![window::text("Wk", TextStyle::Muted)?])?);
      }
      for at in 0..7 {
         let name = logic::WEEKDAYS[if self.options.monday { at } else { (at + 6) % 7 }];
         let name = name.get(..3).unwrap_or(name);
         cells.push(window::cell(vec![window::text(name, TextStyle::Label)?])?);
      }
      let today = today();
      for (week, days) in logic::grid(self.year, self.month, self.options.monday) {
         if numbers {
            cells.push(window::cell(vec![window::text(&week.to_string(), TextStyle::Muted)?])?);
         }
         for day in days {
            let notes = STATE.with_borrow(|state| notes_on(state, day, self.filter));
            let label = if day == today { format!("[{}]", day.day) } else { day.day.to_string() };
            let style = if day == self.picked {
               ButtonStyle::Primary
            } else if day.month == self.month {
               ButtonStyle::Secondary
            } else {
               ButtonStyle::Ghost
            };
            let mut dots = Vec::new();
            for note in notes.iter().take(3) {
               dots.push(window::coloured("•", TextStyle::Label, note.color)?);
            }
            // The line is there on every day, so that the weeks stay equally tall.
            match notes.len() {
               0 => dots.push(window::text(" ", TextStyle::Label)?),
               1..=3 => {}
               more => dots.push(window::text(&format!("+{}", more - 3), TextStyle::Muted)?),
            }
            cells.push(window::cell(vec![
               self.act(Action::Day(day), &label, style)?,
               window::row(Space::None, dots)?,
            ])?);
         }
      }
      window::grid(None, if numbers { 8 } else { 7 }, cells)
   }

   fn left(&mut self) -> Made {
      let title = format!("{} {}", logic::month_name(self.month), self.year);
      let mut rows = vec![window::row(Space::Sm, vec![
         self.act(Action::Shift(-1), "<", ButtonStyle::Secondary)?,
         self.pick(Action::Months, &title, self.months)?,
         self.act(Action::Shift(1), ">", ButtonStyle::Secondary)?,
         self.act(Action::Today, "Today", ButtonStyle::Secondary)?,
      ])?];
      rows.push(if self.months { self.months()? } else { self.days()? });
      let mut filters = vec![self.pick(Action::Filter(None), "All", self.filter.is_none())?];
      for (name, label, _) in logic::CATEGORIES {
         filters.push(self.pick(Action::Filter(Some(name)), label, self.filter == Some(name))?);
      }
      rows.push(window::wrapping(Space::Xs, filters)?);
      window::column(Space::Md, rows)
   }

   fn heading(&mut self) -> Made {
      let day = self.picked;
      let notes = STATE.with_borrow(|state| notes_on(state, day, None));
      let weekday = logic::WEEKDAYS[logic::weekday(day) as usize % 7];
      let mut title = vec![window::text(weekday, TextStyle::Heading)?];
      if let Some(near) = logic::near(day, today()) {
         title.push(window::coloured(near, TextStyle::Label, logic::CATEGORIES[0].2)?);
      }
      let mut under = vec![
         window::text(&logic::long_date(day), TextStyle::Body)?,
         window::text(&plural(notes.len(), "note"), TextStyle::Muted)?,
      ];
      if notes.iter().any(|note| !note.google && note.day == day) {
         let clear = Action::Show(View::Ask(Question::ClearDay));
         under.push(self.act(clear, "Clear day", ButtonStyle::Ghost)?);
      }
      window::column(Space::Xs, vec![window::row(Space::Sm, title)?, window::row(Space::Sm, under)?])
   }

   /// The choices a note has besides its text.
   fn details(&mut self) -> Made {
      let categories: Vec<(&str, &str)> = logic::CATEGORIES
         .iter()
         .filter(|row| row.0 != "google" || self.draft.category == "google")
         .map(|row| (row.0, row.1))
         .collect();
      let values: Vec<String> = logic::COLORS.iter().map(|(color, _)| color.to_string()).collect();
      let colors: Vec<(&str, &str)> =
         values.iter().map(String::as_str).zip(logic::COLORS.iter().map(|row| row.1)).collect();
      let repeats = Repeat::ALL.map(|(_, name, label)| (name, label));
      let mut minutes = vec![5, 15, 60, 1440];
      if let Some(own) = self.draft.remind
         && !minutes.contains(&own)
      {
         minutes.insert(0, own);
      }
      let reminders: Vec<(String, String)> =
         minutes.iter().map(|before| (before.to_string(), logic::before(*before))).collect();
      let mut reminders: Vec<(&str, &str)> =
         reminders.iter().map(|(value, label)| (value.as_str(), label.as_str())).collect();
      reminders.insert(0, ("", "No reminder"));
      let remind = self.draft.remind.map(|before| before.to_string()).unwrap_or_default();

      let mut presets = vec![window::input(TIME, &self.draft.time, "Time, like 14:30", false)?];
      for hour in [9, 12, 18, 21] {
         let label = logic::show_time(hour * 60, self.options.use_24h);
         presets.push(self.act(Action::At(hour * 60), &label, ButtonStyle::Secondary)?);
      }
      let labelled = |label: &str, control: Node| {
         window::column(Space::Xs, vec![window::text(label, TextStyle::Label)?, control])
      };
      let color = self.draft.color;
      window::column(Space::Sm, vec![
         window::wrapping(Space::Xs, presets)?,
         window::grid(None, 2, vec![
            labelled("Category", window::select(CATEGORY, &categories, &self.draft.category)?)?,
            window::column(Space::Xs, vec![
               window::coloured("Colour ●", TextStyle::Label, color)?,
               window::select(COLOR, &colors, &color.to_string())?,
            ])?,
            labelled("Remind me", window::select(REMIND, &reminders, &remind)?)?,
            labelled("Repeat", window::select(REPEAT, &repeats, self.draft.repeat.name())?)?,
            labelled("Timestamp", window::select(FORMAT, &FORMATS, &self.draft.format.to_string())?)?,
         ])?,
      ])
   }

   fn preview(&self) -> Made {
      let day = match self.view {
         View::Edit(id) => find(id).map_or(self.picked, |note| note.day),
         _ => self.picked,
      };
      let typed = if self.draft.time.trim().is_empty() {
         logic::split_note(&self.draft.text).0
      } else {
         logic::clock(&self.draft.time)
      };
      let time = typed.map_or_else(|| "All day".to_owned(), |time| logic::show_time(time, self.options.use_24h));
      window::text(&format!("{time}, copies as {}", stamp(day, typed, self.draft.format)), TextStyle::Muted)
   }

   fn card(&mut self, note: &Note) -> Made {
      let mut top = vec![window::coloured(
         &format!("● {}", logic::category(&note.category).0),
         TextStyle::Label,
         note.color,
      )?];
      let time = note.time.map_or_else(|| "All day".to_owned(), |time| logic::show_time(time, self.options.use_24h));
      top.push(window::text(&time, TextStyle::Label)?);
      if note.repeat != Repeat::Never {
         top.push(window::text(&format!("Repeats {}", note.repeat.name()), TextStyle::Muted)?);
      }
      if let Some(before) = note.remind {
         top.push(window::text(&format!("Reminds {}", logic::before(before)), TextStyle::Muted)?);
      }
      let mut rows = vec![window::wrapping(Space::Sm, top)?, window::text(&note.text, TextStyle::Body)?];
      if !note.location.is_empty() {
         rows.push(window::text(&note.location, TextStyle::Muted)?);
      }
      let mut buttons = vec![self.act(Action::Copy(note.id), "Copy timestamp", ButtonStyle::Secondary)?];
      if !note.google {
         buttons.push(self.act(Action::Show(View::Edit(note.id)), "Edit", ButtonStyle::Secondary)?);
      }
      buttons.push(self.act(Action::Duplicate(note.id), "Duplicate", ButtonStyle::Secondary)?);
      let remove = if note.google { "Dismiss" } else { "Delete" };
      buttons.push(self.act(Action::Delete(note.id), remove, ButtonStyle::Danger)?);
      rows.push(window::wrapping(Space::Xs, buttons)?);
      rows.push(window::divider()?);
      window::column(Space::Xs, rows)
   }

   fn list(&mut self) -> Made {
      let notes = STATE.with_borrow(|state| notes_on(state, self.picked, self.filter));
      if notes.is_empty() {
         let (title, more) = match self.filter {
            Some(name) => (
               "No matching notes",
               format!("No notes in category \"{}\" for this date.", logic::category(name).0),
            ),
            None => (
               "No notes for this date",
               "Add a note above to keep track of reminders and timestamps.".to_owned(),
            ),
         };
         return window::column(Space::Xs, vec![
            window::text(title, TextStyle::Label)?,
            window::text(&more, TextStyle::Muted)?,
         ]);
      }
      let cards = notes.iter().map(|note| self.card(note)).collect::<Result<Vec<Node>, UiError>>()?;
      window::scroll(320, cards)
   }

   fn month_view(&mut self) -> Made {
      let search = window::input(SEARCH, &self.query, "Search notes…", false)?;
      let entry = window::input(ENTRY, &self.draft.text, "Add a note, like 14:30 Call Sam", false)?;
      let details = if self.more { self.details()? } else { window::column(Space::None, Vec::new())? };
      let parts = Parts {
         found: Area::new(self.found()?)?,
         left: Area::new(self.left()?)?,
         heading: Area::new(self.heading()?)?,
         entry,
         details: Area::new(details)?,
         preview: Area::new(self.preview()?)?,
         list: Area::new(self.list()?)?,
      };
      let top = window::row(Space::Sm, vec![
         self.act(Action::ClearSearch, "Clear", ButtonStyle::Secondary)?,
         self.act(Action::Tools, "Tools", ButtonStyle::Secondary)?,
      ])?;
      let head = window::column(Space::Sm, Vec::new())?;
      let line = window::row(Space::Sm, Vec::new())?;
      line.insert(&search, None);
      line.insert(&top, None);
      head.insert(&line, None);
      head.insert(parts.found.node(), None);

      let left = window::column(Space::Md, Vec::new())?;
      left.insert(parts.left.node(), None);
      let right = window::column(Space::Md, Vec::new())?;
      right.insert(parts.heading.node(), None);
      right.insert(&parts.entry, None);
      right.insert(parts.details.node(), None);
      right.insert(parts.preview.node(), None);
      let buttons = window::row(Space::Sm, vec![
         self.act(Action::Add, "Add note", ButtonStyle::Primary)?,
         self.act(Action::Details, "Time, category and more", ButtonStyle::Secondary)?,
      ])?;
      right.insert(&buttons, None);
      right.insert(&window::divider()?, None);
      right.insert(parts.list.node(), None);
      self.parts = Some(parts);
      self.search = Some(search);
      window::column(Space::Md, vec![head, window::grid(None, 2, vec![left, right])?])
   }

   fn edit_view(&mut self) -> Made {
      let text = window::input(ENTRY, &self.draft.text, "Note", true)?;
      let details = Area::new(self.details()?)?;
      let preview = Area::new(self.preview()?)?;
      let empty = || window::column(Space::None, Vec::new());
      let root = window::column(Space::Md, vec![window::text("Edit note", TextStyle::Heading)?])?;
      root.insert(&text, None);
      root.insert(details.node(), None);
      root.insert(preview.node(), None);
      self.parts = Some(Parts {
         found: Area::new(empty()?)?,
         left: Area::new(empty()?)?,
         heading: Area::new(empty()?)?,
         entry: text,
         details,
         preview,
         list: Area::new(empty()?)?,
      });
      Ok(root)
   }

   fn google_view(&self) -> Made {
      let (count, busy) = STATE.with_borrow(|state| (state.google.len(), state.syncing));
      let synced = storage::get(SYNCED).and_then(|at| at.trim().parse::<i64>().ok()).map(|at| {
         let (day, time) = local(at / 1000);
         format!("{}, {}", logic::long_date(day), logic::show_time(time, self.options.use_24h))
      });
      let mut rows = vec![
         window::text("Google Calendar sync", TextStyle::Heading)?,
         window::text("1. Open Google Calendar on the web, then its Settings.", TextStyle::Body)?,
         window::text("2. Pick your calendar under \"Settings for my calendars\".", TextStyle::Body)?,
         window::text("3. Copy \"Secret address in iCal format\" from \"Integrate calendar\".", TextStyle::Body)?,
         window::text("4. Paste it here and press Sync now.", TextStyle::Body)?,
         window::text("Anyone who has that address can read the calendar, so keep it to yourself.", TextStyle::Muted)?,
         window::input(URL, &self.url, "https://calendar.google.com/calendar/ical/…/basic.ics", false)?,
      ];
      if let Some(synced) = synced {
         let line = format!("Last synced {synced}. {} here.", plural(count, "event"));
         rows.push(window::text(&line, TextStyle::Muted)?);
      }
      let status = if busy { "Syncing Google Calendar…" } else { &self.status };
      if !status.is_empty() {
         rows.push(window::text(status, TextStyle::Label)?);
      }
      window::column(Space::Sm, rows)
   }

   fn question(&self, question: Question) -> Made {
      let (title, words) = match question {
         Question::ClearDay => {
            let count = STATE.with_borrow(|state| {
               state.notes.iter().filter(|note| note.day == self.picked).count()
            });
            ("Clear this day?", format!("Delete all {} written on this day?", plural(count, "note")))
         }
         Question::ClearAll => (
            "Clear all notes?",
            "Are you sure you want to delete ALL calendar notes? This action cannot be undone.".to_owned(),
         ),
         Question::Import if self.import.is_empty() => (
            "Import notes",
            "Pick a file that Export JSON saved, here or in TestCord. You can look before anything changes."
               .to_owned(),
         ),
         Question::Import => {
            let now = STATE.with_borrow(|state| state.notes.len());
            (
               "Replace your notes?",
               format!(
                  "The file has {}. Importing it replaces the {} you have now.",
                  plural(self.import.len(), "note"),
                  plural(now, "note")
               ),
            )
         }
      };
      window::column(Space::Sm, vec![
         window::text(title, TextStyle::Heading)?,
         window::text(&words, TextStyle::Body)?,
      ])
   }

   fn footer(&mut self) -> Made {
      let back = Action::Show(View::Month);
      let buttons = match self.view {
         View::Month => vec![self.act(Action::Close, "Close", ButtonStyle::Primary)?],
         View::Edit(_) => vec![
            self.act(back, "Cancel", ButtonStyle::Secondary)?,
            self.act(Action::SaveEdit, "Save changes", ButtonStyle::Primary)?,
         ],
         View::Google => {
            let mut buttons = vec![self.act(back, "Back", ButtonStyle::Secondary)?];
            if STATE.with_borrow(|state| !state.google.is_empty()) {
               buttons.push(self.act(Action::ClearGoogle, "Clear events", ButtonStyle::Danger)?);
            }
            buttons.push(self.act(Action::Sync, "Sync now", ButtonStyle::Primary)?);
            buttons
         }
         View::Ask(question) => {
            let (label, style) = match question {
               Question::Import if self.import.is_empty() => ("Pick a file", ButtonStyle::Primary),
               Question::Import => ("Replace my notes", ButtonStyle::Danger),
               Question::ClearDay | Question::ClearAll => ("Delete", ButtonStyle::Danger),
            };
            vec![
               self.act(back, "Cancel", ButtonStyle::Secondary)?,
               self.act(Action::Yes(question), label, style)?,
            ]
         }
      };
      window::row(Space::Sm, buttons)
   }

   /// Draws the whole view anew.
   fn draw(&mut self) -> Result<(), UiError> {
      self.actions.clear();
      self.parts = None;
      self.search = None;
      let body = match self.view {
         View::Month => self.month_view()?,
         View::Edit(_) => self.edit_view()?,
         View::Google => self.google_view()?,
         View::Ask(question) => self.question(question)?,
      };
      self.body.swap(body);
      let footer = self.footer()?;
      self.footer.swap(footer);
      Ok(())
   }

   /// Draws one part of the view anew.
   fn part(&mut self, area: fn(&mut Parts) -> &mut Area, make: fn(&mut Self) -> Made) -> Result<(), UiError> {
      if self.parts.is_some() {
         let body = make(self)?;
         if let Some(parts) = &mut self.parts {
            area(parts).swap(body);
         }
      }
      Ok(())
   }

   fn draw_found(&mut self) -> Result<(), UiError> {
      self.part(|parts| &mut parts.found, Self::found)
   }

   fn draw_preview(&mut self) -> Result<(), UiError> {
      self.part(|parts| &mut parts.preview, |open| open.preview())
   }

   fn draw_details(&mut self) -> Result<(), UiError> {
      self.part(
         |parts| &mut parts.details,
         |open| {
            if open.more || matches!(open.view, View::Edit(_)) {
               open.details()
            } else {
               window::column(Space::None, Vec::new())
            }
         },
      )?;
      self.draw_preview()
   }

   /// Draws the month and the picked day anew, and leaves what is being typed alone.
   fn draw_notes(&mut self) -> Result<(), UiError> {
      if self.view != View::Month {
         return Ok(());
      }
      self.part(|parts| &mut parts.left, Self::left)?;
      self.part(|parts| &mut parts.heading, Self::heading)?;
      self.part(|parts| &mut parts.list, Self::list)?;
      self.draw_preview()
   }

   fn turn_to(&mut self, day: Day) {
      self.picked = day;
      self.year = day.year;
      self.month = day.month;
      self.months = false;
   }
}

/// Changes the open window, if there is one.
fn with_window(change: impl FnOnce(&mut Open) -> Result<(), UiError>) {
   let failed = WINDOW.with_borrow_mut(|open| open.as_mut().and_then(|open| change(open).err()));
   if let Some(err) = failed {
      toast(&format!("Calendar: could not draw ({})", err.name()));
   }
}

fn make(options: Options) -> Result<Open, UiError> {
   let day = today();
   let empty = || window::column(Space::None, Vec::new());
   let mut open = Open {
      dialog: None,
      body: Area::new(empty()?)?,
      footer: Area::new(empty()?)?,
      parts: None,
      search: None,
      actions: HashMap::new(),
      next: ACTIONS,
      view: View::Month,
      year: day.year,
      month: day.month,
      picked: day,
      query: String::new(),
      filter: None,
      months: false,
      more: false,
      tools: false,
      draft: Draft::new(&options),
      url: options.google.clone(),
      status: String::new(),
      import: Vec::new(),
      options,
   };
   open.draw()?;
   let root = window::tagged_column(ROOT, Space::None, Vec::new())?;
   root.insert(open.body.node(), None);
   open.dialog = Some(window::open("Calendar", DialogSize::Large, &root, Some(open.footer.node()))?);
   Ok(open)
}

fn open() {
   let options = Options::load();
   let wants_sync = options.auto_sync && !options.google.trim().is_empty();
   // An open window closes before the next one opens.
   WINDOW.with_borrow_mut(|window| *window = None);
   match make(options) {
      Ok(made) => WINDOW.with_borrow_mut(|window| *window = Some(made)),
      Err(err) => toast(&format!("Calendar: could not open ({})", err.name())),
   }
   if wants_sync {
      defer(SYNC, 0);
   }
}

fn add() {
   with_window(|open| {
      let (time, text) = match open.draft.read() {
         Ok(read) => read,
         Err(why) => {
            toast(&format!("Calendar: {why}"));
            return Ok(());
         }
      };
      let note = Note {
         id: new_id(),
         day: open.picked,
         time,
         text,
         remind: open.draft.remind,
         reminded: None,
         category: open.draft.category.clone(),
         color: open.draft.color,
         format: open.draft.format,
         repeat: open.draft.repeat,
         location: String::new(),
         google: false,
      };
      STATE.with_borrow_mut(|state| state.notes.push(note));
      store(KEY);
      open.draft.text.clear();
      if let Some(parts) = &open.parts {
         parts.entry.set_input("");
      }
      open.draw_notes()
   });
}

fn save_edit() {
   with_window(|open| {
      let View::Edit(id) = open.view else {
         return Ok(());
      };
      let (time, text) = match open.draft.read() {
         Ok(read) => read,
         Err(why) => {
            toast(&format!("Calendar: {why}"));
            return Ok(());
         }
      };
      STATE.with_borrow_mut(|state| {
         if let Some(note) = state.notes.iter_mut().find(|note| note.id == id) {
            // A note moved to another time reminds again.
            if (note.time, note.remind) != (time, open.draft.remind) {
               note.reminded = None;
            }
            note.time = time;
            note.text = text;
            note.remind = open.draft.remind;
            note.category.clone_from(&open.draft.category);
            note.color = open.draft.color;
            note.format = open.draft.format;
            note.repeat = open.draft.repeat;
         }
      });
      store(KEY);
      open.draft = Draft::new(&open.options);
      open.view = View::Month;
      open.draw()
   });
}

fn duplicate(id: u64) {
   let Some(note) = find(id) else {
      return;
   };
   let mut twin = Note { id: new_id(), reminded: None, google: false, ..note };
   if note.google {
      twin.text.push_str(" (from Google)");
      "event".clone_into(&mut twin.category);
      twin.color = logic::category("event").1;
   } else {
      twin.text.push_str(" (copy)");
   }
   STATE.with_borrow_mut(|state| state.notes.push(twin));
   store(KEY);
   with_window(Open::draw_notes);
}

fn delete(id: u64) {
   let google = find(id).is_some_and(|note| note.google);
   STATE.with_borrow_mut(|state| {
      let notes = if google { &mut state.google } else { &mut state.notes };
      notes.retain(|note| note.id != id);
   });
   store(if google { GOOGLE } else { KEY });
   with_window(Open::draw_notes);
}

async fn save_as(name: String, text: String) {
   match save_file(name.clone(), text.into_bytes()).await {
      Ok(true) => toast(&format!("Saved {name}")),
      Ok(false) => {}
      Err(err) => toast(&format!("Calendar: could not save the file, {}", err.name())),
   }
}

async fn pick_import() {
   let Some(files) = pick_files().await else {
      return;
   };
   let notes = files.first().and_then(|file| imported(&String::from_utf8_lossy(&file.bytes)));
   let Some(notes) = notes else {
      toast("Failed to import calendar data.");
      return;
   };
   with_window(|open| {
      open.import = notes;
      open.view = View::Ask(Question::Import);
      open.draw()
   });
}

async fn answer(question: Question) {
   if question == Question::Import
      && WINDOW.with_borrow(|open| open.as_ref().is_some_and(|open| open.import.is_empty()))
   {
      pick_import().await;
      return;
   }
   with_window(|open| {
      let day = open.picked;
      STATE.with_borrow_mut(|state| match question {
         Question::ClearDay => state.notes.retain(|note| note.day != day),
         Question::ClearAll => state.notes.clear(),
         Question::Import => state.notes = std::mem::take(&mut open.import),
      });
      store(KEY);
      if question == Question::Import {
         toast("Calendar data imported successfully.");
      }
      open.tools = false;
      open.view = View::Month;
      open.draw()
   });
}

async fn read_google(url: &str) -> Result<Vec<Note>, String> {
   let request = Request {
      method:  Method::Get,
      url:     logic::feed(url)?,
      headers: Vec::new(),
      body:    None,
   };
   let reply = fetch(request).await.map_err(|_| "Failed to fetch calendar feed".to_owned())?;
   if !(200..300).contains(&reply.status) {
      return Err(format!("HTTP {}", reply.status));
   }
   let entries = logic::read_ics(&String::from_utf8_lossy(&reply.body))
      .ok_or_else(|| "Response is not a valid iCalendar feed".to_owned())?;
   let notes = (1_u64..).zip(entries).map(|(id, entry)| {
      let (day, time) = match entry.start {
         Start::Day(day) => (day, None),
         Start::Local(day, time) => (day, Some(time)),
         Start::Moment(at) => {
            let (day, time) = local(at);
            (day, Some(time))
         }
      };
      Note {
         id,
         day,
         time,
         text: entry.summary,
         remind: None,
         reminded: None,
         category: "google".to_owned(),
         color: logic::category("google").1,
         format: 'f',
         repeat: entry.repeat,
         location: entry.location,
         google: true,
      }
   });
   Ok(notes.collect())
}

/// Reads the Google events again. `asked` says how it went, whichever way it went.
async fn sync_google(url: String, asked: bool) {
   if STATE.with_borrow_mut(|state| std::mem::replace(&mut state.syncing, true)) {
      return;
   }
   if asked {
      toast("Syncing Google Calendar…");
   }
   with_window(|open| if open.view == View::Google { open.draw() } else { Ok(()) });
   let read = read_google(&url).await;
   let said = match read {
      Ok(notes) => {
         let said = format!("Synced {}", plural(notes.len(), "Google Calendar event"));
         STATE.with_borrow_mut(|state| state.google = notes);
         store(GOOGLE);
         if storage::set(SYNCED, &now().to_string()).is_err() {
            toast("Calendar: could not save when it last synced");
         }
         if asked {
            toast(&said);
         }
         said
      }
      Err(why) => {
         toast(&format!("Google Calendar: {why}"));
         why
      }
   };
   STATE.with_borrow_mut(|state| state.syncing = false);
   with_window(|open| {
      open.status = said;
      if open.view == View::Google { open.draw() } else { open.draw_notes() }
   });
}

async fn sync_pressed() {
   let Some(typed) = WINDOW.with_borrow(|open| {
      open.as_ref().map(|open| if open.view == View::Google { open.url.clone() } else { open.options.google.clone() })
   }) else {
      return;
   };
   let url = typed.trim().to_owned();
   if url != Options::load().google {
      let kept = sunbird::plugin::settings::Value::Text(url.clone());
      if !sunbird::plugin::settings::set("googleCalendarUrl", &kept) {
         toast("Calendar: could not save the address");
      }
      with_window(|open| {
         open.options.google.clone_from(&url);
         Ok(())
      });
   }
   sync_google(url, true).await;
}

async fn press(tag: u32) {
   let Some(action) = WINDOW.with_borrow(|open| open.as_ref()?.actions.get(&tag).copied()) else {
      return;
   };
   match action {
      Action::Close => WINDOW.with_borrow_mut(|open| *open = None),
      Action::Show(view) => with_window(|open| {
         open.status.clear();
         open.import.clear();
         let was = open.view;
         open.view = view;
         match view {
            View::Edit(id) => {
               if let Some(note) = find(id) {
                  open.draft = Draft::of(&note, &open.options);
               }
            }
            View::Month if matches!(was, View::Edit(_)) => open.draft = Draft::new(&open.options),
            _ => {}
         }
         open.draw()
      }),
      Action::Shift(by) => with_window(|open| {
         (open.year, open.month) = logic::shift(open.year, open.month, by);
         open.part(|parts| &mut parts.left, Open::left)
      }),
      Action::Today => with_window(|open| {
         open.turn_to(today());
         open.draw_notes()
      }),
      Action::Months => with_window(|open| {
         open.months = !open.months;
         open.part(|parts| &mut parts.left, Open::left)
      }),
      Action::Month(month) => with_window(|open| {
         open.month = month;
         open.months = false;
         open.part(|parts| &mut parts.left, Open::left)
      }),
      Action::Day(day) => with_window(|open| {
         open.turn_to(day);
         clear_search(open)?;
         open.draw_notes()
      }),
      Action::Filter(filter) => with_window(|open| {
         open.filter = filter;
         open.draw_notes()
      }),
      Action::ClearSearch => with_window(clear_search),
      Action::Tools => with_window(|open| {
         open.tools = !open.tools;
         open.draw_found()
      }),
      Action::Details => with_window(|open| {
         open.more = !open.more;
         open.draw_details()
      }),
      Action::At(time) => with_window(|open| {
         open.draft.time = logic::show_time(time, open.options.use_24h);
         open.draw_details()
      }),
      Action::Add => add(),
      Action::SaveEdit => save_edit(),
      Action::Copy(id) => {
         let day = WINDOW.with_borrow(|open| open.as_ref().map(|open| open.picked));
         if let (Some(note), Some(day)) = (find(id), day) {
            copy(&stamp(day, note.time, note.format));
            toast("Timestamp copied");
         }
      }
      Action::Duplicate(id) => duplicate(id),
      Action::Delete(id) => delete(id),
      Action::SaveJson => {
         let text = STATE.with_borrow(|state| logic::export(&state.notes, moment));
         save_as(format!("calendar-notes-{}.json", now()), text).await;
      }
      Action::SaveIcs => {
         let at = i64::try_from(now() / 1000).unwrap_or(0);
         let text = STATE.with_borrow(|state| logic::to_ics(&state.notes, at, moment));
         save_as(format!("calendar-events-{}.ics", now()), text).await;
      }
      Action::Sync => sync_pressed().await,
      Action::ClearGoogle => {
         STATE.with_borrow_mut(|state| state.google.clear());
         storage::delete(GOOGLE);
         storage::delete(SYNCED);
         with_window(|open| {
            "Google events cleared.".clone_into(&mut open.status);
            open.draw()
         });
      }
      Action::Yes(question) => answer(question).await,
   }
}

fn clear_search(open: &mut Open) -> Result<(), UiError> {
   if open.query.is_empty() {
      return Ok(());
   }
   open.query.clear();
   if let Some(search) = &open.search {
      search.set_input("");
   }
   open.draw_found()
}

fn typed(tag: u32, value: String) {
   with_window(|open| {
      match tag {
         SEARCH => {
            open.query = value;
            return open.draw_found();
         }
         URL => {
            open.url = value;
            return Ok(());
         }
         ENTRY => open.draft.text = value,
         TIME => open.draft.time = value,
         CATEGORY => {
            open.draft.color = logic::category(&value).1;
            open.draft.category = value;
            return open.draw_details();
         }
         COLOR => {
            open.draft.color = value.parse().unwrap_or(open.draft.color);
            return open.draw_details();
         }
         FORMAT => open.draft.format = value.chars().next().unwrap_or('f'),
         REPEAT => open.draft.repeat = Repeat::read(&value),
         REMIND => open.draft.remind = value.parse().ok(),
         _ => return Ok(()),
      }
      open.draw_preview()
   });
}

/// Sends any reminder that is due.
fn check() {
   let at = i64::try_from(now() / 1000).unwrap_or(0);
   let offset = offset();
   let due: Vec<(Note, Day)> = STATE.with_borrow_mut(|state| {
      state
         .notes
         .iter_mut()
         .filter_map(|note| {
            let day = logic::due(note, at, offset)?;
            note.reminded = Some(day);
            Some((note.clone(), day))
         })
         .collect()
   });
   if due.is_empty() {
      return;
   }
   store(KEY);
   let options = Options::load();
   for (note, day) in due {
      let when = note.time.map(|time| logic::show_time(time, options.use_24h));
      let day = logic::near(day, today()).map_or_else(|| logic::long_date(day), str::to_owned);
      let when = when.map_or_else(|| day.clone(), |time| format!("{day} at {time}"));
      let title = format!("{} reminder", logic::category(&note.category).0);
      notify(&title, Some(&format!("{}\n{when}", logic::short(&note.text, 120))), options.sticky);
   }
}

fn show_button(options: &Options) {
   let button = (options.location == Location::Header)
      .then(|| {
         Node::create(OPEN, &Component::Button(Button {
            label:    "Calendar".to_owned(),
            icon:     Some(Icon::Mana("Calendar".to_owned())),
            style:    ButtonStyle::Icon,
            active:   false,
            disabled: false,
         }))
         .and_then(|node| title_bar::attach(&node))
         .ok()
      })
      .flatten();
   STATE.with_borrow_mut(|state| state.button = button);
}

struct Calendar;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [http],
   description: "A month calendar with notes, categories, repeats, reminders, Discord timestamps and Google Calendar, from a title bar button or /calendar",
   version: "0.2.0",
   author: "DavidHiFi",
)]
impl Plugin for Calendar {
   async fn init() -> Result<(), String> {
      let (notes, google) = (load(KEY), load(GOOGLE));
      STATE.with_borrow_mut(|state| {
         state.last_id = notes.iter().map(|note| note.id).max().unwrap_or(0);
         state.notes = notes;
         state.google = google;
      });
      show_button(&Options::load());
      let command = declare(0, "calendar", "Open your calendar", None, &[])
         .map_err(|err| format!("/calendar: {err:?}"))?;
      STATE.with_borrow_mut(|state| state.command = Some(command));
      let generation = GENERATION.get() + 1;
      GENERATION.set(generation);
      defer(REMINDERS, generation);
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      if matches!(key, OptionsKey::Location) {
         show_button(&settings);
      }
   }

   async fn command_with(_tag: u32, _arguments: Vec<Argument>, _place: Place) -> Outcome {
      open();
      Outcome::None
   }

   async fn ui_event(tag: u32, event: Event, _place: Place) {
      match (tag, event) {
         (OPEN, Event::Press) => open(),
         (ROOT, Event::Dismissed) => WINDOW.with_borrow_mut(|open| *open = None),
         (ENTRY, Event::Submit(value)) => {
            let writing = WINDOW.with_borrow(|open| open.as_ref().is_some_and(|open| open.view == View::Month));
            typed(ENTRY, value);
            if writing {
               add();
            }
         }
         (URL, Event::Submit(value)) => {
            typed(URL, value);
            sync_pressed().await;
         }
         (tag, Event::Input(value) | Event::Submit(value)) => typed(tag, value),
         (tag, Event::Press) => press(tag).await,
         _ => {}
      }
   }

   async fn deferred(tag: u32, generation: u64) {
      if tag == SYNC {
         let url = Options::load().google;
         sync_google(url, false).await;
         return;
      }
      while GENERATION.get() == generation {
         check();
         sleep(CHECK_MS).await;
      }
   }
}
