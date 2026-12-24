mod logic;

use std::{
   cell::{
      Cell as Flag,
      RefCell,
   },
   collections::VecDeque,
};

use exports::sunbird::plugin::ui_handler::Event as UiEvent;
use logic::{
   Answer,
   Channel,
   Feed,
   Kill,
   Message,
   Status,
};
use sunbird::plugin::{
   discord::get,
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   host::{
      current_user,
      sleep,
   },
   json::Value,
   log::{
      Level,
      write,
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
      MenuAction,
      MenuTarget,
      Mounted,
      Node,
      Scroll,
      Space,
      Stack,
      Text,
      TextStyle,
      UiError,
      add_menu_action,
      choose,
      open_dialog,
      toast,
   },
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "deleteDelayMs",
      title = "Pause between deletes (ms)",
      description = "Lower is faster but meets Discord's rate limit sooner. From 50 to 10000",
      default = 200.0
   )]
   delete_delay_ms:  f64,
   #[setting(
      key = "confirmBeforeRun",
      title = "Ask before a purge",
      description = "Show a yes or no box before anything is deleted",
      default = true
   )]
   confirm:          bool,
   #[setting(
      key = "keepRunningWhenClosed",
      title = "Keep going when the dialog closes",
      description = "Off stops the purge when you close its dialog, like the original",
      default = false
   )]
   keep_running:     bool,
}

const ROW_TAG: u32 = 1;
const DIALOG: u32 = 10;
const FOOTER: u32 = 11;

/// Tries per request before giving up on rate limits, as the original does.
const TRIES: u32 = 6;
/// Characters of a message shown on its feed line.
const LINE_WIDTH: usize = 90;
/// Pause between pages of history.
const PAGE_GAP_MS: u32 = 100;

struct Job {
   user:    u64,
   name:    String,
   deleted: usize,
   failed:  usize,
   scanned: usize,
   status:  Status,
   feed:    Feed,
}

struct View {
   _dialog: Mounted,
   stats:   Node,
   status:  Node,
   list:    Node,
   lines:   VecDeque<Node>,
   footer:  Node,
}

thread_local! {
   static ROW: RefCell<Option<Action>> = const { RefCell::new(None) };
   static JOB: RefCell<Option<Job>> = const { RefCell::new(None) };
   static VIEW: RefCell<Option<View>> = const { RefCell::new(None) };
   static STOP: Flag<bool> = const { Flag::new(false) };
}

/// Feed lines the dialog keeps, newest first, as the original does.
const FEED_LINES: usize = 250;

fn add_row() -> Result<(), String> {
   ROW.set(None);
   let row = MenuAction {
      row:         Choice { label: "Purge DMs".to_owned(), icon: None, danger: true },
      priority:    0,
      conditional: true,
      children:    Vec::new(),
   };
   let action =
      add_menu_action(ROW_TAG, MenuTarget::User, &row).map_err(|err| format!("menu row: {}", err.name()))?;
   ROW.set(Some(action));
   Ok(())
}

fn text(value: String, style: TextStyle) -> Component {
   Component::Text(Text { value, style, color: None })
}

fn stack(gap: Space) -> Stack {
   Stack { gap, align: Align::Stretch, wrap: false }
}

fn footer_button(finished: bool, stopping: bool) -> Component {
   Component::Button(Button {
      label:    if finished { "Close" } else { "Stop" }.to_owned(),
      icon:     None,
      style:    if finished { ButtonStyle::Secondary } else { ButtonStyle::Danger },
      active:   false,
      disabled: stopping,
   })
}

/// Shows the job's counts, status and button on the open dialog.
fn refresh() {
   JOB.with_borrow(|job| {
      let Some(job) = job else {
         return;
      };
      VIEW.with_borrow(|view| {
         let Some(view) = view else {
            return;
         };
         let _ = view.stats.update(&text(logic::stats(job.deleted, job.scanned, job.failed), TextStyle::Heading));
         let _ = view.status.update(&text(job.status.words(), TextStyle::Muted));
         let _ = view
            .footer
            .update(&footer_button(job.status.finished(), job.status == Status::Stopping));
      });
   });
}

