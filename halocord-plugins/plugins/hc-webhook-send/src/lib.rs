mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler::Event;
use logic::{
   Draft,
   Saved,
};
use sunbird::plugin::{
   http::{
      FetchError,
      Method,
      Request,
      fetch,
   },
   json::Value as Json,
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
      Input,
      InputStyle,
      Mounted,
      Node,
      Space,
      Stack,
      Text,
      TextStyle,
      Toggle,
      UiError,
      mount,
      open_page,
      toast,
   },
};
use sunbird_sdk::Slot;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "showButton",
      title = "Button in the title bar",
      description = "Show a Webhook Send button at the top right, beside the window buttons",
      default = true
   )]
   icon:  bool,
   #[setting(
      key = "saveHistory",
      title = "Remember webhooks",
      description = "Keep the webhooks you send to on this device, to pick them again later",
      default = true
   )]
   save:  bool,
   #[setting(
      key = "historySize",
      title = "Webhooks remembered",
      description = "How many webhooks to keep, 1 to 50",
      default = 10.0
   )]
   size:  f64,
   #[setting(
      key = "clearAfterSend",
      title = "Clear the message after sending",
      description = "Empty the message box once a send works, keeping the webhook and the embed",
      default = false
   )]
   clear: bool,
}

const BUTTON: u32 = 0;
const ROOT: u32 = 1;
const QUIET: u32 = 2;
const URL: u32 = 10;
const USERNAME: u32 = 11;
const AVATAR: u32 = 12;
const CONTENT: u32 = 13;
const TITLE: u32 = 14;
const DESCRIPTION: u32 = 15;
const COLOR: u32 = 16;
const LINK: u32 = 17;
const IMAGE: u32 = 18;
const FOOTER: u32 = 19;
const THREAD: u32 = 20;
const THREAD_NAME: u32 = 21;
const RAW: u32 = 22;
const TTS: u32 = 23;
const SEND: u32 = 30;
const CHECK: u32 = 31;
const FORGET: u32 = 32;
const SAVED: u32 = 100;
const KEY: &str = "webhooks";

struct Page {
   _mounted: Mounted,
   status:   Node,
   url:      Node,
   saved:    Node,
   shown:    Vec<Node>,
}

struct State {
   button: Option<Mounted>,
   page:   Option<Page>,
   url:    String,
   thread: String,
   raw:    String,
   draft:  Draft,
   saved:  Vec<Saved>,
   busy:   bool,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State {
      button: None,
      page:   None,
      url:    String::new(),
      thread: String::new(),
      raw:    String::new(),
      draft:  Draft::default(),
      saved:  Vec::new(),
      busy:   false,
   });
}

