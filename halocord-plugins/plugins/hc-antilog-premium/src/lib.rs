mod logic;

use std::{
   cell::{
      Cell as Flag,
      RefCell,
   },
   collections::VecDeque,
};

use logic::{
   Entry,
   Mode,
};
use sunbird::plugin::{
   commands::{
      Argument,
      Command,
      Outcome,
      Parameter,
      ParameterKind,
      Value as CommandValue,
      declare,
   },
   discord::get,
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   entities::Message,
   host::{
      current_user,
      sleep,
   },
   json::Value,
   log::{
      Level,
      write,
   },
   rewrite::{
      LocalOverride,
      hide_message,
   },
   types::{
      Icon,
      Place,
   },
   ui::{
      Action,
      Choice,
      MessageAction,
      add_message_action,
      choose,
      toast,
   },
};

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Style {
   #[choice(value = "ghostEdit", label = "Ghost Edit (Edit to placeholder then delete + purge locally)")]
   GhostEdit,
   #[choice(value = "direct", label = "Direct Delete (Instant server delete + purge locally)")]
   Direct,
   #[choice(value = "nonce", label = "Nonce Overwrite (Send replacement with nonce then delete)")]
   Nonce,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "mode",
      title = "How to delete",
      description = "Edit, then delete leaves loggers only the replacement text",
      default = Style::GhostEdit
   )]
   mode:                Style,
   #[setting(
      key = "replacementMessage",
      title = "Replacement text",
      description = "What the message is changed to before it goes",
      default = "\u{2093}"
   )]
   replacement_message: String,
   #[setting(
      key = "delay",
      title = "Wait before deleting (ms)",
      description = "Time between the edit and the delete",
      default = 150.0
   )]
   delay:               f64,
   #[setting(
      key = "accentColor",
      title = "Button colour",
      description = "The bin icon's colour, as #rrggbb",
      default = "#ed4245"
   )]
   accent_color:        String,
   #[setting(
      key = "purgeInterval",
      title = "Pause between purge deletes (ms)",
      description = "Time between each message /silentpurgeenhanced deletes. Never less than 250",
      default = 500.0
   )]
   purge_interval:      f64,
   #[setting(
      key = "maxPurgeCount",
      title = "Most messages per purge",
      description = "The largest count /silentpurgeenhanced takes, from 1 to 999999",
      default = 100.0
   )]
   max_purge_count:     f64,
   #[setting(
      key = "confirmPurge",
      title = "Ask before a purge",
      description = "Show a yes or no box before /silentpurgeenhanced deletes anything",
      default = true
   )]
   confirm_purge:       bool,
   #[setting(
      key = "purgeLocalLoggers",
      title = "Hide it from your own logger",
      description = "Completely purge the message from your own chat too, so a message logger never \
                     shows it in red",
      default = true
   )]
   purge_local:         bool,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Delete,
   Purge,
}

#[derive(Default)]
struct Handles {
   row:     Option<Action>,
   command: Option<Command>,
   /// Deleted messages kept out of your own chat, newest last.
   hidden:  VecDeque<LocalOverride>,
}

thread_local! {
   static HANDLES: RefCell<Handles> = RefCell::new(Handles::default());
   static PURGING: Flag<bool> = const { Flag::new(false) };
}

const MIN_INTERVAL_MS: u32 = 250;
const PAGE_GAP_MS: u32 = 100;
const TRIES: u32 = 3;
const MAX_HIDDEN: usize = 500;

fn mode() -> Mode {
   match Options::load().mode {
      Style::GhostEdit => Mode::GhostEdit,
      Style::Direct => Mode::Direct,
      Style::Nonce => Mode::Nonce,
   }
}

fn add_row(color: &str) -> Result<(), String> {
   HANDLES.with_borrow_mut(|handles| handles.row = None);
   let row = MessageAction {
      row:         Choice {
         label:  "AntiLog Delete".to_owned(),
         icon:   Some(Icon::Svg(logic::trash_svg(color))),
         danger: true,
      },
      priority:    0,
      conditional: true,
      children:    Vec::new(),
   };
   let action = add_message_action(Hook::Delete.into(), &row)
      .map_err(|err| format!("message row: {}", err.name()))?;
   HANDLES.with_borrow_mut(|handles| handles.row = Some(action));
   Ok(())
}

