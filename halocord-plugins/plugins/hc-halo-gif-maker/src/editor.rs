//! The "Make GIF" window: the picture on the left, the caption, bubble and size on the right, and
//! Send and Export under them. A plugin can only show pictures that have an address, so the left
//! side is the picture itself at the size chosen, and the GIF is made when Send or Export asks.

use std::cell::RefCell;

use ab_glyph::FontVec;

use crate::{
   Hook,
   captions::{
      Layer,
      Tip,
      bubble,
      strip,
   },
   deliver,
   exports::sunbird::plugin::ui_handler::Event,
   log,
   logic,
   making::{
      MOST_FRAMES,
      Maker,
      Moving,
   },
   sunbird::plugin::{
      host::{
         current_user,
         sleep,
      },
      http::{
         Method,
         Request,
         fetch,
      },
      json::Value,
      storage,
      types::Place,
      ui::{
         Align,
         Button,
         ButtonStyle,
         Component,
         Dialog,
         DialogSize,
         Image,
         Input,
         InputStyle,
         Mounted,
         Node,
         Select,
         SelectEntry,
         Slider,
         SliderMark,
         Space,
         Stack,
         Text,
         TextStyle,
         UiError,
         current_place,
         open_dialog,
         save_file,
         toast,
      },
   },
};

const LAST: &str = "last";
const FONTS: &str = "https://fonts.google.com/$rpc/fonts.fe.catalog.actions.metadata.MetadataService/FontSearch";
const FONTS_ASKED: &str = r#"[["",null,null,null,null,null,1],[5],null,400]"#;
/// The most room the preview takes.
const PREVIEW: (u32, u32) = (320, 320);

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
   None,
   Caption,
   Bubble,
}

impl Mode {
   const ALL: [(Self, Hook, &'static str, &'static str); 3] = [
      (Self::None, Hook::ModeNone, "none", "None"),
      (Self::Caption, Hook::ModeCaption, "caption", "Caption"),
      (Self::Bubble, Hook::ModeBubble, "speechbubble", "Bubble"),
   ];

   fn name(self) -> &'static str {
      Self::ALL.iter().find(|(mode, ..)| *mode == self).map_or("none", |(_, _, name, _)| name)
   }
}

/// Everything the window sets.
#[derive(Clone, PartialEq)]
struct Choices {
   width:  u32,
   height: u32,
   mode:   Mode,
   text:   String,
   size:   f32,
   font:   String,
   tip:    Tip,
}

impl Default for Choices {
   fn default() -> Self {
      Self {
         width:  256,
         height: 256,
         mode:   Mode::None,
         text:   String::new(),
         size:   40.0,
         font:   "Arial".to_owned(),
         tip:    Tip { across: 80.0, down: 80.0, base: 0.1 },
      }
   }
}

#[expect(clippy::cast_possible_truncation, reason = "small screen measures")]
const fn short(value: f64) -> f32 {
   value as f32
}

impl Choices {
   /// The last ones used. The tip always starts at its own place.
   fn last() -> Self {
      let mut choices = Self::default();
      let Some(saved) = storage::get(LAST).and_then(|text| Value::parse(&text)) else {
         return choices;
      };
      let number = |key: &str| saved.get(key).and_then(|value| value.number());
      let words = |key: &str| saved.get(key).and_then(|value| value.text());
      if let Some(width) = number("width") {
         choices.width = logic::side(&width.to_string());
      }
      if let Some(height) = number("height") {
         choices.height = logic::side(&height.to_string());
      }
      if let Some(name) = words("mode")
         && let Some((mode, ..)) = Mode::ALL.iter().find(|(_, _, saved, _)| *saved == name)
      {
         choices.mode = *mode;
      }
      if let Some(text) = words("text") {
         choices.text = text;
      }
      if let Some(size) = number("size") {
         choices.size = short(size).clamp(10.0, 100.0);
      }
      if let Some(font) = words("font").filter(|font| logic::font_name(font)) {
         choices.font = font;
      }
      if let Some(base) = number("tipBase") {
         choices.tip.base = short(base).clamp(0.0, 0.8);
      }
      choices
   }