/// Puts `line` at the top of the open dialog's feed, dropping the oldest past the cap.
fn show_line(line: &str, cap: usize) {
   VIEW.with_borrow_mut(|view| {
      let Some(view) = view else {
         return;
      };
      let Ok(node) = Node::create(DIALOG, &text(line.to_owned(), TextStyle::Code)) else {
         return;
      };
      view.list.insert(&node, view.lines.front());
      view.lines.push_front(node);
      while view.lines.len() > cap {
         if let Some(old) = view.lines.pop_back() {
            view.list.remove(&old);
         }
      }
   });
}

/// Opens the dialog for the job, drawing what it has done so far.
fn open_view() -> Result<(), UiError> {
   let Some((name, lines)) =
      JOB.with_borrow(|job| job.as_ref().map(|job| (job.name.clone(), job.feed.lines().clone())))
   else {
      return Ok(());
   };
   VIEW.set(None);
   let root = Node::create(DIALOG, &Component::Column(stack(Space::Md)))?;
   let stats = Node::create(DIALOG, &text(String::new(), TextStyle::Heading))?;
   let status = Node::create(DIALOG, &text(String::new(), TextStyle::Muted))?;
   let list = Node::create(DIALOG, &Component::Scroll(Scroll { max_height: Some(320), columns: 1 }))?;
   root.insert(&stats, None);
   root.insert(&status, None);
   root.insert(&Node::create(DIALOG, &Component::Divider)?, None);
   root.insert(&list, None);
   let mut shown = VecDeque::with_capacity(lines.len());
   for line in &lines {
      let node = Node::create(DIALOG, &text(line.clone(), TextStyle::Code))?;
      list.insert(&node, None);
      shown.push_back(node);
   }
   let footer = Node::create(FOOTER, &footer_button(false, false))?;
   let dialog = Dialog {
      title:    "Purge DMs".to_owned(),
      subtitle: Some(format!("Your messages with {name}")),
      size:     DialogSize::Medium,
   };
   let mounted = open_dialog(&dialog, &root, Some(&footer))?;
   VIEW.set(Some(View { _dialog: mounted, stats, status, list, lines: shown, footer }));
   refresh();
   Ok(())
}

fn set_status(status: Status) {
   JOB.with_borrow_mut(|job| {
      if let Some(job) = job {
         job.status = status;
      }
   });
   refresh();
}

fn id_of(value: &Value) -> Option<u64> {
   value.text().and_then(|text| text.parse().ok()).or_else(|| value.unsigned())
}

fn display_name(user: &Value) -> Option<String> {
   ["global_name", "username"]
      .iter()
      .find_map(|key| user.get(key).and_then(|name| name.text()).filter(|name| !name.is_empty()))
}

/// Reads a path, waiting and trying again when Discord asks it to slow down.
async fn read(path: &str) -> Result<Value, String> {
   for _ in 0..TRIES {
      let response = get(path.to_owned()).await.map_err(|err| err.name().to_owned())?;
      let after = Value::parse(&response.body).and_then(|body| body.get("retry_after")).and_then(|v| v.number());
      match logic::answer(response.status, after) {
         Answer::Done => return Value::parse(&response.body).ok_or_else(|| "not JSON".to_owned()),
         Answer::Wait(ms) => sleep(ms).await,
         Answer::Gone => return Err("not found".to_owned()),
         Answer::Failed(status) => return Err(format!("Discord answered {status}")),
      }
   }
   Err("Discord kept asking to slow down".to_owned())
}

