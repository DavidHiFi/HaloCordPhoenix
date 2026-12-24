//! The chat window: the messages, the files waiting to go, and the box you type in.

use std::cell::{
   Cell,
   RefCell,
};

use hcs_logic::{
   base64,
   json,
};

use crate::{
   Options,
   Provider,
   cache,
   complete,
   logic::{
      self,
      Line,
      Piece,
   },
   models,
   sunbird::plugin::{
      commands::pick_files,
      host::{
         current_user,
         local_offset,
         now,
      },
      json::Value,
      storage,
      ui::{
         ButtonStyle,
         DialogSize,
         Mounted,
         Node,
         Space,
         TextStyle,
         UiError,
         copy,
         toast,
      },
   },
   tasks,
   window::{
      self,
      Area,
      Made,
   },
};

pub const ROOT: u32 = 10;
pub const DRAFT: u32 = 11;
const SEND: u32 = 12;
const ATTACH: u32 = 13;
const CLEAR: u32 = 14;
const MODELS: u32 = 15;
pub const MODEL: u32 = 16;
const EARLIER: u32 = 17;
/// One tag per opening idea, per waiting file and per Copy button, counted up from here.
const IDEA: u32 = 100;
const FILE: u32 = 200;
const COPY: u32 = 1000;

const SAVED: &str = "chat";
const MOST_SAVED: usize = 100;
const MOST_FILES: usize = 5;
/// The longest answer asked for, in the service's own tokens.
const LONGEST: u32 = 1000;
/// Your question and its answer. The window opens at the top of its list, so what is older waits
/// behind a button.
const FIRST_SHOWN: usize = 2;
const MORE: usize = 10;
const RED: u32 = 0xF3_8B_A8;

const IDEAS: [&str; 3] = [
   "Explain AI transformers to me",
   "Write a poem about the night",
   "Give me 5 productivity tips",
];

/// A file picked for the next question.
struct Waiting {
   name:    String,
   /// A picture as a `data:` link, or what a text file says.
   picture: Option<String>,
   text:    String,
}

struct Open {
   _mounted: Mounted,
   head:     Area,
   chat:     Area,
   files:    Area,
   entry:    Node,
}

#[derive(Default)]
struct State {
   open:    Option<Open>,
   lines:   Vec<Line>,
   loaded:  bool,
   waiting: Vec<Waiting>,
   draft:   String,
   shown:   usize,
   /// The models the service offered, once they were asked for.
   models:  Vec<String>,
   me:      Option<String>,
   /// What each Copy button copies, in the order they were drawn.
   copies:  Vec<String>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
   static ASKING: Cell<bool> = const { Cell::new(false) };
}

/// Held while a question is on its way, so only one goes at a time.
struct Turn;

impl Turn {
   fn take() -> Option<Self> {
      (!ASKING.replace(true)).then_some(Self)
   }
}

impl Drop for Turn {
   fn drop(&mut self) {
      ASKING.set(false);
   }
}

fn load() -> Vec<Line> {
   let Some(saved) = storage::get(SAVED).and_then(|saved| Value::parse(&saved)) else {
      return Vec::new();
   };
   let words = |value: &Value, key: &str| -> Vec<String> {
      value
         .get(key)
         .map(|list| list.items().iter().filter_map(|item| item.text()).collect())
         .unwrap_or_default()
   };
   saved
      .items()
      .iter()
      .filter_map(|line| {
         Some(Line {
            mine: line.get("mine")?.boolean()?,
            text: line.get("text")?.text()?,
            at_ms: line.get("at")?.unsigned()?,
            files: words(line, "files"),
            parts: words(line, "parts"),
            ..Line::default()
         })
      })
      .collect()
}

