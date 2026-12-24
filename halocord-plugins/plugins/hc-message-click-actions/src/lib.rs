//! Message Click Actions (Vencord): single, double and triple clicks on a
//! message each run an action, with a key held or without.
//!
//! The press itself is asked on Discord's UI thread, so it only picks the
//! action. The work runs after, once the mouse button is up, which is how a
//! click is told from the start of a text selection. Editing is the one thing
//! Discord only does on the press, so it starts at once.

mod logic;

use std::{
   cell::RefCell,
   collections::HashMap,
};

use exports::sunbird::plugin::ui_handler;
use logic::{
   Action,
   Held,
   Key,
   Plan,
   Rules,
};
use sunbird::plugin::{
   discord::get,
   discord_write::{
      Write,
      WriteMethod,
      command,
      send,
   },
   entities::Message,
   host::{
      current_user,
      defer,
      now,
      sleep,
   },
   json::Value,
   log::{
      Level,
      write,
   },
   stores::{
      Cell,
      sql,
   },
   types::Place,
   ui::{
      Align,
      Button,
      ButtonStyle,
      Click,
      Component,
      Dialog,
      DialogSize,
      Gesture,
      Input,
      InputStyle,
      Mounted,
      Node,
      Space,
      Stack,
      UiError,
      add_click,
      copy,
      insert_composer,
      navigate,
      open_dialog,
      open_url,
      pointer_held,
      toast,
   },
};

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum ClickAction {
   #[choice(value = "NONE", label = "None")]
   None,
   #[choice(value = "DELETE", label = "Delete")]
   Delete,
   #[choice(value = "COPY_LINK", label = "Copy Link")]
   CopyLink,
   #[choice(value = "COPY_ID", label = "Copy ID")]
   CopyId,
   #[choice(value = "COPY_CONTENT", label = "Copy Content")]
   CopyContent,
   #[choice(value = "COPY_USER_ID", label = "Copy User ID")]
   CopyUserId,
   #[choice(value = "EDIT", label = "Edit")]
   Edit,
   #[choice(value = "REPLY", label = "Reply")]
   Reply,
   #[choice(value = "REACT", label = "React")]
   React,
   #[choice(value = "OPEN_THREAD", label = "Open Thread")]
   OpenThread,
   #[choice(value = "OPEN_TAB", label = "Open Tab")]
   OpenTab,
}