/// Sends one change, waiting and trying again when Discord asks it to slow down.
async fn change(method: WriteMethod, path: &str, body: Option<String>) -> Result<(Answer, String), String> {
   for _ in 0..TRIES {
      let request = Write { method, path: path.to_owned(), body: body.clone() };
      let response = send(request).await.map_err(|err| err.name().to_owned())?;
      let after = Value::parse(&response.body).and_then(|body| body.get("retry_after")).and_then(|v| v.number());
      match logic::answer(response.status, after) {
         Answer::Wait(ms) => sleep(ms).await,
         other => return Ok((other, response.body)),
      }
   }
   Err("Discord kept asking to slow down".to_owned())
}

/// The DM channel with `user` and their name, opening the DM when it is closed.
async fn find_dm(user: u64) -> Result<(u64, Option<String>), String> {
   let open = read("/users/@me/channels").await?;
   let mut channels = Vec::new();
   let mut name = None;
   for channel in open.items() {
      let recipients = channel.get("recipients").map(|list| list.items()).unwrap_or_default();
      let ids: Vec<u64> = recipients.iter().filter_map(|person| person.get("id").as_ref().and_then(id_of)).collect();
      if ids.as_slice() == [user] {
         name = recipients.first().and_then(display_name);
      }
      if let (Some(id), Some(kind)) = (channel.get("id").as_ref().and_then(id_of), channel.get("type").and_then(|v| v.unsigned())) {
         channels.push(Channel { id, kind, recipients: ids });
      }
   }
   if let Some(channel) = logic::find_dm(&channels, user) {
      return Ok((channel, name));
   }
   let (answer, body) =
      change(WriteMethod::Post, "/users/@me/channels", Some(logic::open_dm_body(user))).await?;
   if answer != Answer::Done {
      return Err("could not open the DM".to_owned());
   }
   let channel = Value::parse(&body).ok_or("the DM answer is not JSON")?;
   let id = channel.get("id").as_ref().and_then(id_of).ok_or("the DM has no id")?;
   let name = channel
      .get("recipients")
      .map(|list| list.items())
      .unwrap_or_default()
      .first()
      .and_then(display_name);
   Ok((id, name))
}

fn parse_page(list: &Value) -> Vec<Message> {
   list
      .items()
      .iter()
      .filter_map(|message| {
         Some(Message {
            id:          message.get("id").as_ref().and_then(id_of)?,
            kind:        message.get("type").and_then(|v| v.unsigned()).unwrap_or(0),
            author:      message.get("author")?.get("id").as_ref().and_then(id_of)?,
            content:     message.get("content").and_then(|v| v.text()).unwrap_or_default(),
            attachments: message.get("attachments").map(|list| list.items().len()).unwrap_or(0),
         })
      })
      .collect()
}

fn record(kill: Kill, message: &Message) {
   let line = logic::feed_line(kill, message, LINE_WIDTH);
   JOB.with_borrow_mut(|job| {
      if let Some(job) = job {
         match kill {
            Kill::Deleted => job.deleted += 1,
            Kill::Failed => job.failed += 1,
            Kill::Gone => {},
         }
         job.feed.push(line.clone(), FEED_LINES);
      }
   });
   show_line(&line, FEED_LINES);
   refresh();
}

/// Walks the DM newest to oldest, deleting your messages until done or stopped.
async fn run(me: u64, channel: u64) -> Status {
   set_status(Status::Running);
   let options = Options::load();
   let gap = logic::whole(options.delete_delay_ms, 50, 10_000);
   let mut before = None;
   loop {
      if STOP.get() {
         return Status::Stopped;
      }
      let page = match read(&logic::page_path(channel, before)).await {
         Ok(list) => parse_page(&list),
         Err(err) => return Status::Error(err),
      };
      JOB.with_borrow_mut(|job| {
         if let Some(job) = job {
            job.scanned += page.len();
         }
      });
      refresh();
      for message in page.iter().filter(|message| logic::deletable(message, me)) {
         if STOP.get() {
            return Status::Stopped;
         }
         let kill = match change(WriteMethod::Delete, &logic::message_path(channel, message.id), None).await {
            Ok((Answer::Done, _)) => Kill::Deleted,
            Ok((Answer::Gone, _)) => Kill::Gone,
            Ok((_, _)) | Err(_) => Kill::Failed,
         };
         record(kill, message);
         sleep(gap).await;
      }
      match logic::next_before(&page) {
         Some(next) => before = Some(next),
         None => return Status::Done,
      }
      sleep(PAGE_GAP_MS).await;
   }
}

