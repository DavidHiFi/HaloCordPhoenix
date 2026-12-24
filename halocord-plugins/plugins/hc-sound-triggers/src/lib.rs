//! Sound Triggers (`TestCord`'s SoundTriggers): plays a sound for each match of your patterns in
//! the open chat. The host plays one sound at a time and doesn't say when it ends, so each waits as
//! long as the last file runs. It shows one dialog at a time, so the edit and import windows take
//! the list's place and closing them brings it back.

mod logic;
#[path = "../../shared/window.rs"]
mod window;

use std::{
   cell::RefCell,
   collections::{
      HashMap,
      VecDeque,
   },
};

use exports::sunbird::plugin::ui_handler::Event as Press;
use hcs_logic::{
   audio::duration_ms,
   json,
};
use logic::Trigger;
use sunbird::plugin::{
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::{
      current_user,
      defer,
      sleep,
   },
   http::{
      Method,
      Request,
      fetch,
   },
   json::{
      Kind,
      Value,
   },
   log::{
      Level,
      write,
   },
   regex::{
      Pattern,
      PatternFlags,
   },
   settings::{
      self,
      Kind as SettingKind,
      Spec,
      SwitchSpec,
      Value as SettingValue,
   },
   types::Place,
   ui::{
      Button,
      ButtonStyle,
      Choice as Row,
      Component,
      DialogSize,
      Mounted,
      Node,
      Slider,
      Space,
      Text,
      TextStyle,
      UiError,
      choose,
      copy,
      current_place,
      play_sound,
      toast,
   },
};
use sunbird_sdk::Event;
use window::{
   Area,
   Made,
   QUIET,
   button,
   column,
   divider,
   grid,
   input,
   row,
   scroll,
   tagged_column,
   text,
   toggle,
};

const PLAY: u32 = 0;

const LIST: u32 = 1;
const EDITOR: u32 = 2;
const IMPORT: u32 = 3;
const NEW: u32 = 4;
const OPEN_IMPORT: u32 = 5;
const EXPORT: u32 = 6;
const PATTERN: u32 = 7;
const ADD: u32 = 8;
const CASE: u32 = 9;
const SOUND: u32 = 10;
const VOLUME: u32 = 11;
const SAVE: u32 = 12;
const CANCEL: u32 = 13;
const PASTED: u32 = 14;
const OVERWRITE: u32 = 15;
const MERGE: u32 = 16;

/// Buttons on a row of a list: one of these plus the row's number.
const EDIT: u32 = 10_000;
const DELETE: u32 = 20_000;
const REMOVE: u32 = 30_000;
const LAST: u32 = 40_000;

/// Sounds waiting to play. One message can match any number of times.
const MOST_WAITING: usize = 50;

struct Compiled {
   pattern: Pattern,
   sound:   String,
   volume:  u8,
}

#[derive(Default)]
struct Player {
   source:   String,
   compiled: Vec<Compiled>,
   files:    HashMap<String, Vec<u8>>,
   waiting:  VecDeque<(String, u8)>,
   playing:  bool,
}

struct Editor {
   _dialog:  Mounted,
   /// The row being edited, or `None` for a new trigger.
   index:    Option<usize>,
   first:    Trigger,
   trigger:  Trigger,
   typed:    String,
   entry:    Node,
   patterns: Area,
   volume:   Node,
   save:     Node,
}

enum Window {
   List { _dialog: Mounted, rows: Area },
   Editor(Box<Editor>),
   Import { _dialog: Mounted, typed: String },
}

thread_local! {
   static HOOK: RefCell<Option<Subscription>> = const { RefCell::new(None) };
   static PLAYER: RefCell<Player> = RefCell::new(Player::default());
   static WINDOW: RefCell<Option<Window>> = const { RefCell::new(None) };
}