   fn save(&self) {
      let text = format!(
         "{{\"width\":{},\"height\":{},\"mode\":\"{}\",\"text\":{},\"size\":{},\"font\":{},\"tipBase\":{}}}",
         self.width,
         self.height,
         self.mode.name(),
         logic::quoted(&self.text),
         self.size,
         logic::quoted(&self.font),
         self.tip.base
      );
      if storage::set(LAST, &text).is_err() {
         log("couldn't keep the editor's last choices");
      }
   }
}

/// A finished GIF and the choices it was made with.
#[derive(Clone)]
struct Made {
   from:  Choices,
   bytes: Vec<u8>,
}

struct Editor {
   _dialog:  Mounted,
   /// Which opening this is, so work begun for a closed window stops.
   id:       u32,
   url:      String,
   channel:  Option<u64>,
   account:  Option<u64>,
   choices:  Choices,
   /// The picture as fetched.
   file:     Option<Vec<u8>>,
   made:     Option<Made>,
   working:  bool,
   picture:  Node,
   above:    Node,
   status:   Node,
   modes:    Vec<(Mode, Node)>,
   /// Holds the chosen mode's controls, which `section` is.
   holder:   Node,
   section:  Option<Node>,
   size:     Option<Node>,
   base:     Option<Node>,
   across:   Option<Node>,
   down:     Option<Node>,
   width:    Node,
   height:   Node,
   send:     Node,
   export:   Node,
}

thread_local! {
   static EDITOR: RefCell<Option<Editor>> = const { RefCell::new(None) };
   static OPENED: RefCell<u32> = const { RefCell::new(0) };
   /// Google's fonts as (family, shown name), once fetched.
   static FAMILIES: RefCell<Vec<(String, String)>> = const { RefCell::new(Vec::new()) };
}

fn with<T>(id: u32, act: impl FnOnce(&mut Editor) -> T) -> Option<T> {
   EDITOR.with_borrow_mut(|editor| editor.as_mut().filter(|editor| editor.id == id).map(act))
}

fn stack(gap: Space) -> Stack {
   Stack { gap, align: Align::Stretch, wrap: false }
}

fn words(value: &str, style: TextStyle) -> Component {
   Component::Text(Text { value: value.to_owned(), style, color: None })
}

fn button(label: &str, style: ButtonStyle, disabled: bool) -> Component {
   Component::Button(Button { label: label.to_owned(), icon: None, style, active: false, disabled })
}

const fn mode_style(chosen: bool) -> ButtonStyle {
   if chosen { ButtonStyle::Primary } else { ButtonStyle::Secondary }
}

fn field(initial: &str, placeholder: &str) -> Component {
   Component::Input(Input {
      initial:     initial.to_owned(),
      placeholder: placeholder.to_owned(),
      style:       InputStyle::Plain,
      multiline:   false,
   })
}

fn preview(url: &str, choices: &Choices) -> Component {
   let (width, height) = logic::shown(choices.width, choices.height, PREVIEW.0, PREVIEW.1);
   Component::Image(Image { url: url.to_owned(), width, height })
}

/// The line over the preview: the caption's words, or where the bubble will go.
fn above(choices: &Choices) -> String {
   match choices.mode {
      Mode::Caption => choices.text.clone(),
      Mode::Bubble => "The bubble is drawn when you export or send.".to_owned(),
      Mode::None => String::new(),
   }
}

fn size_label(size: f32) -> String {
   format!("Font size: {size:.2}px")
}

fn base_label(base: f32) -> String {
   format!("Tip Base: {:.0}%", base * 100.0)
}

fn across_label(tip: Tip) -> String {
   format!("Tip from the left: {:.0}px", tip.across)
}