impl ClickAction {
   const fn get(self) -> Action {
      match self {
         Self::None => Action::None,
         Self::Delete => Action::Delete,
         Self::CopyLink => Action::CopyLink,
         Self::CopyId => Action::CopyId,
         Self::CopyContent => Action::CopyContent,
         Self::CopyUserId => Action::CopyUserId,
         Self::Edit => Action::Edit,
         Self::Reply => Action::Reply,
         Self::React => Action::React,
         Self::OpenThread => Action::OpenThread,
         Self::OpenTab => Action::OpenTab,
      }
   }
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum DoubleOwn {
   #[choice(value = "NONE", label = "None")]
   None,
   #[choice(value = "DELETE", label = "Delete")]
   Delete,
   #[choice(value = "REPLY", label = "Reply")]
   Reply,
   #[choice(value = "EDIT", label = "Edit")]
   Edit,
   #[choice(value = "QUOTE", label = "Quote")]
   Quote,
   #[choice(value = "COPY_CONTENT", label = "Copy Content")]
   CopyContent,
   #[choice(value = "COPY_LINK", label = "Copy Link")]
   CopyLink,
   #[choice(value = "COPY_ID", label = "Copy ID")]
   CopyId,
   #[choice(value = "COPY_USER_ID", label = "Copy User ID")]
   CopyUserId,
   #[choice(value = "REACT", label = "React")]
   React,
   #[choice(value = "PIN", label = "Pin")]
   Pin,
}

impl DoubleOwn {
   const fn get(self) -> Action {
      match self {
         Self::None => Action::None,
         Self::Delete => Action::Delete,
         Self::Reply => Action::Reply,
         Self::Edit => Action::Edit,
         Self::Quote => Action::Quote,
         Self::CopyContent => Action::CopyContent,
         Self::CopyLink => Action::CopyLink,
         Self::CopyId => Action::CopyId,
         Self::CopyUserId => Action::CopyUserId,
         Self::React => Action::React,
         Self::Pin => Action::Pin,
      }
   }
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum DoubleOthers {
   #[choice(value = "NONE", label = "None")]
   None,
   #[choice(value = "DELETE", label = "Delete")]
   Delete,
   #[choice(value = "REPLY", label = "Reply")]
   Reply,
   #[choice(value = "QUOTE", label = "Quote")]
   Quote,
   #[choice(value = "COPY_CONTENT", label = "Copy Content")]
   CopyContent,
   #[choice(value = "COPY_LINK", label = "Copy Link")]
   CopyLink,
   #[choice(value = "COPY_ID", label = "Copy ID")]
   CopyId,
   #[choice(value = "COPY_USER_ID", label = "Copy User ID")]
   CopyUserId,
   #[choice(value = "REACT", label = "React")]
   React,
   #[choice(value = "PIN", label = "Pin")]
   Pin,
}

impl DoubleOthers {
   const fn get(self) -> Action {
      match self {
         Self::None => Action::None,
         Self::Delete => Action::Delete,
         Self::Reply => Action::Reply,
         Self::Quote => Action::Quote,
         Self::CopyContent => Action::CopyContent,
         Self::CopyLink => Action::CopyLink,
         Self::CopyId => Action::CopyId,
         Self::CopyUserId => Action::CopyUserId,
         Self::React => Action::React,
         Self::Pin => Action::Pin,
      }
   }
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum ClickKey {
   #[choice(value = "NONE", label = "None")]
   None,
   #[choice(value = "SHIFT", label = "Shift")]
   Shift,
   #[choice(value = "CTRL", label = "Ctrl")]
   Ctrl,
   #[choice(value = "ALT", label = "Alt")]
   Alt,
}

impl ClickKey {
   const fn get(self) -> Key {
      match self {
         Self::None => Key::None,
         Self::Shift => Key::Shift,
         Self::Ctrl => Key::Ctrl,
         Self::Alt => Key::Alt,
      }
   }
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum SingleKey {
   #[choice(value = "BACKSPACE", label = "Backspace")]
   Backspace,
   #[choice(value = "DELETE", label = "Delete")]
   Delete,
   #[choice(value = "NONE", label = "None")]
   None,
   #[choice(value = "SHIFT", label = "Shift")]
   Shift,
   #[choice(value = "CTRL", label = "Ctrl")]
   Ctrl,
   #[choice(value = "ALT", label = "Alt")]
   Alt,
}

impl SingleKey {
   const fn get(self) -> Key {
      match self {
         Self::Backspace => Key::Backspace,
         Self::Delete => Key::Delete,
         Self::None => Key::None,
         Self::Shift => Key::Shift,
         Self::Ctrl => Key::Ctrl,
         Self::Alt => Key::Alt,
      }
   }
}

#[derive(sunbird_sdk::Settings)]
#[expect(clippy::struct_excessive_bools, reason = "each is its own switch on the settings page")]
struct Options {
   #[setting(
      key = "singleClickAction",
      title = "Single Click Action",
      description = "Action on single click (your messages)",
      default = ClickAction::Delete
   )]
   single_click_action: ClickAction,
   #[setting(
      key = "singleClickModifier",
      title = "Single Click Modifier",
      description = "Modifier required for single click action (your messages)",
      default = SingleKey::Backspace
   )]
   single_click_modifier: SingleKey,
   #[setting(
      key = "singleClickOthersAction",
      title = "Single Click Others Action",
      description = "Action on single click (others' messages)",
      default = ClickAction::Delete
   )]
   single_click_others_action: ClickAction,
   #[setting(
      key = "singleClickOthersModifier",
      title = "Single Click Others Modifier",
      description = "Modifier required for single click action (others' messages)",
      default = SingleKey::Backspace
   )]
   single_click_others_modifier: SingleKey,
   #[setting(
      key = "doubleClickAction",
      title = "Double Click Action",
      description = "Action on double-click (your messages)",
      default = DoubleOwn::Edit
   )]
   double_click_action: DoubleOwn,
   #[setting(
      key = "doubleClickOthersAction",
      title = "Double Click Others Action",
      description = "Action on double-click (others' messages)",
      default = DoubleOthers::Reply
   )]
   double_click_others_action: DoubleOthers,
   #[setting(
      key = "doubleClickModifier",
      title = "Double Click Modifier",
      description = "Modifier required for double-click action",
      default = ClickKey::None
   )]
   double_click_modifier: ClickKey,
   #[setting(
      key = "tripleClickAction",
      title = "Triple Click Action",
      description = "Action on triple-click",
      default = ClickAction::React
   )]
   triple_click_action: ClickAction,
   #[setting(
      key = "tripleClickModifier",
      title = "Triple Click Modifier",
      description = "Modifier required for triple-click action",
      default = ClickKey::None
   )]
   triple_click_modifier: ClickKey,
   #[setting(
      key = "reactEmoji",
      title = "React Emoji",
      description = "Emoji to use for react actions.",
      default = "💀"
   )]
   react_emoji: String,
   #[setting(
      key = "addAdditionalReacts",
      title = "Add Additional Reacts",
      description = "Also add additional configured reaction emojis",
      default = false
   )]
   add_additional_reacts: bool,
   #[setting(
      key = "additionalReactEmojis",
      title = "Additional React Emojis",
      description = "Additional emojis to add when using React action (comma/newline separated, max 8)",
      multiline,
      default = ""
   )]
   additional_react_emojis: String,
   #[setting(
      key = "disableInDms",
      title = "Disable In Dms",
      description = "Disable all click actions in direct messages",
      default = false
   )]
   disable_in_dms: bool,
   #[setting(
      key = "disableInSystemDms",
      title = "Disable In System Dms",
      description = "Disable all click actions in system DMs",
      default = true
   )]
   disable_in_system_dms: bool,
   #[setting(
      key = "clickTimeout",
      title = "Click Timeout",
      description = "Timeout to distinguish double/triple clicks (ms)",
      default = 300.0
   )]
   click_timeout: f64,
   #[setting(
      key = "doubleClickHoldThreshold",
      title = "Double Click Hold Threshold",
      description = "Max hold time for double-click actions (ms). Holding longer allows text selection",
      default = 150.0
   )]
   double_click_hold_threshold: f64,
   #[setting(
      key = "deferDoubleClickForTriple",
      title = "Defer Double Click For Triple",
      description = "Delay double-click to allow triple-click actions (disables triple-click when off)",
      default = false
   )]
   defer_double_click_for_triple: bool,
   #[setting(
      key = "selectionHoldTimeout",
      title = "Selection Hold Timeout",
      description = "Timeout to allow text selection (ms)",
      default = 300.0
   )]
   selection_hold_timeout: f64,
   #[setting(
      key = "quoteWithReply",
      title = "Quote With Reply",
      description = "When quoting, also reply to the message",
      default = true
   )]
   quote_with_reply: bool,
}