fn page() -> Vec<Spec> {
   let spec = |key: &str, title: &str, description: &str, kind| Spec {
      key: key.to_owned(),
      title: title.to_owned(),
      description: Some(description.to_owned()),
      kind,
   };
   let on = || SettingKind::Switch(SwitchSpec { default: true, holds: None });
   vec![
      spec(
         "manage",
         "Sound triggers",
         "Add, edit, import or export your triggers",
         SettingKind::Button(None),
      ),
      spec(
         "triggers",
         "Saved triggers",
         "The same list as text. The window above fills this in",
         SettingKind::Text("[]".to_owned()),
      ),
      spec(
         "onlyInOpenChat",
         "Only the open chat",
         "Only play sounds for messages in the chat you are reading",
         on(),
      ),
      spec(
         "ownMessages",
         "Your own messages too",
         "Play sounds for words in messages you sent yourself",
         on(),
      ),
   ]
}

fn on(key: &str) -> bool {
   matches!(settings::get(key), SettingValue::Switch(true))
}

fn source() -> String {
   if let SettingValue::Text(text) = settings::get("triggers") { text } else { String::new() }
}

/// The triggers in a JSON list, or `None` when any part of it isn't one.
fn parse(text: &str) -> Option<Vec<Trigger>> {
   let list = Value::parse(text).filter(|value| value.kind() == Kind::Array)?;
   list
      .items()
      .iter()
      .map(|one| {
         let patterns = one.get("patterns").filter(|value| value.kind() == Kind::Array)?;
         Some(Trigger {
            patterns:       patterns.items().iter().map(Value::text).collect::<Option<_>>()?,
            sound:          one.get("sound")?.text()?,
            volume:         one.get("volume").and_then(|value| value.number()).unwrap_or(0.5),
            case_sensitive: one
               .get("caseSensitive")
               .and_then(|value| value.boolean())
               .unwrap_or(false),
         })
      })
      .collect()
}

fn saved() -> Vec<Trigger> {
   parse(&source()).unwrap_or_default()
}

fn written(triggers: &[Trigger]) -> String {
   json::array(triggers.iter().map(|one| {
      json::object([
         ("patterns", json::array(one.patterns.iter().map(|pattern| json::string(pattern)))),
         ("sound", json::string(&one.sound)),
         ("volume", format!("{}", f64::from(logic::percent(one.volume)) / 100.0)),
         ("caseSensitive", one.case_sensitive.to_string()),
      ])
   }))
}

fn save(triggers: &[Trigger]) -> bool {
   let done = settings::set("triggers", &SettingValue::Text(written(triggers)));
   if !done {
      toast("Your sound triggers could not be saved.");
   }
   done
}

/// The patterns as one regular expression. One that isn't valid, like `:(`, matches as plain text.
fn compile(trigger: &Trigger) -> Option<Pattern> {
   let mut flags = PatternFlags::GLOBAL;
   if !trigger.case_sensitive {
      flags |= PatternFlags::IGNORE_CASE;
   }
   if trigger.patterns.is_empty() {
      return None;
   }
   Pattern::parse(&trigger.patterns.join("|"), flags).ok().or_else(|| {
      let safe: Vec<String> = trigger
         .patterns
         .iter()
         .map(|one| {
            if Pattern::parse(one, flags).is_ok() {
               one.clone()
            } else {
               logic::escape(one)
            }
         })
         .collect();
      Pattern::parse(&safe.join("|"), flags).ok()
   })
}