fn down_label(tip: Tip) -> String {
   format!("Tip from the top: {:.0}px", tip.down)
}

#[expect(clippy::cast_precision_loss, reason = "sides are at most 1024")]
const fn real(value: u32) -> f32 {
   value as f32
}

fn marks(at: &[u8]) -> Vec<SliderMark> {
   at.iter()
      .map(|value| SliderMark { value: f32::from(*value), label: Some(value.to_string()) })
      .collect()
}

fn font_select(chosen: &str) -> Result<Node, UiError> {
   let entries: Vec<SelectEntry> = FAMILIES.with_borrow(|families| {
      families
         .iter()
         .map(|(family, shown)| SelectEntry { value: family.clone(), label: shown.clone() })
         .collect()
   });
   if entries.is_empty() {
      return Node::create(Hook::Window.into(), &words("Loading fonts...", TextStyle::Muted));
   }
   // Arial is what a new caption starts with and isn't one of Google's.
   let mut all = vec![SelectEntry { value: "Arial".to_owned(), label: "Arial".to_owned() }];
   all.extend(entries);
   Node::create_select(Hook::Font.into(), &Select { entries: all, selected: Some(chosen.to_owned()) })
}

impl Editor {
   /// Puts the chosen mode's controls in place of the last ones.
   fn show_section(&mut self) -> Result<(), UiError> {
      if let Some(old) = self.section.take() {
         self.holder.remove(&old);
      }
      (self.size, self.base, self.across, self.down) = (None, None, None, None);
      let window: u32 = Hook::Window.into();
      let label = |text: &str| Node::create(window, &words(text, TextStyle::Label));
      let section = Node::create(window, &Component::Column(stack(Space::Sm)))?;
      let tip = self.choices.tip;
      match self.choices.mode {
         Mode::None => return Ok(()),
         Mode::Caption => {
            section.insert(&label("Text")?, None);
            let text = field(&self.choices.text, "Enter caption...");
            section.insert(&Node::create(Hook::Caption.into(), &text)?, None);
            section.insert(&label("Font")?, None);
            section.insert(&font_select(&self.choices.font)?, None);
            let size = label(&size_label(self.choices.size))?;
            section.insert(&size, None);
            let slider = Slider {
               min:   10.0,
               max:   100.0,
               step:  1.0,
               value: self.choices.size,
               marks: marks(&[10, 20, 30, 40, 50, 60, 70, 80, 90, 100]),
            };
            section.insert(&Node::create_slider(Hook::Size.into(), &slider)?, None);
            self.size = Some(size);
         },
         Mode::Bubble => {
            let track = |hook: Hook, max: f32, step: f32, value: f32| {
               let slider = Slider { min: 0.0, max, step, value: value.min(max), marks: Vec::new() };
               Node::create_slider(hook.into(), &slider)
            };
            let across = label(&across_label(tip))?;
            section.insert(&across, None);
            section.insert(&track(Hook::Across, real(self.choices.width), 1.0, tip.across)?, None);
            let down = label(&down_label(tip))?;
            section.insert(&down, None);
            section.insert(&track(Hook::Down, real(self.choices.height), 1.0, tip.down)?, None);
            let base = label(&base_label(tip.base))?;
            section.insert(&base, None);
            section.insert(&track(Hook::Base, 80.0, 1.0, tip.base * 100.0)?, None);
            (self.base, self.across, self.down) = (Some(base), Some(across), Some(down));
         },
      }
      self.holder.insert(&section, None);
      self.section = Some(section);
      Ok(())
   }

   fn show_above(&self) {
      let _ = self.above.update(&words(&above(&self.choices), TextStyle::Body));
   }

   fn say(&self, text: &str) {
      let _ = self.status.update(&words(text, TextStyle::Muted));
   }