fn save(lines: &[Line]) {
   let kept: Vec<&Line> = lines.iter().filter(|line| !line.failed).collect();
   let list = |items: &[String]| json::array(items.iter().map(|item| json::string(item)));
   let saved = json::array(kept[kept.len().saturating_sub(MOST_SAVED)..].iter().map(|line| {
      json::object([
         ("mine", line.mine.to_string()),
         ("text", json::string(&line.text)),
         ("at", line.at_ms.to_string()),
         ("files", list(&line.files)),
         ("parts", list(&line.parts)),
      ])
   }));
   if storage::set(SAVED, &saved).is_err() {
      toast("AI Chat couldn't save this chat");
   }
}

/// Who answers, for the top of the window: "Groq", or the other service's model.
fn service_name(options: &Options) -> String {
   match options.provider {
      Provider::Groq => format!("Groq: {}", options.groq_model.trim()),
      Provider::Custom if options.custom_model.trim().is_empty() => "Custom".to_owned(),
      Provider::Custom => options.custom_model.trim().to_owned(),
   }
}

fn head(state: &State) -> Made {
   let options = Options::load();
   let mut row = vec![window::text(&service_name(&options), TextStyle::Label)?];
   if state.models.is_empty() {
      row.push(window::button(MODELS, "Choose model", ButtonStyle::Secondary)?);
   } else {
      let entries: Vec<(&str, &str)> =
         state.models.iter().map(|model| (model.as_str(), model.as_str())).collect();
      row.push(window::select(MODEL, &entries, options.model())?);
   }
   if !state.lines.is_empty() {
      row.push(window::button(CLEAR, "Clear history", ButtonStyle::Secondary)?);
   }
   window::wrapping(Space::Sm, row)
}

fn copy_button(copies: &mut Vec<String>, label: &str, text: String) -> Made {
   let tag = COPY + u32::try_from(copies.len()).unwrap_or(0);
   copies.push(text);
   window::row(Space::None, vec![window::button(tag, label, ButtonStyle::Secondary)?])
}

fn message(copies: &mut Vec<String>, me: &str, before: Option<&Line>, line: &Line) -> Made {
   let mut rows = Vec::new();
   if !logic::grouped(before, line) {
      let time = logic::clock(line.at_ms, local_offset(line.at_ms).unwrap_or(0));
      rows.push(window::row(Space::Sm, vec![
         window::text(if line.mine { me } else { "AI Chat" }, TextStyle::Label)?,
         window::text(&time, TextStyle::Muted)?,
      ])?);
   }
   if !line.files.is_empty() {
      rows.push(window::text(&format!("Files: {}", line.files.join(", ")), TextStyle::Muted)?);
   }
   if line.failed {
      rows.push(window::coloured(&line.text, TextStyle::Body, RED)?);
   } else if line.mine {
      if !line.text.is_empty() {
         rows.push(window::text(&line.text, TextStyle::Body)?);
      }
   } else {
      for piece in logic::pieces(&line.text) {
         match piece {
            Piece::Words(words) => rows.push(window::text(&words, TextStyle::Body)?),
            Piece::Code(code) => {
               rows.push(window::text(&code, TextStyle::Code)?);
               rows.push(copy_button(copies, "Copy code", code)?);
            },
         }
      }
      rows.push(copy_button(copies, "Copy answer", line.text.clone())?);
   }
   window::column(Space::Xs, rows)
}

fn chat(state: &mut State) -> Made {
   state.copies.clear();
   let mut rows = Vec::new();
   if state.lines.is_empty() {
      rows.push(window::text("How can I help you?", TextStyle::Heading)?);
      rows.push(window::text("Ask anything!", TextStyle::Muted)?);
      let ideas: Result<Vec<Node>, UiError> = (IDEA..)
         .zip(IDEAS)
         .map(|(tag, idea)| window::button(tag, idea, ButtonStyle::Secondary))
         .collect();
      rows.push(window::wrapping(Space::Sm, ideas?)?);
   }
   let first = state.lines.len().saturating_sub(state.shown);
   if first > 0 {
      let label = format!("Show earlier messages ({first})");
      rows.push(window::row(Space::None, vec![
         window::button(EARLIER, &label, ButtonStyle::Secondary)?,
      ])?);
   }
   let me = state.me.as_deref().unwrap_or("You");
   for (at, line) in state.lines.iter().enumerate().skip(first) {
      let before = if at > first { state.lines.get(at - 1) } else { None };
      rows.push(message(&mut state.copies, me, before, line)?);
   }
   if ASKING.get() {
      rows.push(window::text("AI Chat is typing...", TextStyle::Muted)?);
   }
   window::scroll(380, rows)
}

