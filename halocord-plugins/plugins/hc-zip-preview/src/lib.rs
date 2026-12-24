mod logic;

use std::{
   cell::RefCell,
   collections::VecDeque,
   rc::Rc,
};

use exports::sunbird::plugin::ui_handler::Event as UiEvent;
use logic::{
   Archive,
   Kind,
   TOO_LARGE,
};
use sunbird::plugin::{
   entities::Message,
   http::{
      FetchError,
      Method,
      Request,
      fetch,
   },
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
      Image,
      MessageAction,
      Mounted,
      Node,
      Scroll,
      Space,
      Stack,
      Text,
      TextStyle,
      UiError,
      add_message_action,
      choose,
      copy,
      open_dialog,
      save_file,
      toast,
   },
};

const ROW: u32 = 0;
const DIALOG: u32 = 1;
const FILE_DIALOG: u32 = 2;
const COPY: u32 = 3;
const DOWNLOAD: u32 = 4;
const CRUMB: u32 = 100;
const FOLDER: u32 = 10_000;
const FILE: u32 = 1_000_000;
const MB: f64 = 1024.0 * 1024.0;
const IMAGE_BOX: (u32, u32) = (800, 560);
const CANCELLED: &str = "ZIP preview was cancelled.";
const LOADING: &str = "Loading ZIP preview...";
const ATTACHMENTS: &str = "https://cdn.discordapp.com/attachments/";

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "label",
      title = "Menu row label",
      description = "The text of the row on a message's menu",
      default = "Preview ZIP"
   )]
   label:       String,
   #[setting(
      key = "confirm",
      title = "Ask before fetching",
      description = "Ask before Discord fetches a ZIP for a preview",
      default = true
   )]
   confirm:     bool,
   #[setting(
      key = "maxZipMb",
      title = "Largest ZIP (MB)",
      description = "Bigger ZIPs are not fetched",
      default = 50.0
   )]
   max_zip_mb:  f64,
   #[setting(
      key = "maxEntries",
      title = "Most files listed",
      description = "Only this many files are listed, the rest left out",
      default = 1000.0
   )]
   max_entries: f64,
   #[setting(
      key = "maxPreviewMb",
      title = "Largest file shown (MB)",
      description = "Bigger files inside the ZIP are listed but not opened",
      default = 10.0
   )]
   max_preview: f64,
   #[setting(
      key = "cache",
      title = "ZIPs kept",
      description = "How many fetched ZIPs stay in memory so opening them again is instant",
      default = 5.0
   )]
   cache:       f64,
   #[setting(
      key = "highlight",
      title = "Highlight code",
      description = "Color code files by their language",
      default = true
   )]
   highlight:   bool,
}

impl Options {
   #[expect(
      clippy::cast_possible_truncation,
      clippy::cast_sign_loss,
      reason = "clamped"
   )]
   fn bytes(mb: f64, most: f64) -> u64 {
      (mb.clamp(0.01, most) * MB) as u64
   }

   fn max_zip(&self) -> u64 {
      Self::bytes(self.max_zip_mb, 512.0)
   }

   fn max_preview(&self) -> u64 {
      Self::bytes(self.max_preview, 64.0)
   }

   #[expect(
      clippy::cast_possible_truncation,
      clippy::cast_sign_loss,
      reason = "clamped"
   )]
   fn max_entries(&self) -> usize {
      self.max_entries.clamp(1.0, 100_000.0) as usize
   }

   #[expect(
      clippy::cast_possible_truncation,
      clippy::cast_sign_loss,
      reason = "clamped"
   )]
   fn cache(&self) -> usize {
      self.cache.clamp(0.0, 50.0) as usize
   }
}

struct Zip {
   bytes:   Vec<u8>,
   archive: Archive,
}

struct Browse {
   turn:    u64,
   zip:     Option<Rc<Zip>>,
   current: String,
   folders: Vec<String>,
   crumbs:  Vec<String>,
   root:    Node,
   body:    Option<Node>,
   _dialog: Mounted,
   /// The open file's dialog, its text for Copy, and its place in the ZIP for
   /// Download.
   file:    Option<(Mounted, String, usize)>,
}