   /// Greys out Send and Export while a GIF is being made.
   fn work(&mut self, working: bool) {
      self.working = working;
      let _ = self.send.update(&button("Send", ButtonStyle::Primary, working));
      let _ = self.export.update(&button("Export", ButtonStyle::Secondary, working));
   }

   fn resized(&mut self) {
      let _ = self.picture.update(&preview(&self.url, &self.choices));
      let tip = &mut self.choices.tip;
      tip.across = tip.across.min(real(self.choices.width));
      tip.down = tip.down.min(real(self.choices.height));
      // The tip's sliders end at the picture's edges.
      if self.choices.mode == Mode::Bubble
         && let Err(err) = self.show_section()
      {
         log(&format!("couldn't redraw the bubble's sliders ({})", err.name()));
      }
   }

   fn pick(&mut self, mode: Mode) {
      self.choices.mode = mode;
      for ((mode, node), (_, _, _, label)) in self.modes.iter().zip(Mode::ALL) {
         let _ = node.update(&button(label, mode_style(*mode == self.choices.mode), false));
      }
      self.show_above();
      if let Err(err) = self.show_section() {
         self.say(&format!("Those controls couldn't be shown ({})", err.name()));
      }
   }
}

/// Opens the window for the picture at `url`, whose own size is `size` when Discord gave it.
pub async fn open(url: String, size: Option<(u32, u32)>) {
   // Dropping the last window closes it.
   drop(EDITOR.take());
   let mut choices = Choices::last();
   if let Some((width, height)) = size {
      choices.width = width;
      choices.height = height;
   }
   let id = OPENED.with_borrow_mut(|opened| {
      *opened = opened.wrapping_add(1);
      *opened
   });
   match build(id, url, choices) {
      Ok(editor) => EDITOR.set(Some(editor)),
      Err(err) => {
         toast(&format!("GIF maker couldn't open ({})", err.name()));
         return;
      },
   }
   with(id, |editor| editor.pick(editor.choices.mode));
   if size.is_none() {
      measure(id).await;
   }
   if FAMILIES.with_borrow(Vec::is_empty) {
      match families().await {
         Ok(found) => {
            FAMILIES.set(found);
            with(id, |editor| {
               if editor.choices.mode == Mode::Caption {
                  let mode = editor.choices.mode;
                  editor.pick(mode);
               }
            });
         },
         Err(reason) => {
            log(&format!("the font list: {reason}"));
            with(id, |editor| {
               editor.say("The font list didn't load, so captions keep the font they have.");
            });
         },
      }
   }
}