fn text(value: &str, style: TextStyle) -> Component {
   Component::Text(Text { value: value.to_owned(), style, color: None })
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

fn input(initial: &str, placeholder: &str, multiline: bool) -> Component {
   Component::Input(Input {
      initial: initial.to_owned(),
      placeholder: placeholder.to_owned(),
      style: InputStyle::Plain,
      multiline,
   })
}

fn stack(column: bool) -> Component {
   let stack = Stack { gap: Space::Sm, align: Align::Stretch, wrap: !column };
   if column { Component::Column(stack) } else { Component::Row(stack) }
}

fn limit(options: &Options) -> usize {
   options.size.clamp(1.0, 50.0) as usize
}

fn load_saved() -> Vec<Saved> {
   let Some(json) = storage::get(KEY).and_then(|text| Json::parse(&text)) else {
      return Vec::new();
   };
   json
      .items()
      .into_iter()
      .filter_map(|item| {
         let url = item.get("url")?.text()?;
         let name = item.get("name").and_then(|name| name.text()).unwrap_or_default();
         logic::parts(&url).is_some().then_some(Saved { url, name })
      })
      .collect()
}

fn store_saved(list: &[Saved]) {
   if let Err(err) = storage::set(KEY, &logic::saved_json(list)) {
      toast(&format!("Webhook Send could not save the webhook list: {}", err.name()));
   }
}

fn sync_button(options: &Options) {
   STATE.with_borrow_mut(|state| state.button = None);
   if !options.icon {
      return;
   }
   let look = Component::Button(Button {
      label:    "Webhook Send".to_owned(),
      icon:     Some(Icon::Mana("Webhook".to_owned())),
      style:    ButtonStyle::Icon,
      active:   false,
      disabled: false,
   });
   match Node::create(BUTTON, &look).and_then(|node| mount("title-bar", &node).or_else(|_| mount(Slot::HeaderActions.name(), &node))) {
      Ok(mounted) => STATE.with_borrow_mut(|state| state.button = Some(mounted)),
      Err(err) => toast(&format!("Webhook Send has no button: {}", err.name())),
   }
}

fn set_status(note: &str) {
   STATE.with_borrow(|state| {
      if let Some(page) = &state.page {
         let _ = page.status.update(&text(note, TextStyle::Muted));
      }
   });
}

fn show_saved() -> Result<(), UiError> {
   STATE.with_borrow_mut(|state| -> Result<(), UiError> {
      let Some(page) = &mut state.page else {
         return Ok(());
      };
      for old in page.shown.drain(..) {
         page.saved.remove(&old);
      }
      for (index, saved) in (0_u32..).zip(&state.saved) {
         let style = if saved.url == state.url { ButtonStyle::Primary } else { ButtonStyle::Pill };
         let look = button(&logic::label(&saved.url, &saved.name), style);
         let node = Node::create(SAVED + index, &look)?;
         page.saved.insert(&node, None);
         page.shown.push(node);
      }
      Ok(())
   })
}

fn labelled(root: &Node, label: &str, tag: u32, field: &Component) -> Result<Node, UiError> {
   root.insert(&Node::create(QUIET, &text(label, TextStyle::Label))?, None);
   let node = Node::create(tag, field)?;
   root.insert(&node, None);
   Ok(node)
}

fn open() -> Result<(), UiError> {
   let (url, thread, raw, draft) = STATE.with_borrow(|state| {
      (state.url.clone(), state.thread.clone(), state.raw.clone(), state.draft.clone())
   });
   let root = Node::create(ROOT, &stack(true))?;
   let hint = "Paste a webhook link from a channel's Integrations settings. The link lets anyone \
               post as that webhook, so keep it private.";
   root.insert(&Node::create(QUIET, &text(hint, TextStyle::Muted))?, None);
   let url_node = labelled(
      &root,
      "Webhook link",
      URL,
      &input(&url, "https://discord.com/api/webhooks/...", false),
   )?;
   let saved = Node::create(QUIET, &stack(false))?;
   root.insert(&saved, None);
   let tools = Node::create(QUIET, &stack(false))?;
   tools.insert(&Node::create(CHECK, &button("Look up name", ButtonStyle::Secondary))?, None);
   tools.insert(&Node::create(FORGET, &button("Forget this webhook", ButtonStyle::Ghost))?, None);
   root.insert(&tools, None);

   root.insert(&Node::create(QUIET, &text("Message", TextStyle::Heading))?, None);
   labelled(&root, "Text", CONTENT, &input(&draft.content, "What the webhook says", true))?;
   labelled(&root, "Name", USERNAME, &input(&draft.username, "The webhook's own name", false))?;
   labelled(&root, "Picture link", AVATAR, &input(&draft.avatar, "https://...", false))?;
   let tts = Component::Toggle(Toggle { label: "Read aloud (TTS)".to_owned(), on: draft.tts });
   root.insert(&Node::create(TTS, &tts)?, None);

   root.insert(&Node::create(QUIET, &text("Embed", TextStyle::Heading))?, None);
   labelled(&root, "Title", TITLE, &input(&draft.title, "", false))?;
   labelled(&root, "Text", DESCRIPTION, &input(&draft.description, "", true))?;
   labelled(&root, "Title link", LINK, &input(&draft.link, "https://...", false))?;
   labelled(&root, "Colour", COLOR, &input(&draft.color, "#5865f2", false))?;
   labelled(&root, "Picture link", IMAGE, &input(&draft.image, "https://...", false))?;
   labelled(&root, "Footer", FOOTER, &input(&draft.footer, "", false))?;

   root.insert(&Node::create(QUIET, &text("Threads and extras", TextStyle::Heading))?, None);
   labelled(&root, "Thread id", THREAD, &input(&thread, "Post inside this thread", false))?;
   labelled(
      &root,
      "New forum post title",
      THREAD_NAME,
      &input(&draft.thread_name, "Only for forum channels", false),
   )?;
   labelled(
      &root,
      "Extra JSON",
      RAW,
      &input(&raw, "{\"allowed_mentions\":{\"parse\":[]}} adds to or replaces fields", true),
   )?;

   let status = Node::create(QUIET, &text("Ready", TextStyle::Muted))?;
   root.insert(&status, None);
   root.insert(&Node::create(SEND, &button("Send", ButtonStyle::Primary))?, None);
   let mounted = open_page("Webhook Send", &root)?;
   STATE.with_borrow_mut(|state| {
      let shown = Vec::new();
      state.page = Some(Page { _mounted: mounted, status, url: url_node, saved, shown });
   });
   show_saved()
}

/// The body to send: the built payload with the extra JSON's fields laid over it.
fn body(draft: &Draft, raw: &str) -> Result<String, String> {
   let base = logic::payload(draft);
   if raw.trim().is_empty() {
      return base;
   }
   let extra = Json::parse(raw.trim())
      .filter(|json| json.text().is_none() && json.items().is_empty())
      .ok_or("The extra JSON must be an object, like {\"tts\":false}")?;
   let base = match base {
      Ok(base) => base,
      Err(_) if !extra.entries().is_empty() => "{}".to_owned(),
      Err(err) => return Err(err),
   };
   let json = Json::parse(&base).ok_or("The message could not be built")?;
   for (key, value) in extra.entries() {
      if !json.set(&key, &value.to_text()) {
         return Err(format!("The extra field {key} could not be added"));
      }
   }
   Ok(json.to_text())
}

fn why(err: &FetchError) -> String {
   match err {
      FetchError::BadUrl => "the link is not valid".to_owned(),
      FetchError::Timeout => "no answer in time".to_owned(),
      FetchError::TooLarge => "the answer was too big".to_owned(),
      FetchError::Network(reason) => reason.clone(),
   }
}

fn answer_note(status: u16, body: &str) -> String {
   let reason = Json::parse(body)
      .and_then(|json| json.get("message"))
      .and_then(|message| message.text())
      .unwrap_or_default();
   match status {
      401 | 404 => "Discord does not know this webhook. It may have been deleted.".to_owned(),
      429 => "Discord asked to slow down. Try again in a moment.".to_owned(),
      _ if reason.is_empty() => format!("Discord answered {status}"),
      _ => format!("Discord answered {status}: {reason}"),
   }
}

fn remember(url: &str, name: &str) {
   let options = Options::load();
   if !options.save {
      return;
   }
   let list = STATE.with_borrow_mut(|state| {
      state.saved = logic::remember(&state.saved, url, name, limit(&options));
      state.saved.clone()
   });
   store_saved(&list);
   if let Err(err) = show_saved() {
      toast(&format!("Webhook Send could not list the webhooks: {}", err.name()));
   }
}

async fn deliver() {
   let (url, thread, raw, draft, busy) = STATE.with_borrow(|state| {
      (state.url.clone(), state.thread.clone(), state.raw.clone(), state.draft.clone(), state.busy)
   });
   if busy {
      return;
   }
   let Some(target) = logic::send_url(&url, &thread) else {
      set_status("That is not a Discord webhook link, or the thread id is not a number");
      return;
   };
   let body = match body(&draft, &raw) {
      Ok(body) => body,
      Err(err) => return set_status(&err),
   };
   STATE.with_borrow_mut(|state| state.busy = true);
   set_status("Sending");
   let request = Request {
      method:  Method::Post,
      url:     target,
      headers: vec![("Content-Type".to_owned(), "application/json".to_owned())],
      body:    Some(body.into_bytes()),
   };
   let result = fetch(request).await;
   STATE.with_borrow_mut(|state| state.busy = false);
   let response = match result {
      Ok(response) => response,
      Err(err) => return set_status(&format!("The send failed: {}", why(&err))),
   };
   let answer = String::from_utf8_lossy(&response.body).into_owned();
   if !(200..300).contains(&response.status) {
      return set_status(&answer_note(response.status, &answer));
   }
   let json = Json::parse(&answer);
   let id = json.as_ref().and_then(|json| json.get("id")).and_then(|id| id.text());
   let name = json
      .as_ref()
      .and_then(|json| json.get("author"))
      .and_then(|author| author.get("username"))
      .and_then(|name| name.text())
      .unwrap_or_default();
   remember(&url, &name);
   if Options::load().clear {
      STATE.with_borrow_mut(|state| state.draft.content.clear());
   }
   set_status(&match id {
      Some(id) => format!("Sent, message {id}"),
      None => "Sent".to_owned(),
   });
}

async fn check() {
   let url = STATE.with_borrow(|state| state.url.clone());
   let Some((id, token)) = logic::parts(&url) else {
      return set_status("That is not a Discord webhook link");
   };
   let request = Request {
      method:  Method::Get,
      url:     format!("https://discord.com/api/webhooks/{id}/{token}"),
      headers: vec![],
      body:    None,
   };
   let response = match fetch(request).await {
      Ok(response) => response,
      Err(err) => return set_status(&format!("The look-up failed: {}", why(&err))),
   };
   let answer = String::from_utf8_lossy(&response.body).into_owned();
   if response.status != 200 {
      return set_status(&answer_note(response.status, &answer));
   }
   let name = Json::parse(&answer)
      .and_then(|json| json.get("name"))
      .and_then(|name| name.text())
      .unwrap_or_default();
   remember(&url, &name);
   set_status(&format!("This webhook is called {}", logic::label(&url, &name)));
}

fn forget() {
   let list = STATE.with_borrow_mut(|state| {
      let url = state.url.trim().to_owned();
      state.saved.retain(|saved| saved.url != url);
      state.saved.clone()
   });
   store_saved(&list);
   if let Err(err) = show_saved() {
      toast(&format!("Webhook Send could not list the webhooks: {}", err.name()));
   }
   set_status("Forgotten");
}

fn pick(index: usize) {
   let Some(url) = STATE.with_borrow(|state| state.saved.get(index).map(|saved| saved.url.clone()))
   else {
      return;
   };
   STATE.with_borrow_mut(|state| state.url = url.clone());
   STATE.with_borrow(|state| {
      if let Some(page) = &state.page {
         let _ = page.url.update(&input(&url, "https://discord.com/api/webhooks/...", false));
      }
   });
   if let Err(err) = show_saved() {
      toast(&format!("Webhook Send could not list the webhooks: {}", err.name()));
   }
}

fn typed(tag: u32, value: String) {
   STATE.with_borrow_mut(|state| {
      let draft = &mut state.draft;
      match tag {
         URL => state.url = value,
         THREAD => state.thread = value,
         RAW => state.raw = value,
         USERNAME => draft.username = value,
         AVATAR => draft.avatar = value,
         CONTENT => draft.content = value,
         TITLE => draft.title = value,
         DESCRIPTION => draft.description = value,
         COLOR => draft.color = value,
         LINK => draft.link = value,
         IMAGE => draft.image = value,
         FOOTER => draft.footer = value,
         THREAD_NAME => draft.thread_name = value,
         _ => {},
      }
   });
}

struct WebhookSend;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [http],
   description: "Send messages and embeds through a Discord webhook link, with saved webhooks",
   version: "0.1.2",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for WebhookSend {
   async fn init() -> Result<(), String> {
      let saved = load_saved();
      STATE.with_borrow_mut(|state| state.saved = saved);
      sync_button(&Options::load());
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      match key {
         OptionsKey::Icon => sync_button(&options),
         OptionsKey::Save if !options.save => {
            STATE.with_borrow_mut(|state| state.saved.clear());
            storage::delete(KEY);
         },
         OptionsKey::Size => {
            let list = STATE.with_borrow_mut(|state| {
               state.saved.truncate(limit(&options));
               state.saved.clone()
            });
            store_saved(&list);
         },
         _ => {},
      }
   }

   async fn ui_event(tag: u32, event: Event, _place: Place) {
      match (tag, event) {
         (BUTTON, Event::Press) => {
            let open = STATE.with_borrow(|state| state.page.is_some());
            if !open && let Err(err) = self::open() {
               toast(&format!("Webhook Send could not open: {}", err.name()));
            }
         },
         (ROOT, Event::Dismissed) => STATE.with_borrow_mut(|state| state.page = None),
         (TTS, Event::Toggled(on)) => STATE.with_borrow_mut(|state| state.draft.tts = on),
         (SEND, Event::Press) => deliver().await,
         (CHECK, Event::Press) => check().await,
         (FORGET, Event::Press) => forget(),
         (tag, Event::Press) if tag >= SAVED => pick((tag - SAVED) as usize),
         (tag, Event::Input(value) | Event::Submit(value)) => typed(tag, value),
         _ => {},
      }
   }
}