/// Lines up a sound for every match, in the order they stand in the message.
fn line_up(content: &str) {
   let source = source();
   let start = PLAYER.with_borrow_mut(|player| {
      if player.source != source {
         player.compiled = parse(&source)
            .unwrap_or_default()
            .iter()
            .filter_map(|one| {
               Some(Compiled {
                  pattern: compile(one)?,
                  sound:   one.sound.trim().to_owned(),
                  volume:  logic::percent(one.volume),
               })
            })
            .collect();
         let used = &player.compiled;
         player.files.retain(|url, _| used.iter().any(|one| one.sound == *url));
         player.source = source;
      }
      let mut hits: Vec<(u32, &Compiled)> = Vec::new();
      for one in &player.compiled {
         let found = one.pattern.find(content);
         let whole = found.iter().filter(|hit| hit.whole.end > hit.whole.start);
         hits.extend(whole.map(|hit| (hit.whole.start, one)));
      }
      hits.sort_by_key(|(at, _)| *at);
      let room = MOST_WAITING.saturating_sub(player.waiting.len());
      let next = hits.into_iter().take(room);
      player.waiting.extend(next.map(|(_, one)| (one.sound.clone(), one.volume)));
      let start = !player.playing && !player.waiting.is_empty();
      player.playing |= start;
      start
   });
   if start {
      defer(PLAY, 0);
   }
}

async fn file(url: &str) -> Option<Vec<u8>> {
   if let Some(bytes) = PLAYER.with_borrow(|player| player.files.get(url).cloned()) {
      return Some(bytes);
   }
   let answer = fetch(Request {
      method:  Method::Get,
      url:     url.to_owned(),
      headers: Vec::new(),
      body:    None,
   })
   .await;
   match answer {
      Ok(reply) if reply.status == 200 && !reply.body.is_empty() => {
         PLAYER.with_borrow_mut(|player| player.files.insert(url.to_owned(), reply.body.clone()));
         Some(reply.body)
      }
      Ok(reply) => {
         write(Level::Warn, &format!("hc-sound-triggers: {url} said {}", reply.status));
         None
      }
      Err(err) => {
         write(Level::Warn, &format!("hc-sound-triggers: {url} failed: {err:?}"));
         None
      }
   }
}

async fn play() {
   while let Some((url, volume)) = PLAYER.with_borrow_mut(|player| {
      let next = player.waiting.pop_front();
      player.playing = next.is_some();
      next
   }) {
      let Some(bytes) = file(&url).await else {
         continue;
      };
      if let Err(err) = play_sound(Some(&bytes), volume) {
         write(Level::Warn, &format!("hc-sound-triggers: could not play {url}: {}", err.name()));
         continue;
      }
      if PLAYER.with_borrow(|player| !player.waiting.is_empty()) {
         let length = duration_ms(&bytes).unwrap_or(1000).min(60_000);
         sleep(u32::try_from(length).unwrap_or(1000)).await;
      }
   }
}

/// The triggers as rows, with their buttons in a column of their own so long links can't push them.
fn rows() -> Made {
   let triggers = saved();
   if triggers.is_empty() {
      return text("No Triggers.", TextStyle::Muted);
   }
   let mut cells = Vec::new();
   for (tag, trigger) in (0_u32..REMOVE - DELETE).zip(&triggers) {
      let patterns = logic::clip(&trigger.patterns.join(", "), 90);
      cells.push(column(Space::None, vec![text(&patterns, TextStyle::Body)?])?);
      let sound = logic::clip(&trigger.sound, 60);
      cells.push(column(Space::None, vec![text(&sound, TextStyle::Muted)?])?);
      cells.push(column(Space::None, vec![row(Space::Sm, vec![
         button(EDIT + tag, "Edit", ButtonStyle::Secondary)?,
         button(DELETE + tag, "Delete", ButtonStyle::Danger)?,
      ])?])?);
   }
   grid(Some(360), 3, cells)
}

fn open_list() -> Result<Window, UiError> {
   let rows = Area::new(rows()?)?;
   let root = tagged_column(LIST, Space::Md, vec![
      row(Space::Sm, vec![
         button(NEW, "New", ButtonStyle::Primary)?,
         button(OPEN_IMPORT, "Import", ButtonStyle::Secondary)?,
         button(EXPORT, "Export", ButtonStyle::Secondary)?,
      ])?,
      grid(None, 3, vec![
         column(Space::None, vec![text("Pattern", TextStyle::Label)?])?,
         column(Space::None, vec![text("Sound", TextStyle::Label)?])?,
      ])?,
      divider()?,
   ])?;
   root.insert(rows.node(), None);
   let dialog = window::open("Sound Triggers", DialogSize::Large, &root, None)?;
   Ok(Window::List { _dialog: dialog, rows })
}