#[derive(Default)]
struct State {
   row:   Option<Action>,
   cache: VecDeque<(String, Result<Rc<Zip>, String>)>,
   open:  Option<Browse>,
   turn:  u64,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

fn add_row(label: String) -> Result<(), String> {
   STATE.with_borrow_mut(|state| state.row = None);
   let action = add_message_action(ROW, &MessageAction {
      row:         Choice {
         label,
         icon: None,
         danger: false,
      },
      priority:    0,
      conditional: true,
      children:    Vec::new(),
   })
   .map_err(|err| format!("message action: {}", err.name()))?;
   STATE.with_borrow_mut(|state| state.row = Some(action));
   Ok(())
}

/// Name and Discord file path of each ZIP on `message`.
fn zips(message: &Message) -> Vec<(String, String)> {
   message
      .attachments()
      .into_iter()
      .filter_map(|file| {
         let name = file.filename().or_else(|| file.title())?;
         if !logic::is_zip(&name) {
            return None;
         }
         let path = file
            .url()
            .and_then(|url| logic::attachment_path(&url))
            .or_else(|| {
               file
                  .proxy_url()
                  .and_then(|url| logic::attachment_path(&url))
            })?;
         Some((name, path))
      })
      .collect()
}

fn stack(gap: Space, align: Align) -> Stack {
   Stack {
      gap,
      align,
      wrap: false,
   }
}

fn text(tag: u32, value: String, style: TextStyle) -> Result<Node, UiError> {
   Node::create(
      tag,
      &Component::Text(Text {
         value,
         style,
         color: None,
      }),
   )
}

fn button(tag: u32, label: String, style: ButtonStyle) -> Result<Node, UiError> {
   Node::create(
      tag,
      &Component::Button(Button {
         label,
         icon: None,
         style,
         active: false,
         disabled: false,
      }),
   )
}

fn cached(path: &str) -> Option<Result<Rc<Zip>, String>> {
   STATE.with_borrow(|state| {
      state
         .cache
         .iter()
         .find(|(key, _)| key == path)
         .map(|(_, zip)| zip.clone())
   })
}

fn remember(path: String, zip: Result<Rc<Zip>, String>, keep: usize) {
   STATE.with_borrow_mut(|state| {
      state.cache.retain(|(key, _)| *key != path);
      state.cache.push_back((path, zip));
      while state.cache.len() > keep {
         state.cache.pop_front();
      }
   });
}

fn content_length(headers: &[(String, String)]) -> Option<u64> {
   headers
      .iter()
      .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
      .and_then(|(_, value)| value.trim().parse().ok())
}

fn fetch_error(err: &FetchError) -> String {
   match err {
      FetchError::TooLarge => TOO_LARGE.to_owned(),
      FetchError::Timeout => "Fetch failed: timed out".to_owned(),
      FetchError::BadUrl => "Fetch failed: bad link".to_owned(),
      FetchError::Network(why) => format!("Fetch failed: {why}"),
   }
}

async fn load(path: &str, options: &Options) -> Result<Zip, String> {
   let url = format!("{ATTACHMENTS}{path}");
   let max = options.max_zip();
   let request = |method| {
      Request {
         method,
         url: url.clone(),
         headers: Vec::new(),
         body: None,
      }
   };
   // A HEAD first, so a ZIP over the limit is never downloaded.
   if let Ok(head) = fetch(request(Method::Head)).await
      && content_length(&head.headers).is_some_and(|len| len > max)
   {
      return Err(TOO_LARGE.to_owned());
   }
   let response = fetch(request(Method::Get))
      .await
      .map_err(|err| fetch_error(&err))?;
   if !(200..300).contains(&response.status) {
      return Err(format!("Fetch failed: {}", response.status));
   }
   if response.body.len() as u64 > max {
      return Err(TOO_LARGE.to_owned());
   }
   let archive = logic::parse(&response.body, options.max_entries())?;
   Ok(Zip {
      bytes: response.body,
      archive,
   })
}

/// The open dialog's listing for its folder, in place of the one before.
fn draw(browse: &mut Browse, options: &Options) -> Result<(), UiError> {
   if let Some(old) = browse.body.take() {
      browse.root.remove(&old);
   }
   let body = Node::create(DIALOG, &Component::Column(stack(Space::Sm, Align::Stretch)))?;
   let Some(zip) = browse.zip.clone() else {
      body.insert(&text(DIALOG, LOADING.to_owned(), TextStyle::Muted)?, None);
      browse.root.insert(&body, None);
      browse.body = Some(body);
      return Ok(());
   };
   let crumbs = Node::create(
      DIALOG,
      &Component::Row(Stack {
         gap:   Space::Xs,
         align: Align::Center,
         wrap:  true,
      }),
   )?;
   browse.crumbs.clear();
   for (index, (label, path)) in logic::crumbs(&browse.current).into_iter().enumerate() {
      if index > 1 {
         crumbs.insert(&text(DIALOG, "/".to_owned(), TextStyle::Muted)?, None);
      }
      let tag = CRUMB + u32::try_from(index).unwrap_or(0);
      crumbs.insert(&button(tag, label, ButtonStyle::Ghost)?, None);
      browse.crumbs.push(path);
   }
   body.insert(&crumbs, None);
   if zip.archive.truncated {
      let note = format!("Only showing first {} entries.", options.max_entries());
      body.insert(&text(DIALOG, note, TextStyle::Muted)?, None);
   }
   let scroll = Node::create(
      DIALOG,
      &Component::Scroll(Scroll {
         max_height: Some(480),
         columns:    1,
      }),
   )?;
   let list = Node::create(DIALOG, &Component::Column(stack(Space::Xs, Align::Start)))?;
   let (folders, files) = logic::visible(&zip.archive.entries, &browse.current);
   if zip.archive.entries.is_empty() {
      list.insert(
         &text(DIALOG, "This ZIP is empty.".to_owned(), TextStyle::Muted)?,
         None,
      );
   } else if folders.is_empty() && files.is_empty() {
      list.insert(
         &text(DIALOG, "This folder is empty.".to_owned(), TextStyle::Muted)?,
         None,
      );
   }
   for (index, folder) in folders.iter().enumerate() {
      let tag = FOLDER + u32::try_from(index).unwrap_or(0);
      list.insert(
         &button(tag, format!("{folder}/"), ButtonStyle::Secondary)?,
         None,
      );
   }
   let max_preview = options.max_preview();
   for index in files {
      let entry = &zip.archive.entries[index];
      let label = format!("{} ({})", entry.name, logic::format_bytes(entry.size));
      let row = if entry.kind(max_preview) == Kind::Unsupported {
         text(DIALOG, label, TextStyle::Muted)?
      } else {
         button(
            FILE + u32::try_from(index).unwrap_or(0),
            label,
            ButtonStyle::Ghost,
         )?
      };
      list.insert(&row, None);
   }
   scroll.insert(&list, None);
   body.insert(&scroll, None);
   browse.root.insert(&body, None);
   browse.body = Some(body);
   browse.folders = folders;
   Ok(())
}

fn show_error(message: String) {
   STATE.with_borrow_mut(|state| {
      let Some(browse) = state.open.as_mut() else {
         return;
      };
      if let Some(old) = browse.body.take() {
         browse.root.remove(&old);
      }
      if let Ok(node) = text(DIALOG, message, TextStyle::Body) {
         browse.root.insert(&node, None);
         browse.body = Some(node);
      }
   });
}

fn open_browser(name: String, zip: Option<Rc<Zip>>) -> Result<u64, UiError> {
   let root = Node::create(DIALOG, &Component::Column(stack(Space::Md, Align::Stretch)))?;
   let dialog = Dialog {
      title:    name,
      subtitle: None,
      size:     DialogSize::Large,
   };
   let mounted = open_dialog(&dialog, &root, None)?;
   let turn = STATE.with_borrow_mut(|state| {
      state.turn += 1;
      state.turn
   });
   let mut browse = Browse {
      turn,
      zip,
      current: String::new(),
      folders: Vec::new(),
      crumbs: Vec::new(),
      root,
      body: None,
      _dialog: mounted,
      file: None,
   };
   draw(&mut browse, &Options::load())?;
   STATE.with_borrow_mut(|state| state.open = Some(browse));
   Ok(turn)
}

async fn preview(name: String, path: String) {
   let options = Options::load();
   if let Some(zip) = cached(&path) {
      match zip {
         Ok(zip) => {
            if let Err(err) = open_browser(name, Some(zip)) {
               toast(&format!("ZIP Preview: {}", err.name()));
            }
         },
         Err(message) => toast(&message),
      }
      return;
   }
   if options.confirm {
      let message = format!(
         "Discord is about to fetch this ZIP attachment for preview.\n\nAttachment: {name}\n\nIf \
          you did not request this intentionally, choose Cancel."
      );
      let buttons = ["Preview ZIP", "Cancel"]
         .map(|label| {
            Choice {
               label:  label.to_owned(),
               icon:   None,
               danger: false,
            }
         })
         .to_vec();
      if choose(
         Some("Preview ZIP attachment".to_owned()),
         Some(message),
         buttons,
      )
      .await
         != Some(0)
      {
         toast(CANCELLED);
         return;
      }
   }
   let turn = match open_browser(name, None) {
      Ok(turn) => turn,
      Err(err) => {
         toast(&format!("ZIP Preview: {}", err.name()));
         return;
      },
   };
   let loaded = load(&path, &options).await.map(Rc::new);
   remember(path, loaded.clone(), options.cache());
   let still_open =
      STATE.with_borrow(|state| state.open.as_ref().is_some_and(|open| open.turn == turn));
   if !still_open {
      return;
   }
   match loaded {
      Ok(zip) => {
         let failed = STATE.with_borrow_mut(|state| {
            let browse = state.open.as_mut()?;
            browse.zip = Some(zip);
            draw(browse, &options).err()
         });
         if let Some(err) = failed {
            toast(&format!("ZIP Preview: {}", err.name()));
         }
      },
      Err(message) => show_error(message),
   }
}

fn unpack(zip: &Zip, index: usize, max: u64) -> Result<Vec<u8>, String> {
   let entry = &zip.archive.entries[index];
   let packed = logic::packed(&zip.bytes, entry)?;
   let data = match entry.method {
      0 => packed.to_vec(),
      _ => {
         let limit = usize::try_from(max).unwrap_or(usize::MAX);
         miniz_oxide::inflate::decompress_to_vec_with_limit(packed, limit)
            .map_err(|_| "This file could not be unpacked.".to_owned())?
      },
   };
   Ok(data)
}

fn open_file(index: usize) -> Result<(), String> {
   let options = Options::load();
   let Some(zip) = STATE.with_borrow(|state| state.open.as_ref().and_then(|open| open.zip.clone()))
   else {
      return Ok(());
   };
   let Some(entry) = zip.archive.entries.get(index) else {
      return Ok(());
   };
   let kind = entry.kind(options.max_preview());
   if kind == Kind::Unsupported {
      return Ok(());
   }
   let data = unpack(&zip, index, options.max_preview())?;
   let ui = |err: UiError| err.name().to_owned();
   let dialog = Dialog {
      title:    entry.name.clone(),
      subtitle: None,
      size:     DialogSize::Large,
   };
   let root = Node::create(
      FILE_DIALOG,
      &Component::Column(stack(Space::Md, Align::Stretch)),
   )
   .map_err(ui)?;
   let (mounted, copied) = if kind == Kind::Image {
      let (width, height) = logic::image_size(&data).unwrap_or(IMAGE_BOX);
      let (width, height) = logic::fit(width, height, IMAGE_BOX.0, IMAGE_BOX.1);
      let url = format!(
         "data:{};base64,{}",
         logic::mime(&entry.extension),
         logic::base64(&data)
      );
      root.insert(
         &Node::create(FILE_DIALOG, &Component::Image(Image { url, width, height })).map_err(ui)?,
         None,
      );
      let footer =
         Node::create(FILE_DIALOG, &Component::Row(stack(Space::Sm, Align::End))).map_err(ui)?;
      footer.insert(
         &button(DOWNLOAD, "Download".to_owned(), ButtonStyle::Primary).map_err(ui)?,
         None,
      );
      (
         open_dialog(&dialog, &root, Some(&footer)).map_err(ui)?,
         String::new(),
      )
   } else {
      let content = String::from_utf8_lossy(&data).into_owned();
      let scroll = Node::create(
         FILE_DIALOG,
         &Component::Scroll(Scroll {
            max_height: Some(560),
            columns:    1,
         }),
      )
      .map_err(ui)?;
      let code = text(FILE_DIALOG, content.clone(), TextStyle::Code).map_err(ui)?;
      // Plain text and logs have no language to color.
      let _ = code.set_code_highlight(
         options.highlight && !matches!(entry.extension.as_str(), "txt" | "log"),
      );
      scroll.insert(&code, None);
      root.insert(&scroll, None);
      let footer =
         Node::create(FILE_DIALOG, &Component::Row(stack(Space::Sm, Align::End))).map_err(ui)?;
      footer.insert(
         &button(COPY, "Copy".to_owned(), ButtonStyle::Secondary).map_err(ui)?,
         None,
      );
      footer.insert(
         &button(DOWNLOAD, "Download".to_owned(), ButtonStyle::Primary).map_err(ui)?,
         None,
      );
      (
         open_dialog(&dialog, &root, Some(&footer)).map_err(ui)?,
         content,
      )
   };
   STATE.with_borrow_mut(|state| {
      if let Some(open) = state.open.as_mut() {
         open.file = Some((mounted, copied, index));
      }
   });
   Ok(())
}

/// Saves the open file where the user picks, with Windows' Save dialog.
async fn download() {
   let options = Options::load();
   let picked = STATE.with_borrow(|state| {
      let open = state.open.as_ref()?;
      Some((open.zip.clone()?, open.file.as_ref()?.2))
   });
   let Some((zip, index)) = picked else { return };
   let Some(entry) = zip.archive.entries.get(index) else {
      return;
   };
   let name = logic::file_name(&entry.name).to_owned();
   let data = match unpack(&zip, index, options.max_preview()) {
      Ok(data) => data,
      Err(message) => return toast(&message),
   };
   match save_file(name.to_owned(), data).await {
      Ok(true) => toast(&format!("Saved {name}")),
      Ok(false) => {},
      Err(err) => {
         toast(&format!(
            "ZIP Preview: could not save {name} ({})",
            err.name()
         ))
      },
   }
}

fn go(path: String) {
   let options = Options::load();
   let failed = STATE.with_borrow_mut(|state| {
      let browse = state.open.as_mut()?;
      browse.current = path;
      draw(browse, &options).err()
   });
   if let Some(err) = failed {
      toast(&format!("ZIP Preview: {}", err.name()));
   }
}

struct ZipPreview;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [http],
   description: "Previews ZIP contents inside file attachments.",
   version: "0.1.2",
   author: "DavidHiFi",
)]
impl Plugin for ZipPreview {
   async fn init() -> Result<(), String> {
      add_row(Options::load().label)
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      match key {
         OptionsKey::Label => {
            let _ = add_row(settings.label);
         },
         OptionsKey::Cache => {
            let keep = settings.cache();
            STATE.with_borrow_mut(|state| {
               while state.cache.len() > keep {
                  state.cache.pop_front();
               }
            });
         },
         _ => {},
      }
   }