fn files(state: &State) -> Made {
   let waiting: Result<Vec<Node>, UiError> = (FILE..)
      .zip(&state.waiting)
      .map(|(tag, file)| window::button(tag, &format!("Remove {}", file.name), ButtonStyle::Secondary))
      .collect();
   window::wrapping(Space::Sm, waiting?)
}

fn build(state: &mut State) -> Result<Open, UiError> {
   let head = Area::new(head(state)?)?;
   let chat = Area::new(chat(state)?)?;
   let files = Area::new(files(state)?)?;
   let entry = window::input(DRAFT, &state.draft, "Send a message...", false)?;
   let buttons = window::row(Space::Sm, vec![
      window::button(SEND, "Send", ButtonStyle::Primary)?,
      window::button(ATTACH, "Attach a file", ButtonStyle::Secondary)?,
   ])?;
   let root = window::tagged_column(ROOT, Space::Md, Vec::new())?;
   for part in [head.node(), chat.node(), files.node(), &entry, &buttons] {
      root.insert(part, None);
   }
   let mounted = window::open("AI Chat", DialogSize::Large, &root, None)?;
   Ok(Open { _mounted: mounted, head, chat, files, entry })
}

fn redraw() {
   STATE.with_borrow_mut(|state| {
      let Some(mut open) = state.open.take() else {
         return;
      };
      if let Ok(body) = head(state) {
         open.head.swap(body);
      }
      if let Ok(body) = chat(state) {
         open.chat.swap(body);
      }
      if let Ok(body) = files(state) {
         open.files.swap(body);
      }
      state.open = Some(open);
   });
}

/// Opens the window with the saved chat in it.
pub async fn show() {
   let failed = STATE.with_borrow_mut(|state| {
      if state.open.is_some() {
         return None;
      }
      if !state.loaded {
         state.lines = load();
         state.loaded = true;
      }
      state.shown = FIRST_SHOWN;
      match build(state) {
         Ok(open) => {
            state.open = Some(open);
            None
         },
         Err(err) => Some(err),
      }
   });
   if let Some(err) = failed {
      toast(&format!("AI Chat's window couldn't open ({})", err.name()));
      return;
   }
   if STATE.with_borrow(|state| state.me.is_some()) {
      return;
   }
   let Some(me) = current_user() else {
      return;
   };
   let name = cache::account(me).await.and_then(|account| {
      let field = |key: &str| account.get(key).and_then(|name| name.text());
      field("global_name").or_else(|| field("username"))
   });
   if name.is_some() {
      STATE.with_borrow_mut(|state| state.me = name);
      redraw();
   }
}

pub fn closed() {
   let open = STATE.with_borrow_mut(|state| state.open.take());
   drop(open);
}

/// Another service offers other models, so the list is asked for again.
pub fn service_changed() {
   STATE.with_borrow_mut(|state| state.models.clear());
   redraw();
}

pub fn typed(text: String) {
   STATE.with_borrow_mut(|state| state.draft = text);
}

fn set_draft(text: &str) {
   STATE.with_borrow_mut(|state| {
      text.clone_into(&mut state.draft);
      if let Some(open) = &state.open {
         open.entry.set_input(text);
      }
   });
}

/// Sends what is in the box and the files waiting with it.
pub async fn send_draft() {
   let text = STATE.with_borrow(|state| state.draft.trim().to_owned());
   if ASKING.get() || (text.is_empty() && STATE.with_borrow(|state| state.waiting.is_empty())) {
      return;
   }
   set_draft("");
   let waiting = STATE.with_borrow_mut(|state| std::mem::take(&mut state.waiting));
   send(text, waiting, true).await;
}