const RUN: u32 = 1;
const CHANNEL: u32 = 2;
const DIALOG: u32 = 10;
const NAME: u32 = 11;
const CREATE: u32 = 12;
const CANCEL: u32 = 13;

/// How often a held button is looked at, only between a press that starts an
/// action and its release.
const LOOK_MS: u32 = 15;
/// Discord limits reactions to about one in this long.
const BETWEEN_REACTIONS_MS: u32 = 300;
const DIRECT_MESSAGE: u64 = 1;

/// The pressed message, copied before the press handler returns.
#[derive(Clone)]
struct Target {
   id:      u64,
   channel: u64,
   author:  u64,
   content: String,
   kind:    u64,
   flags:   u64,
   pinned:  bool,
   /// Its thread, when it started one.
   thread:  Option<u64>,
   /// The reactions on it that are yours, as [`logic::emoji`] writes them.
   mine:    Vec<String>,
}

struct Job {
   plan:   Plan,
   shift:  bool,
   own:    bool,
   target: Target,
}

#[derive(Clone, Copy)]
struct Channel {
   kind:  u64,
   guild: Option<u64>,
}

#[derive(Default)]
struct State {
   clicks:   Option<Mounted>,
   jobs:     HashMap<u64, Job>,
   next:     u64,
   /// The single and the double click waiting for another press.
   single:   Option<u64>,
   double:   Option<u64>,
   channels: HashMap<u64, Channel>,
   thread:   Option<(Target, String, Mounted)>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped to the range first")]
const fn millis(setting: f64) -> u32 {
   setting.clamp(0.0, 5000.0) as u32
}

fn rules(options: &Options, own: bool) -> Rules {
   Rules {
      single:    if own {
         (options.single_click_action.get(), options.single_click_modifier.get())
      } else {
         (options.single_click_others_action.get(), options.single_click_others_modifier.get())
      },
      double:    (
         if own { options.double_click_action.get() } else { options.double_click_others_action.get() },
         options.double_click_modifier.get(),
      ),
      triple:    (options.triple_click_action.get(), options.triple_click_modifier.get()),
      defer:     options.defer_double_click_for_triple,
      timeout:   millis(options.click_timeout),
      quick:     millis(options.double_click_hold_threshold),
      selection: millis(options.selection_hold_timeout),
   }
}

fn id_of(value: &Value) -> Option<u64> {
   value.unsigned().or_else(|| value.text()?.parse().ok())
}

fn target(message: &Message, json: &Value) -> Option<Target> {
   let mine = json
      .get("reactions")
      .map(|list| list.items())
      .unwrap_or_default()
      .iter()
      .filter(|reaction| reaction.get("me").and_then(|me| me.boolean()) == Some(true))
      .filter_map(|reaction| {
         let emoji = reaction.get("emoji")?;
         let name = emoji.get("name")?.text()?;
         Some(match emoji.get("id").as_ref().and_then(id_of) {
            Some(id) => format!("{name}:{id}"),
            None => name,
         })
      })
      .collect();
   Some(Target {
      id: message.id()?,
      channel: message.channel()?,
      author: message.author()?.id()?,
      content: message.content().unwrap_or_default(),
      kind: json.get("type").and_then(|kind| kind.unsigned()).unwrap_or(0),
      flags: json.get("flags").and_then(|flags| flags.unsigned()).unwrap_or(0),
      pinned: json.get("pinned").and_then(|pinned| pinned.boolean()).unwrap_or(false),
      thread: json.get("thread").and_then(|thread| thread.get("id")).as_ref().and_then(id_of),
      mine,
   })
}

/// Whether the settings leave this message's channel alone. A channel not
/// looked up yet counts as a direct message.
fn left_alone(options: &Options, channel: u64, json: &Value) -> bool {
   let system = json
      .get("author")
      .and_then(|author| author.get("system"))
      .and_then(|system| system.boolean())
      .unwrap_or(false);
   if !(options.disable_in_dms || system && options.disable_in_system_dms) {
      return false;
   }
   STATE
      .with_borrow(|state| state.channels.get(&channel).copied())
      .is_none_or(|channel| channel.kind == DIRECT_MESSAGE)
}

fn channel_of(json: &Value) -> Channel {
   Channel {
      kind:  json.get("type").and_then(|kind| kind.unsigned()).unwrap_or(0),
      guild: json.get("guild_id").as_ref().and_then(id_of),
   }
}

/// What kind of channel `id` is, from the client's cache or Discord.
async fn look_up(id: u64) -> Option<Channel> {
   if let Some(known) = STATE.with_borrow(|state| state.channels.get(&id).copied()) {
      return Some(known);
   }
   let query = "SELECT CAST(v AS TEXT) FROM channels WHERE k LIKE ? LIMIT 1".to_owned();
   let cached = sql(query, vec![format!("%:{id:020}")])
      .await
      .ok()
      .and_then(|rows| rows.rows.into_iter().next()?.into_iter().next())
      .and_then(|cell| {
         match cell {
            Cell::Text(text) => Value::parse(&text),
            _ => None,
         }
      });
   let json = match cached {
      Some(json) => json,
      None => {
         let reply = get(format!("/channels/{id}")).await.ok()?;
         if reply.status != 200 {
            return None;
         }
         Value::parse(&reply.body)?
      },
   };
   let channel = channel_of(&json);
   STATE.with_borrow_mut(|state| state.channels.insert(id, channel));
   Some(channel)
}

/// Sends a request and gives its status, or 0 when none came.
async fn ask(method: WriteMethod, path: String, body: Option<String>) -> u16 {
   match send(Write { method, path, body }).await {
      Ok(response) => response.status,
      Err(err) => {
         write(Level::Warn, &format!("hc-message-click-actions: request failed: {}", err.name()));
         0
      },
   }
}

async fn react(options: &Options, target: &Target) {
   let extra = options.add_additional_reacts.then_some(options.additional_react_emojis.as_str());
   for (index, emoji) in logic::emojis(&options.react_emoji, extra).iter().enumerate() {
      if index > 0 {
         sleep(BETWEEN_REACTIONS_MS).await;
      }
      let path = format!(
         "/channels/{}/messages/{}/reactions/{}/@me",
         target.channel,
         target.id,
         logic::encode(emoji)
      );
      let method = if index == 0 && target.mine.contains(emoji) {
         WriteMethod::Delete
      } else {
         WriteMethod::Put
      };
      if ask(method, path, None).await == 403 {
         toast("Cannot react: Missing permissions");
         return;
      }
   }
}

async fn reply(target: &Target, own: bool, mention: bool) {
   let in_guild = look_up(target.channel).await.is_some_and(|channel| channel.guild.is_some());
   let args = logic::reply_args(target.channel, target.id, target.author, mention, in_guild && !own);
   if let Err(err) = command("set_pending_reply".to_owned(), args).await {
      write(Level::Warn, &format!("hc-message-click-actions: reply refused: {err}"));
   }
}

async fn message_link(target: &Target) -> String {
   let guild = look_up(target.channel).await.and_then(|channel| channel.guild);
   logic::link(guild, target.channel, target.id)
}

fn button(tag: u32, label: &str, style: ButtonStyle) -> Result<Node, UiError> {
   Node::create(
      tag,
      &Component::Button(Button { label: label.to_owned(), icon: None, style, active: false, disabled: false }),
   )
}

fn ask_thread_name(target: Target) -> Result<(), UiError> {
   let root = Node::create(DIALOG, &Component::Column(Stack { gap: Space::Sm, align: Align::Start, wrap: false }))?;
   let name = Node::create(
      NAME,
      &Component::Input(Input {
         initial:     String::new(),
         placeholder: logic::thread_name("", &target.content),
         style:       InputStyle::Plain,
         multiline:   false,
      }),
   )?;
   root.insert(&name, None);
   let footer = Node::create(DIALOG, &Component::Row(Stack { gap: Space::Sm, align: Align::End, wrap: false }))?;
   footer.insert(&button(CANCEL, "Cancel", ButtonStyle::Secondary)?, None);
   footer.insert(&button(CREATE, "Create Thread", ButtonStyle::Primary)?, None);
   let dialog = Dialog {
      title:    "Create Thread".to_owned(),
      subtitle: Some("Thread Name".to_owned()),
      size:     DialogSize::Small,
   };
   let mounted = open_dialog(&dialog, &root, Some(&footer))?;
   STATE.with_borrow_mut(|state| state.thread = Some((target, String::new(), mounted)));
   Ok(())
}

async fn create_thread(typed: Option<String>) {
   let Some((target, name, dialog)) = STATE.with_borrow_mut(|state| state.thread.take()) else {
      return;
   };
   drop(dialog);
   let name = logic::thread_name(&typed.unwrap_or(name), &target.content);
   let body = format!("{{\"name\":{}}}", hcs_logic::json::string(&name));
   let path = format!("/channels/{}/messages/{}/threads", target.channel, target.id);
   match ask(WriteMethod::Post, path, Some(body)).await {
      200..300 => {
         let guild = look_up(target.channel).await.and_then(|channel| channel.guild);
         let _ = navigate(guild, target.id, None);
      },
      status => toast(&format!("Discord did not create the thread ({status})")),
   }
}

async fn act(job: Job) {
   let Job { plan, shift, own, target } = job;
   let options = Options::load();
   match plan.action {
      // Editing ran on the press.
      Action::None | Action::Edit => {},
      Action::Delete => {
         let path = format!("/channels/{}/messages/{}", target.channel, target.id);
         ask(WriteMethod::Delete, path, None).await;
      },
      Action::CopyLink => {
         copy(&message_link(&target).await);
         toast("Link copied!");
      },
      Action::CopyId => {
         copy(&target.id.to_string());
         toast("Message ID copied!");
      },
      Action::CopyContent => {
         copy(&target.content);
         toast("Message content copied!");
      },
      Action::CopyUserId => {
         copy(&target.author.to_string());
         toast("User ID copied!");
      },
      Action::Reply => {
         if logic::replyable(target.kind, target.flags) {
            reply(&target, own, !shift || plan.key == Key::Shift).await;
         }
      },
      Action::Quote => {
         if !logic::replyable(target.kind, target.flags) {
            toast("Cannot quote this message type");
         } else if !target.content.is_empty() {
            if let Err(err) = insert_composer(&logic::quote(&target.content)) {
               write(Level::Warn, &format!("hc-message-click-actions: no message box: {}", err.name()));
               return;
            }
            if options.quote_with_reply {
               reply(&target, own, false).await;
            }
         }
      },
      Action::Pin => {
         let path = format!("/channels/{}/messages/pins/{}", target.channel, target.id);
         let method = if target.pinned { WriteMethod::Delete } else { WriteMethod::Put };
         if ask(method, path, None).await == 403 {
            toast("Cannot pin: Missing permissions");
         }
      },
      Action::React => react(&options, &target).await,
      Action::OpenThread => {
         if let Some(thread) = target.thread {
            let guild = look_up(target.channel).await.and_then(|channel| channel.guild);
            let _ = navigate(guild, thread, None);
         } else if let Err(err) = ask_thread_name(target) {
            write(Level::Warn, &format!("hc-message-click-actions: no dialog: {}", err.name()));
         }
      },
      Action::OpenTab => {
         if let Err(err) = open_url(&message_link(&target).await) {
            write(Level::Warn, &format!("hc-message-click-actions: no browser: {}", err.name()));
         }
      },
   }
}

/// Waits for the button to come up and for a press that would replace this
/// one. False when the action is off.
async fn settled(id: u64, plan: Plan) -> bool {
   let pressed = now();
   let passed = || u32::try_from(now().saturating_sub(pressed)).unwrap_or(u32::MAX);
   while pointer_held() == Some(true) {
      if passed() >= plan.hold {
         return false;
      }
      sleep(LOOK_MS).await;
   }
   if plan.wait == 0 {
      return true;
   }
   sleep(plan.wait.saturating_sub(passed())).await;
   STATE.with_borrow(|state| state.single == Some(id) || state.double == Some(id))
}

struct MessageClickActions;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway, discord_read, discord_write],
   description: "Customize click actions on messages.",
   version: "0.2.0",
   author: "DavidHiFi",
)]
impl Plugin for MessageClickActions {
   async fn init() -> Result<(), String> {
      let clicks = add_click(RUN).map_err(|err| err.name().to_owned())?;
      STATE.with_borrow_mut(|state| state.clicks = Some(clicks));
      Ok(())
   }