fn build(id: u32, url: String, choices: Choices) -> Result<Editor, UiError> {
   let window: u32 = Hook::Window.into();
   let make = |component: &Component| Node::create(window, component);
   let root = make(&Component::Row(Stack { gap: Space::Lg, align: Align::Start, wrap: false }))?;

   let left = make(&Component::Column(Stack { gap: Space::Sm, align: Align::Center, wrap: false }))?;
   let above = make(&words(&above(&choices), TextStyle::Body))?;
   let picture = make(&preview(&url, &choices))?;
   let status = make(&words("", TextStyle::Muted))?;
   for node in [&above, &picture, &status] {
      left.insert(node, None);
   }
   root.insert(&left, None);

   let right = make(&Component::Column(stack(Space::Md)))?;
   right.insert(&make(&words("Captions", TextStyle::Heading))?, None);
   let row = make(&Component::Row(stack(Space::Sm)))?;
   let mut modes = Vec::new();
   for (mode, hook, _, label) in Mode::ALL {
      let style = mode_style(mode == choices.mode);
      let node = Node::create(hook.into(), &button(label, style, false))?;
      row.insert(&node, None);
      modes.push((mode, node));
   }
   right.insert(&row, None);
   let holder = make(&Component::Column(stack(Space::Sm)))?;
   right.insert(&holder, None);
   right.insert(&make(&words("Dimensions", TextStyle::Heading))?, None);
   let sides = make(&Component::Row(stack(Space::Md)))?;
   let side = |hook: Hook, name: &str, value: u32| {
      let column = make(&Component::Column(stack(Space::Xs)))?;
      column.insert(&make(&words(name, TextStyle::Label))?, None);
      let input = Node::create(hook.into(), &field(&value.to_string(), name))?;
      column.insert(&input, None);
      sides.insert(&column, None);
      Ok::<Node, UiError>(input)
   };
   let width = side(Hook::Width, "Width", choices.width)?;
   let height = side(Hook::Height, "Height", choices.height)?;
   right.insert(&sides, None);
   root.insert(&right, None);

   let footer = make(&Component::Row(Stack { gap: Space::Sm, align: Align::End, wrap: false }))?;
   let export = Node::create(Hook::Export.into(), &button("Export", ButtonStyle::Secondary, false))?;
   let send = Node::create(Hook::Send.into(), &button("Send", ButtonStyle::Primary, false))?;
   footer.insert(&export, None);
   footer.insert(&send, None);
   let dialog = Dialog { title: "Make GIF".to_owned(), subtitle: None, size: DialogSize::Large };
   Ok(Editor {
      _dialog: open_dialog(&dialog, &root, Some(&footer))?,
      id,
      url,
      channel: current_place().channel,
      account: current_user(),
      choices,
      file: None,
      made: None,
      working: false,
      picture,
      above,
      status,
      modes,
      holder,
      section: None,
      size: None,
      base: None,
      across: None,
      down: None,
      width,
      height,
      send,
      export,
   })
}

/// Sizes the window to a picture Discord gave no size for.
async fn measure(id: u32) {
   let Ok(file) = file(id).await else {
      // Send and Export say why when they need the picture.
      return;
   };
   let Some((width, height)) = Moving::size(&file) else {
      return;
   };
   let (width, height) = crate::fitted(width, height);
   with(id, |editor| {
      (editor.choices.width, editor.choices.height) = (width, height);
      editor.width.set_input(&width.to_string());
      editor.height.set_input(&height.to_string());
      editor.resized();
   });
}

async fn get(url: &str) -> Result<Vec<u8>, String> {
   let request =
      Request { method: Method::Get, url: url.to_owned(), headers: Vec::new(), body: None };
   match fetch(request).await {
      Ok(response) if (200..300).contains(&response.status) => Ok(response.body),
      Ok(response) => Err(format!("the server answered {}", response.status)),
      Err(err) => Err(format!("{err:?}")),
   }
}

/// The window's picture, fetched once.
async fn file(id: u32) -> Result<Vec<u8>, String> {
   let (url, kept) =
      with(id, |editor| (editor.url.clone(), editor.file.clone())).ok_or("the window closed")?;
   if let Some(kept) = kept {
      return Ok(kept);
   }
   let bytes = get(&url).await.map_err(|err| format!("the picture didn't load ({err})"))?;
   with(id, |editor| editor.file = Some(bytes.clone()));
   Ok(bytes)
}

/// Google's font list, as GifMaker asked for it.
async fn families() -> Result<Vec<(String, String)>, String> {
   let request = Request {
      method:  Method::Post,
      url:     FONTS.to_owned(),
      headers: vec![
         ("content-type".to_owned(), "application/json+protobuf".to_owned()),
         ("x-user-agent".to_owned(), "grpc-web-javascript/0.1".to_owned()),
      ],
      body:    Some(FONTS_ASKED.as_bytes().to_vec()),
   };
   let response = fetch(request).await.map_err(|err| format!("{err:?}"))?;
   if !(200..300).contains(&response.status) {
      return Err(format!("the server answered {}", response.status));
   }
   let text = String::from_utf8_lossy(&response.body);
   let answer = Value::parse(&text).ok_or("the answer wasn't JSON")?;
   let rows = answer.items().into_iter().nth(1).map(|rows| rows.items()).unwrap_or_default();
   let mut found: Vec<(String, String)> = rows
      .into_iter()
      .filter_map(|row| {
         let font = row.items().into_iter().nth(1)?.items();
         let family = font.first()?.text()?;
         let shown = font.get(1).and_then(|name| name.text()).unwrap_or_else(|| family.clone());
         (logic::font_name(&family) && logic::font_name(&shown)).then_some((family, shown))
      })
      .collect();
   if found.is_empty() {
      return Err("the answer had no fonts".to_owned());
   }
   found.sort();
   found.dedup_by(|a, b| a.0 == b.0);
   Ok(found)
}