fn pattern_rows(patterns: &[String]) -> Made {
   if patterns.is_empty() {
      return text("No text patterns defined.", TextStyle::Muted);
   }
   let mut lines = Vec::new();
   for (tag, pattern) in (0_u32..LAST - REMOVE).zip(patterns) {
      lines.push(row(Space::Sm, vec![
         button(REMOVE + tag, "Delete", ButtonStyle::Danger)?,
         text(&logic::clip(pattern, 60), TextStyle::Body)?,
      ])?);
   }
   scroll(180, lines)
}

fn save_button(new: bool, ready: bool) -> Component {
   Component::Button(Button {
      label:    if new { "Create" } else { "Save" }.to_owned(),
      icon:     None,
      style:    ButtonStyle::Primary,
      active:   false,
      disabled: !ready,
   })
}

fn volume_label(volume: f64) -> Component {
   Component::Text(Text {
      value: format!("Volume: {}%", logic::percent(volume)),
      style: TextStyle::Label,
      color: None,
   })
}

/// The buttons stand in the window and not in its footer, where Enter in the pattern box would
/// press Create as well.
fn open_editor(index: Option<usize>, trigger: Trigger) -> Result<Window, UiError> {
   let entry = input(PATTERN, "", "Add pattern", false)?;
   let patterns = Area::new(pattern_rows(&trigger.patterns)?)?;
   let volume = Node::create(QUIET, &volume_label(trigger.volume))?;
   let save = Node::create(SAVE, &save_button(index.is_none(), trigger.ready()))?;
   let root = tagged_column(EDITOR, Space::Md, Vec::new())?;
   root.insert(&text("Patterns", TextStyle::Label)?, None);
   root.insert(&entry, None);
   root.insert(&row(Space::Sm, vec![button(ADD, "Add", ButtonStyle::Secondary)?])?, None);
   root.insert(patterns.node(), None);
   root.insert(&toggle(CASE, "Case Sensitive", trigger.case_sensitive)?, None);
   root.insert(&text("Sound URL", TextStyle::Label)?, None);
   root.insert(&input(SOUND, &trigger.sound, "Enter URL", false)?, None);
   root.insert(&volume, None);
   root.insert(
      &Node::create_slider(VOLUME, &Slider {
         min:   0.0,
         max:   100.0,
         step:  1.0,
         value: f32::from(logic::percent(trigger.volume)),
         marks: Vec::new(),
      })?,
      None,
   );
   let buttons = row(Space::Sm, Vec::new())?;
   buttons.insert(&save, None);
   buttons.insert(&button(CANCEL, "Cancel", ButtonStyle::Secondary)?, None);
   root.insert(&buttons, None);
   let title = if index.is_none() { "Create Sound Trigger" } else { "Edit Sound Trigger" };
   let dialog = window::open(title, DialogSize::Medium, &root, None)?;
   Ok(Window::Editor(Box::new(Editor {
      _dialog: dialog,
      index,
      first: trigger.clone(),
      trigger,
      typed: String::new(),
      entry,
      patterns,
      volume,
      save,
   })))
}

fn open_import() -> Result<Window, UiError> {
   let root = tagged_column(IMPORT, Space::Md, vec![
      input(PASTED, "", "Paste an exported list", true)?,
      row(Space::Sm, vec![
         button(OVERWRITE, "Import (Overwrite)", ButtonStyle::Primary)?,
         button(MERGE, "Import (Merge)", ButtonStyle::Primary)?,
      ])?,
   ])?;
   let dialog = window::open("Import", DialogSize::Medium, &root, None)?;
   Ok(Window::Import { _dialog: dialog, typed: String::new() })
}