   fn action_visible(_tag: u32, message: &Message) -> bool {
      !zips(message).is_empty()
   }

   async fn message_action(_tag: u32, _child: Option<u32>, message: &Message) {
      let mut found = zips(message);
      let picked = match found.len() {
         0 => return,
         1 => 0,
         _ => {
            let rows = found
               .iter()
               .map(|(name, _)| {
                  Choice {
                     label:  name.clone(),
                     icon:   None,
                     danger: false,
                  }
               })
               .collect();
            let Some(picked) = choose(Some("Preview which ZIP?".to_owned()), None, rows).await
            else {
               return;
            };
            picked as usize
         },
      };
      if picked < found.len() {
         let (name, path) = found.swap_remove(picked);
         preview(name, path).await;
      }
   }

   async fn ui_event(tag: u32, event: UiEvent, _place: Place) {
      match (tag, event) {
         (DIALOG, UiEvent::Dismissed) => STATE.with_borrow_mut(|state| state.open = None),
         (FILE_DIALOG, UiEvent::Dismissed) => {
            STATE.with_borrow_mut(|state| {
               if let Some(open) = state.open.as_mut() {
                  open.file = None;
               }
            })
         },
         (COPY, UiEvent::Press) => {
            let content = STATE.with_borrow(|state| {
               state
                  .open
                  .as_ref()
                  .and_then(|open| open.file.as_ref().map(|(_, text, _)| text.clone()))
            });
            if let Some(content) = content {
               copy(&content);
               toast("File contents copied to clipboard!");
            }
         },
         (DOWNLOAD, UiEvent::Press) => download().await,
         (CRUMB..FOLDER, UiEvent::Press) => {
            let index = (tag - CRUMB) as usize;
            let path = STATE.with_borrow(|state| state.open.as_ref()?.crumbs.get(index).cloned());
            if let Some(path) = path {
               go(path);
            }
         },
         (FOLDER..FILE, UiEvent::Press) => {
            let index = (tag - FOLDER) as usize;
            let path = STATE.with_borrow(|state| {
               let open = state.open.as_ref()?;
               Some(logic::join(&open.current, open.folders.get(index)?))
            });
            if let Some(path) = path {
               go(path);
            }
         },
         (FILE.., UiEvent::Press) => {
            if let Err(message) = open_file((tag - FILE) as usize) {
               toast(&message);
            }
         },
         _ => {},
      }
   }
}