async fn font(family: &str) -> Result<FontVec, String> {
   let failed = |err: String| format!("the font {family} didn't load ({err})");
   let sheet = get(&logic::font_sheet(family)).await.map_err(failed)?;
   let sheet = String::from_utf8_lossy(&sheet).into_owned();
   let address = logic::font_file(&sheet).ok_or_else(|| failed("no file for it".to_owned()))?;
   let bytes = get(address).await.map_err(failed)?;
   FontVec::try_from_vec(bytes).map_err(|err| failed(err.to_string()))
}

/// The GIF for the window's choices, made now unless they haven't changed since the last one.
async fn make(id: u32) -> Result<Vec<u8>, String> {
   const CLOSED: &str = "the window closed";
   let (choices, made) =
      with(id, |editor| (editor.choices.clone(), editor.made.clone())).ok_or(CLOSED)?;
   if let Some(made) = made.filter(|made| made.from == choices) {
      return Ok(made.bytes);
   }
   with(id, |editor| editor.say("Generating GIF..."));
   let (width, height) = (choices.width, choices.height);
   let layer = match choices.mode {
      Mode::Caption if !choices.text.is_empty() => {
         let font = font(&choices.font).await?;
         strip(&font, &choices.text, choices.size, width).map_or(Layer::None, Layer::Strip)
      },
      Mode::Bubble => Layer::Bubble(bubble(width, height, choices.tip)),
      _ => Layer::None,
   };
   let mut moving = Moving::open(file(id).await?)?;
   // The pictures come at their final size, so nothing here is shrunk again.
   let mut maker = Maker::new(u32::MAX, u32::MAX, 33);
   for at in 1..=MOST_FRAMES {
      let Some(next) = moving.next(width, height) else {
         break;
      };
      let (picture, delay) = next?;
      // Each wait hands the CPU back to Sunbird, which stops plugin code that runs 5 s straight.
      sleep(1).await;
      maker.push_for(&layer.on(picture), delay)?;
      with(id, |editor| editor.say(&format!("Generating GIF... frame {at}"))).ok_or(CLOSED)?;
      sleep(1).await;
   }
   let (bytes, wide, tall) = maker.finish()?;
   with(id, |editor| {
      editor.say(&format!("{wide} by {tall}, {}", logic::size(bytes.len())));
      editor.made = Some(Made { from: choices, bytes: bytes.clone() });
   })
   .ok_or(CLOSED)?;
   Ok(bytes)
}

/// Makes the GIF, then sends it or saves it.
async fn finish(id: u32, sending: bool) {
   let started = with(id, |editor| {
      if editor.working {
         return false;
      }
      // What was typed may be out of range, so show the sides the GIF gets.
      editor.width.set_input(&editor.choices.width.to_string());
      editor.height.set_input(&editor.choices.height.to_string());
      editor.choices.save();
      editor.work(true);
      true
   });
   if started != Some(true) {
      return;
   }
   let result = match make(id).await {
      Ok(gif) if sending => send(id, &gif).await,
      Ok(gif) => save(gif).await,
      Err(reason) => Err(reason),
   };
   match result {
      Ok(done) => {
         toast(done);
         if sending {
            EDITOR.with_borrow_mut(|editor| {
               drop(editor.take_if(|editor| editor.id == id));
            });
         } else {
            with(id, |editor| editor.work(false));
         }
      },
      Err(reason) => {
         // Closing the window is how it is stopped, so that needs no message.
         with(id, |editor| {
            log(&reason);
            editor.work(false);
            editor.say(&format!("No GIF: {reason}"));
         });
      },
   }
}