/// Asks about someone's message. What they wrote is never taken as a job to do in Discord.
pub async fn ask_about(text: String) {
   show().await;
   send(text, Vec::new(), false).await;
}

async fn send(text: String, waiting: Vec<Waiting>, typed: bool) {
   let Some(turn) = Turn::take() else {
      toast("AI Chat is still answering the last question");
      return;
   };
   let mut line = Line { mine: true, text: text.clone(), at_ms: now(), ..Line::default() };
   for file in waiting {
      match file.picture {
         Some(picture) => line.pictures.push(picture),
         None => line.parts.push(logic::file_part(&file.name, &file.text)),
      }
      line.files.push(file.name);
   }
   let turns = STATE.with_borrow_mut(|state| {
      state.lines.push(line);
      state.shown = 1;
      let turns: Vec<logic::Turn> =
         state.lines.iter().filter(|line| !line.failed).map(Line::turn).collect();
      turns
   });
   redraw();
   let options = Options::load();
   let done = if typed && options.act { tasks::run(&options, &text).await } else { None };
   let answer = match done {
      Some(done) => Ok(done),
      None => complete(&options, &options.system, options.temperature, &turns, Some(LONGEST)).await,
   };
   let (text, failed) = match answer {
      Ok(text) => (text, false),
      Err(err) => (format!("AI Chat: {err}."), true),
   };
   drop(turn);
   STATE.with_borrow_mut(|state| {
      state.lines.push(Line { text, failed, at_ms: now(), ..Line::default() });
      state.shown = FIRST_SHOWN;
      save(&state.lines);
   });
   redraw();
}

async fn attach() {
   let Some(picked) = pick_files().await else {
      return;
   };
   let mut refused = Vec::new();
   STATE.with_borrow_mut(|state| {
      for file in picked {
         if state.waiting.len() == MOST_FILES {
            refused.push(format!("{MOST_FILES} files at most"));
            break;
         }
         let picture = file
            .content_type
            .starts_with("image/")
            .then(|| base64::data_url(&file.content_type, &file.bytes));
         let text = if picture.is_some() {
            String::new()
         } else if let Ok(text) = String::from_utf8(file.bytes) {
            text
         } else {
            refused.push(format!("{} isn't a picture or text", file.filename));
            continue;
         };
         state.waiting.push(Waiting { name: file.filename, picture, text });
      }
   });
   if !refused.is_empty() {
      toast(&refused.join(". "));
   }
   redraw();
}

async fn offer_models() {
   match models(&Options::load()).await {
      Ok(models) => STATE.with_borrow_mut(|state| state.models = models),
      Err(err) => toast(&format!("AI Chat: {err}")),
   }
   redraw();
}

pub fn picked_model(model: &str) {
   if !Options::load().pick_model(model) {
      toast("AI Chat couldn't save that model");
   }
   redraw();
}

pub async fn press(tag: u32) {
   match tag {
      SEND => send_draft().await,
      ATTACH => attach().await,
      MODELS => offer_models().await,
      // An answer on its way would land in a chat that is gone.
      CLEAR if !ASKING.get() => {
         STATE.with_borrow_mut(|state| state.lines.clear());
         storage::delete(SAVED);
         redraw();
      },
      EARLIER => {
         STATE.with_borrow_mut(|state| state.shown += MORE);
         redraw();
      },
      COPY.. => {
         let text = STATE.with_borrow(|state| state.copies.get((tag - COPY) as usize).cloned());
         if let Some(text) = text {
            copy(&text);
            toast("Copied!");
         }
      },
      FILE.. => {
         STATE.with_borrow_mut(|state| {
            let at = (tag - FILE) as usize;
            if at < state.waiting.len() {
               state.waiting.remove(at);
            }
         });
         redraw();
      },
      IDEA.. => {
         if let Some(idea) = IDEAS.get((tag - IDEA) as usize) {
            set_draft(idea);
         }
      },
      _ => {},
   }
}