fn show(window: Result<Window, UiError>) {
   match window {
      Ok(window) => {
         // The one before is dropped after the borrow ends.
         drop(WINDOW.replace(Some(window)));
      }
      Err(err) => write(Level::Warn, &format!("hc-sound-triggers: no window: {}", err.name())),
   }
}

fn change(edit: impl FnOnce(&mut Editor) -> Result<(), UiError>) {
   WINDOW.with_borrow_mut(|window| {
      if let Some(Window::Editor(editor)) = window {
         let done = edit(editor).and_then(|()| {
            editor.save.update(&save_button(editor.index.is_none(), editor.trigger.ready()))
         });
         if let Err(err) = done {
            let name = err.name();
            write(Level::Warn, &format!("hc-sound-triggers: the window did not change: {name}"));
         }
      }
   });
}

fn add_pattern() {
   change(|editor| {
      let pattern = std::mem::take(&mut editor.typed);
      editor.entry.set_input("");
      editor.trigger.patterns.push(pattern);
      editor.patterns.swap(pattern_rows(&editor.trigger.patterns)?);
      Ok(())
   });
}

/// Saves what the edit window holds, or says why it can't.
fn save_trigger() {
   let Some((index, first, trigger)) = WINDOW.with_borrow(|window| match window {
      Some(Window::Editor(editor)) => {
         Some((editor.index, editor.first.clone(), editor.trigger.clone()))
      },
      _ => None,
   }) else {
      return;
   };
   if !trigger.ready() {
      return;
   }
   let trigger = match trigger.checked() {
      Ok(trigger) => trigger,
      Err(why) => {
         toast(why);
         return;
      }
   };
   let mut all = saved();
   if !trigger.same(&first) && all.iter().any(|one| one.same(&trigger)) {
      toast("Duplicate sound trigger.");
      return;
   }
   match index.and_then(|index| all.get_mut(index)) {
      Some(old) => *old = trigger,
      None => all.push(trigger),
   }
   if save(&all) {
      toast(if index.is_none() { "Created new sound trigger." } else { "Sound trigger saved." });
      show(open_list());
   }
}

fn import(merge: bool) {
   let Some(typed) = WINDOW.with_borrow(|window| match window {
      Some(Window::Import { typed, .. }) => Some(typed.clone()),
      _ => None,
   }) else {
      return;
   };
   let Some(triggers) = parse(&typed) else {
      toast("Invalid JSON, please try again.");
      return;
   };
   let mut triggers = match triggers.iter().map(Trigger::checked).collect::<Result<Vec<_>, _>>() {
      Ok(triggers) => triggers,
      Err(why) => {
         toast(why);
         return;
      }
   };
   if merge {
      triggers.extend(saved());
      triggers = logic::unique(triggers);
   } else if logic::unique(triggers.clone()).len() != triggers.len() {
      toast("Error: Sound triggers must be unique.");
      return;
   }
   if save(&triggers) {
      toast("Sound triggers successfully imported.");
      show(open_list());
   }
}

async fn delete(index: usize) {
   let Some(trigger) = saved().into_iter().nth(index) else {
      return;
   };
   let option = |label: &str, danger| Row { label: label.to_owned(), icon: None, danger };
   let picked = choose(
      Some("Delete Trigger".to_owned()),
      Some(format!(
         "Are you sure you want to delete this trigger?\n\nPatterns: {}\nSound URL: {}",
         logic::clip(&trigger.patterns.join(", "), 300),
         logic::clip(&trigger.sound, 200),
      )),
      vec![option("Delete", true), option("Cancel", false)],
   )
   .await;
   if picked != Some(0) {
      return;
   }
   // The list may have changed while the question stood open.
   let mut all = saved();
   if all.get(index) == Some(&trigger) {
      all.remove(index);
      save(&all);
   }
   WINDOW.with_borrow_mut(|window| {
      if let Some(Window::List { rows: area, .. }) = window {
         match rows() {
            Ok(body) => area.swap(body),
            Err(err) => write(Level::Warn, &format!("hc-sound-triggers: no list: {}", err.name())),
         }
      }
   });
}