async fn send(id: u32, gif: &[u8]) -> Result<&'static str, String> {
   let (channel, account) =
      with(id, |editor| (editor.channel, editor.account)).ok_or("the window closed")?;
   let channel = channel.ok_or("open the chat to send it to first")?;
   let here = || {
      with(id, |_| ()).is_some()
         && current_place().channel == Some(channel)
         && current_user() == account
   };
   if !here() {
      return Err("you left the chat, so nothing was sent".to_owned());
   }
   with(id, |editor| editor.say("Sending..."));
   deliver(channel, gif, "", here).await?;
   Ok("Sent the GIF.")
}

async fn save(gif: Vec<u8>) -> Result<&'static str, String> {
   match save_file("export.gif".to_owned(), gif).await {
      Ok(true) => Ok("Saved the GIF."),
      Ok(false) => Ok("The GIF wasn't saved."),
      Err(err) => Err(format!("it couldn't be saved ({})", err.name())),
   }
}

pub async fn ui_event(tag: Hook, event: Event, _place: Place) {
   let Some(id) = EDITOR.with_borrow(|editor| editor.as_ref().map(|editor| editor.id)) else {
      return;
   };
   match (tag, event) {
      (Hook::Send, Event::Press) => finish(id, true).await,
      (Hook::Export, Event::Press) => finish(id, false).await,
      (Hook::Window, Event::Dismissed) => {
         if let Some(editor) = EDITOR.take() {
            editor.choices.save();
         }
      },
      (_, Event::Press) => {
         if let Some((mode, ..)) = Mode::ALL.iter().find(|(_, hook, ..)| *hook == tag) {
            with(id, |editor| editor.pick(*mode));
         }
      },
      (Hook::Width | Hook::Height, Event::Submit(value)) => {
         let side = logic::side(&value);
         with(id, |editor| {
            let input = if tag == Hook::Width { &editor.width } else { &editor.height };
            input.set_input(&side.to_string());
         });
         typed(id, tag, &value);
      },
      (_, Event::Input(value)) => typed(id, tag, &value),
      _ => {},
   }
}

/// Takes in a control's new value.
fn typed(id: u32, tag: Hook, value: &str) {
   let number = value.trim().parse::<f32>().ok().filter(|number| number.is_finite());
   with(id, |editor| {
      let label = |node: &Option<Node>, text: String| {
         if let Some(node) = node {
            let _ = node.update(&words(&text, TextStyle::Label));
         }
      };
      match (tag, number) {
         (Hook::Width, _) => {
            editor.choices.width = logic::side(value);
            editor.resized();
         },
         (Hook::Height, _) => {
            editor.choices.height = logic::side(value);
            editor.resized();
         },
         (Hook::Caption, _) => {
            value.clone_into(&mut editor.choices.text);
            editor.show_above();
         },
         (Hook::Font, _) if logic::font_name(value) => value.clone_into(&mut editor.choices.font),
         (Hook::Size, Some(size)) => {
            editor.choices.size = size.clamp(10.0, 100.0);
            label(&editor.size, size_label(editor.choices.size));
         },
         (Hook::Base, Some(base)) => {
            editor.choices.tip.base = (base / 100.0).clamp(0.0, 0.8);
            label(&editor.base, base_label(editor.choices.tip.base));
         },
         (Hook::Across, Some(across)) => {
            editor.choices.tip.across = across;
            label(&editor.across, across_label(editor.choices.tip));
         },
         (Hook::Down, Some(down)) => {
            editor.choices.tip.down = down;
            label(&editor.down, down_label(editor.choices.tip));
         },
         _ => {},
      }
   });
}