/// Sends one change, waiting and trying again when Discord asks it to slow down.
async fn send_paced(method: WriteMethod, path: &str, body: Option<String>) -> Result<String, String> {
   for _ in 0..TRIES {
      let request = Write {
         method,
         path: path.to_owned(),
         body: body.clone(),
      };
      match send(request).await {
         Ok(response) if (200..300).contains(&response.status) => return Ok(response.body),
         Ok(response) if response.status == 429 => {
            let after = Value::parse(&response.body)
               .and_then(|body| body.get("retry_after"))
               .and_then(|value| value.number());
            sleep(logic::backoff_ms(after)).await;
         },
         Ok(response) => return Err(format!("Discord answered {}", response.status)),
         Err(err) => return Err(err.name().to_owned()),
      }
   }
   Err("Discord kept asking to slow down".to_owned())
}

fn id_of(value: &Value) -> Option<u64> {
   value.text().and_then(|text| text.parse().ok()).or_else(|| value.unsigned())
}

/// Takes a deleted message out of your own chat, so a local logger has nothing to keep.
async fn hide_locally(channel: u64, id: u64) {
   if !Options::load().purge_local {
      return;
   }
   match hide_message(channel, id).await {
      Ok(hidden) => HANDLES.with_borrow_mut(|handles| {
         if handles.hidden.len() >= MAX_HIDDEN {
            handles.hidden.pop_front();
         }
         handles.hidden.push_back(hidden);
      }),
      Err(err) => write(Level::Warn, &format!("antilog-premium: hide {id}: {err:?}")),
   }
}

/// Deletes one of your messages the way the setting says, then hides it here.
async fn antilog_delete(channel: u64, id: u64) -> Result<(), String> {
   delete(channel, id).await?;
   hide_locally(channel, id).await;
   Ok(())
}

async fn delete(channel: u64, id: u64) -> Result<(), String> {
   let options = Options::load();
   let text = logic::replacement(&options.replacement_message).to_owned();
   let message = format!("/channels/{channel}/messages/{id}");
   match mode() {
      Mode::Direct => {},
      Mode::GhostEdit => {
         send_paced(WriteMethod::Patch, &message, Some(logic::edit_body(&text))).await?;
         sleep(logic::whole(options.delay, 0, 60_000)).await;
      },
      Mode::Nonce => {
         let path = format!("/channels/{channel}/messages");
         let sent = send_paced(WriteMethod::Post, &path, Some(logic::nonce_body(&text, id))).await?;
         let wait = logic::whole(options.delay, 0, 60_000);
         sleep(wait).await;
         send_paced(WriteMethod::Delete, &message, None).await?;
         sleep(wait).await;
         if let Some(stand_in) = Value::parse(&sent).and_then(|body| body.get("id")).as_ref().and_then(id_of)
         {
            send_paced(WriteMethod::Delete, &format!("{path}/{stand_in}"), None).await?;
         }
         return Ok(());
      },
   }
   send_paced(WriteMethod::Delete, &message, None).await.map(drop)
}

/// Reads one page of history as (id, author) pairs.
async fn page(channel: u64, before: Option<u64>) -> Result<Vec<Entry>, String> {
   let response = get(logic::page_path(channel, before)).await.map_err(|err| err.name().to_owned())?;
   if response.status != 200 {
      return Err(format!("Discord answered {}", response.status));
   }
   let list = Value::parse(&response.body).ok_or("history is not JSON")?;
   Ok(list
      .items()
      .iter()
      .filter_map(|message| {
         Some(Entry {
            id:     message.get("id").as_ref().and_then(id_of)?,
            author: message.get("author")?.get("id").as_ref().and_then(id_of)?,
         })
      })
      .collect())
}