   async fn place_changed(place: Place) {
      if let Some(channel) = place.channel {
         look_up(channel).await;
      }
   }

   fn clicked(_tag: u32, message: &Message, click: Click) -> Option<Gesture> {
      STATE.with_borrow_mut(|state| {
         state.single = None;
         if click.count >= 2 {
            state.double = None;
         }
      });
      let held = Held::new(&[
         (Key::Shift, click.shift),
         (Key::Ctrl, click.ctrl),
         (Key::Alt, click.alt),
         (Key::Backspace, click.backspace),
         (Key::Delete, click.delete),
      ]);
      let options = Options::load();
      let own = current_user().is_some_and(|me| {
         message
            .author()
            .and_then(|author| author.id())
            .is_some_and(|author| author == me)
      });
      let plan = logic::plan(click.count, held, &rules(&options, own))?;
      let json = message.json();
      let target = target(message, &json)?;
      if left_alone(&options, target.channel, &json) {
         defer(CHANNEL, target.channel);
         return None;
      }
      if plan.action == Action::Edit {
         return own.then_some(Gesture::Edit);
      }
      let id = STATE.with_borrow_mut(|state| {
         let id = state.next;
         state.next += 1;
         if plan.wait > 0 {
            if click.count == 1 {
               state.single = Some(id);
            } else {
               state.double = Some(id);
            }
         }
         state.jobs.insert(id, Job { plan, shift: click.shift, own, target });
         id
      });
      defer(RUN, id);
      None
   }

   async fn deferred(tag: u32, id: u64) {
      if tag == CHANNEL {
         look_up(id).await;
         return;
      }
      let Some(job) = STATE.with_borrow_mut(|state| state.jobs.remove(&id)) else {
         return;
      };
      if settled(id, job.plan).await {
         act(job).await;
      }
   }

   async fn ui_event(tag: u32, event: ui_handler::Event, _place: Place) {
      match (tag, event) {
         (NAME, ui_handler::Event::Input(text)) => STATE.with_borrow_mut(|state| {
            if let Some((_, name, _)) = &mut state.thread {
               *name = text;
            }
         }),
         (NAME, ui_handler::Event::Submit(text)) => create_thread(Some(text)).await,
         (CREATE, ui_handler::Event::Press) => create_thread(None).await,
         (CANCEL, ui_handler::Event::Press) | (DIALOG, ui_handler::Event::Dismissed) => {
            drop(STATE.with_borrow_mut(|state| state.thread.take()));
         },
         _ => {},
      }
   }
}