async fn confirmed() -> bool {
   if !Options::load().confirm {
      return true;
   }
   let options = vec![
      Choice { label: "Purge everything".to_owned(), icon: None, danger: true },
      Choice { label: "Cancel".to_owned(), icon: None, danger: false },
   ];
   let body = "Every message you sent in your DMs with this person gets deleted, newest first. This can't be undone.";
   choose(Some("Purge DMs?".to_owned()), Some(body.to_owned()), options).await == Some(0)
}

fn running() -> bool {
   JOB.with_borrow(|job| job.as_ref().is_some_and(|job| !job.status.finished()))
}

async fn start(user: u64) {
   if running() {
      let other = JOB.with_borrow(|job| job.as_ref().filter(|job| job.user != user).map(|job| job.name.clone()));
      if let Some(name) = other {
         toast(&format!("A purge of DMs with {name} is still running. Stop it first."));
      }
      if let Err(err) = open_view() {
         write(Level::Warn, &format!("purge-dms: dialog: {}", err.name()));
      }
      return;
   }
   let Some(me) = current_user() else {
      toast("Discord isn't ready yet. Try again in a moment.");
      return;
   };
   if !confirmed().await || running() {
      return;
   }
   STOP.set(false);
   JOB.set(Some(Job {
      user,
      name: "this person".to_owned(),
      deleted: 0,
      failed: 0,
      scanned: 0,
      status: Status::Finding,
      feed: Feed::default(),
   }));
   let end = match find_dm(user).await {
      Ok((channel, name)) => {
         JOB.with_borrow_mut(|job| {
            if let (Some(job), Some(name)) = (job, name) {
               job.name = name;
            }
         });
         if let Err(err) = open_view() {
            write(Level::Warn, &format!("purge-dms: dialog: {}", err.name()));
         }
         run(me, channel).await
      },
      Err(err) => Status::Error(err),
   };
   if let Status::Error(why) = &end {
      write(Level::Warn, &format!("purge-dms: {why}"));
   }
   set_status(end.clone());
}

struct PurgeDms;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [discord_read, discord_write],
   enabled: false,
   warning: "Deletes every message you sent in a DM when you use it",
   description: "Adds Purge DMs to a person's right-click menu, deleting your messages in your DM with them, newest first, with a live count and a Stop button",
   version: "0.1.1",
   author: "DavidHiFi",
)]
impl Plugin for PurgeDms {
   async fn init() -> Result<(), String> {
      add_row()
   }

   fn menu_action_visible(_tag: u32, target: MenuTarget, id: u64) -> bool {
      matches!(target, MenuTarget::User) && current_user().is_some_and(|me| me != id)
   }

   async fn menu_action(_tag: u32, _child: Option<u32>, target: MenuTarget, id: u64) {
      if matches!(target, MenuTarget::User) && current_user() != Some(id) {
         start(id).await;
      }
   }

   async fn ui_event(tag: u32, event: UiEvent, _place: Place) {
      match (tag, event) {
         (FOOTER, UiEvent::Press) => {
            if running() && !Options::load().keep_running {
               STOP.set(true);
               set_status(Status::Stopping);
            } else {
               VIEW.set(None);
            }
         },
         (DIALOG, UiEvent::Dismissed) => {
            VIEW.set(None);
            if running() {
               STOP.set(true);
               set_status(Status::Stopping);
            }
         },
         _ => {},
      }
   }

   async fn account_switched(_user: u64) {
      STOP.set(true);
      VIEW.set(None);
   }
}