async fn confirm_purge(count: usize) -> bool {
   if !Options::load().confirm_purge {
      return true;
   }
   let options = vec![
      Choice {
         label:  "Delete them".to_owned(),
         icon:   None,
         danger: true,
      },
      Choice {
         label:  "Cancel".to_owned(),
         icon:   None,
         danger: false,
      },
   ];
   let body = format!("Up to {count} of your newest messages here get deleted. This can't be undone.");
   choose(Some("Silently purge?".to_owned()), Some(body), options).await == Some(0)
}

async fn purge(channel: u64, asked: i64) -> String {
   let Some(me) = current_user() else {
      return "User state not ready. Please try again in a moment.".to_owned();
   };
   let options = Options::load();
   let want = logic::purge_count(asked, logic::whole(options.max_purge_count, 1, 999_999));
   if want == 0 {
      return "Give a count of 1 or more.".to_owned();
   }
   if !confirm_purge(want).await {
      return "Purge cancelled.".to_owned();
   }
   let mut found = Vec::with_capacity(want);
   let mut before = None;
   loop {
      let entries = match page(channel, before).await {
         Ok(entries) => entries,
         Err(err) => {
            write(Level::Warn, &format!("antilog-premium: history read failed: {err}"));
            break;
         },
      };
      before = logic::take_mine(&entries, me, want, &mut found);
      if before.is_none() {
         break;
      }
      sleep(PAGE_GAP_MS).await;
   }
   let gap = logic::whole(options.purge_interval, MIN_INTERVAL_MS, 60_000);
   let (mut deleted, mut failed) = (0, 0);
   for (index, id) in found.iter().enumerate() {
      if index > 0 {
         sleep(gap).await;
      }
      match antilog_delete(channel, *id).await {
         Ok(()) => deleted += 1,
         Err(err) => {
            write(Level::Warn, &format!("antilog-premium: {id}: {err}"));
            failed += 1;
         },
      }
   }
   logic::purge_summary(deleted, failed)
}

struct AntilogPremium;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   tags: Hook,
   grants: [discord_read, discord_write, rewrite],
   enabled: false,
   warning: "Edits and deletes your messages when you use it",
   description: "Adds AntiLog Delete to your own messages and /silentpurgeenhanced, which delete so message loggers keep only a stand-in",
   version: "0.1.2",
   author: "DavidHiFi",
)]
impl Plugin for AntilogPremium {
   async fn init() -> Result<(), String> {
      add_row(&Options::load().accent_color)?;
      let command = declare(
         Hook::Purge.into(),
         "silentpurgeenhanced",
         "Silently deletes your newest messages in this channel",
         None,
         &[Parameter {
            name:        "count".to_owned(),
            description: "How many of your messages to delete".to_owned(),
            kind:        ParameterKind::Integer,
            required:    true,
         }],
      )
      .map_err(|err| format!("/silentpurgeenhanced: {err:?}"))?;
      HANDLES.with_borrow_mut(|handles| handles.command = Some(command));
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      if matches!(key, OptionsKey::AccentColor) {
         let _ = add_row(&settings.accent_color);
      }
   }

   fn action_visible(_tag: Hook, message: &Message) -> bool {
      let me = current_user();
      me.is_some() && message.author().and_then(|author| author.id()) == me
   }

   async fn message_action(_tag: Hook, _child: Option<u32>, message: &Message) {
      let (Some(channel), Some(id)) = (message.channel(), message.id()) else {
         return;
      };
      if let Err(err) = antilog_delete(channel, id).await {
         write(Level::Warn, &format!("antilog-premium: {err}"));
         toast(&format!("AntiLog Delete failed: {err}"));
      }
   }

   async fn command_with(_tag: Hook, arguments: Vec<Argument>, place: Place) -> Outcome {
      let count = arguments.into_iter().find_map(|argument| match argument.value {
         CommandValue::Integer(count) => Some(count),
         _ => None,
      });
      let Some(channel) = place.channel else {
         return Outcome::Reply("Open a channel first.".to_owned());
      };
      if PURGING.get() {
         return Outcome::Reply("A purge is already running.".to_owned());
      }
      PURGING.set(true);
      let text = purge(channel, count.unwrap_or(0)).await;
      PURGING.set(false);
      Outcome::Reply(text)
   }
}