async fn press(tag: u32) {
   match tag {
      NEW => show(open_editor(None, Trigger::empty())),
      OPEN_IMPORT => show(open_import()),
      EXPORT => {
         copy(&written(&saved()));
         toast("Sound triggers exported and copied to clipboard.");
      }
      ADD => add_pattern(),
      SAVE => save_trigger(),
      CANCEL => show(open_list()),
      OVERWRITE => import(false),
      MERGE => import(true),
      EDIT..DELETE => {
         let index = (tag - EDIT) as usize;
         if let Some(trigger) = saved().into_iter().nth(index) {
            show(open_editor(Some(index), trigger));
         }
      }
      DELETE..REMOVE => delete((tag - DELETE) as usize).await,
      REMOVE..LAST => change(|editor| {
         let index = (tag - REMOVE) as usize;
         if index < editor.trigger.patterns.len() {
            editor.trigger.patterns.remove(index);
            editor.patterns.swap(pattern_rows(&editor.trigger.patterns)?);
         }
         Ok(())
      }),
      _ => {}
   }
}

fn typed(tag: u32, value: String) {
   match tag {
      PATTERN => change(|editor| {
         editor.typed = value;
         Ok(())
      }),
      SOUND => change(|editor| {
         editor.trigger.sound = value;
         Ok(())
      }),
      VOLUME => change(|editor| {
         if let Ok(volume) = value.parse::<f64>() {
            editor.trigger.volume = volume / 100.0;
         }
         editor.volume.update(&volume_label(editor.trigger.volume))
      }),
      PASTED => WINDOW.with_borrow_mut(|window| {
         if let Some(Window::Import { typed, .. }) = window {
            *typed = value;
         }
      }),
      _ => {}
   }
}

struct SoundTriggers;

#[sunbird_sdk::plugin(
   platform: "desktop",
   grants: [gateway, http],
   description: "Chaotic plugin for mapping words and emoji to sounds",
   version: "0.2.0",
   author: "x2b",
)]
impl Plugin for SoundTriggers {
   async fn init() -> Result<(), String> {
      settings::define(&page());
      let hook = subscribe(
         0,
         Event::MessageCreate.name(),
         Filter { channel: None, guild: None, author: None },
      )
      .map_err(|err| format!("message watch: {}", err.name()))?;
      HOOK.set(Some(hook));
      Ok(())
   }

   async fn setting_pressed(key: String) {
      if key == "manage" {
         show(open_list());
      }
   }

   async fn gateway_event(_tag: u32, payload: &Payload) {
      let json = payload.json();
      let content = json.get("content").and_then(|value| value.text()).unwrap_or_default();
      if content.is_empty() {
         return;
      }
      if on("onlyInOpenChat") {
         let channel = payload.channel();
         if channel.is_none() || current_place().channel != channel {
            return;
         }
      }
      if !on("ownMessages") && payload.author().is_some() && payload.author() == current_user() {
         return;
      }
      line_up(&content);
   }

   async fn deferred(tag: u32, _id: u64) {
      if tag == PLAY {
         play().await;
      }
   }

   async fn ui_event(tag: u32, event: Press, _place: Place) {
      match (tag, event) {
         (LIST, Press::Dismissed) => drop(WINDOW.take()),
         (EDITOR | IMPORT, Press::Dismissed) => show(open_list()),
         (PATTERN, Press::Submit(value)) => {
            typed(PATTERN, value);
            add_pattern();
         }
         (CASE, Press::Toggled(on)) => change(|editor| {
            editor.trigger.case_sensitive = on;
            Ok(())
         }),
         (tag, Press::Input(value) | Press::Submit(value)) => typed(tag, value),
         (tag, Press::Press) => press(tag).await,
         _ => {}
      }
   }
}
