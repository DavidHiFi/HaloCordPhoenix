mod logic;

use std::{
   cell::RefCell,
   collections::VecDeque,
};

use exports::sunbird::plugin::messages_handler;
use logic::{
   Change,
   Sed,
};
use sunbird::plugin::{
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   host::{
      current_user,
      defer,
   },
   json::Value,
   log::{
      Level,
      write,
   },
   messages::{
      SendHook,
      hook_send,
   },
   regex::{
      Pattern,
      PatternFlags,
   },
   stores::{
      Cell,
      sql,
   },
   types::Place,
   ui::toast,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "regexByDefault",
      title = "Regex by default",
      description = "Treat the find part as a regex unless the r flag is given, instead of the other way round",
      default = false
   )]
   regex_by_default: bool,
   #[setting(
      key = "showProblems",
      title = "Say when nothing changed",
      description = "Show a note when the pattern is broken, nothing matched, or there is no message of yours to edit",
      default = true
   )]
   show_problems:    bool,
   #[setting(
      key = "lookBack",
      title = "Messages to look through",
      description = "How many recent messages in the channel to search for your last one, from 10 to 200",
      default = 50.0
   )]
   look_back:        f64,
}

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {
   Send,
}

#[derive(sunbird_sdk::FromJson)]
struct Author {
   id: Option<u64>,
}

#[derive(sunbird_sdk::FromJson)]
struct Cached {
   author:      Option<Author>,
   content:     Option<String>,
   attachments: Option<Vec<Value>>,
   #[json(rename = "type")]
   kind:        Option<u64>,
}

/// Discord lets you edit normal messages (0) and replies (19).
fn editable(kind: Option<u64>) -> bool {
   matches!(kind, None | Some(0 | 19))
}

struct Target {
   id:        u64,
   content:   String,
   has_files: bool,
}

/// Commands waiting to run, at most this many.
const MAX_JOBS: usize = 8;

struct State {
   jobs: VecDeque<(u64, Sed)>,
   busy: bool,
   hook: Option<SendHook>,
}

thread_local! {
   static STATE: RefCell<State> = const { RefCell::new(State {
      jobs: VecDeque::new(),
      busy: false,
      hook: None,
   }) };
}

fn note(options: &Options, text: &str) {
   if options.show_problems {
      toast(text);
   }
}

/// Your newest editable message in `channel`, read from the client's cache.
async fn last_own(channel: u64, me: u64, look_back: u32) -> Option<Target> {
   let query = format!(
      "SELECT k, CAST(v AS TEXT) FROM messages WHERE k LIKE ? ORDER BY k DESC LIMIT {look_back}"
   );
   let rows = sql(query, vec![format!("{channel:020}:%")]).await.ok()?;
   for row in rows.rows {
      let mut cells = row.into_iter();
      let (Some(Cell::Text(key)), Some(value)) = (cells.next(), cells.next()) else {
         continue;
      };
      let text = match value {
         Cell::Text(text) => text,
         Cell::Blob(bytes) => match String::from_utf8(bytes) {
            Ok(text) => text,
            Err(_) => continue,
         },
         _ => continue,
      };
      let Some(message) = Cached::parse(&text) else {
         continue;
      };
      let mine = message.author.and_then(|author| author.id) == Some(me);
      if !mine || !editable(message.kind) {
         continue;
      }
      let Some(id) = key.rsplit(':').next().and_then(|id| id.parse().ok()) else {
         continue;
      };
      return Some(Target {
         id,
         content: message.content.unwrap_or_default(),
         has_files: message.attachments.is_some_and(|files| !files.is_empty()),
      });
   }
   None
}

/// The edited text, from the host's JavaScript regex so patterns behave as in the original.
fn apply(sed: &Sed, content: &str, regex_by_default: bool) -> Result<String, String> {
   let plan = logic::plan(sed, regex_by_default);
   let mut flags = PatternFlags::empty();
   for (on, flag) in [
      (plan.flags.global, PatternFlags::GLOBAL),
      (plan.flags.ignore_case, PatternFlags::IGNORE_CASE),
      (plan.flags.multiline, PatternFlags::MULTILINE),
      (plan.flags.dot_all, PatternFlags::DOT_ALL),
      (plan.flags.unicode, PatternFlags::UNICODE),
   ] {
      if on {
         flags |= flag;
      }
   }
   Ok(Pattern::parse(&plan.source, flags)?.replace(content, &plan.replacement))
}

async fn run(channel: u64, sed: &Sed) {
   let options = Options::load();
   let Some(me) = current_user() else {
      return;
   };
   let look_back = options.look_back.clamp(10.0, 200.0) as u32;
   let Some(target) = last_own(channel, me, look_back).await else {
      note(&options, "No message of yours to edit here");
      return;
   };
   let edited = match apply(sed, &target.content, options.regex_by_default) {
      Ok(edited) => edited,
      Err(err) => {
         write(Level::Info, &format!("bad pattern: {err}"));
         note(&options, "That pattern is not a valid regex");
         return;
      },
   };
   let path = format!("/channels/{channel}/messages/{}", target.id);
   let request = match logic::change(&target.content, edited, target.has_files) {
      Change::Nothing => {
         note(&options, "Nothing matched in your last message");
         return;
      },
      Change::Edit(text) => Write {
         method: WriteMethod::Patch,
         path,
         body: Some(format!("{{\"content\":{}}}", logic::quote(&text))),
      },
      Change::Delete => Write {
         method: WriteMethod::Delete,
         path,
         body: None,
      },
   };
   match send(request).await {
      Ok(response) if (200..300).contains(&response.status) => {},
      Ok(response) => {
         write(Level::Warn, &format!("edit refused: {}", response.status));
         toast("Discord would not change that message");
      },
      Err(err) => {
         write(Level::Warn, &format!("edit not sent: {}", err.name()));
         toast("Could not reach Discord to change that message");
      },
   }
}

async fn drain() {
   if STATE.with_borrow_mut(|state| std::mem::replace(&mut state.busy, true)) {
      return;
   }
   while let Some((channel, sed)) = STATE.with_borrow_mut(|state| state.jobs.pop_front()) {
      run(channel, &sed).await;
   }
   STATE.with_borrow_mut(|state| state.busy = false);
}

struct SedEnhanced;

#[sunbird_sdk::plugin(
   tags: Hook,
   settings: Options,
   grants: [messages, discord_write, gateway],
   description: "Fix your last message by sending s/find/replace/, with regex and flags",
   version: "0.1.0",
   author: "HaloCord (from Equicord's SedEnhanced by dawn, Willow and kat)",
   enabled: false,
)]
impl Plugin for SedEnhanced {
   async fn init() -> Result<(), String> {
      STATE.with_borrow_mut(|state| state.hook = Some(hook_send(Hook::Send.into())));
      Ok(())
   }

   fn send(_tag: Hook, text: String, place: Place) -> messages_handler::Verdict {
      let (Some(sed), Some(channel)) = (logic::parse(&text), place.channel) else {
         return messages_handler::Verdict::Keep;
      };
      let queued = STATE.with_borrow_mut(|state| {
         if state.jobs.len() >= MAX_JOBS {
            return false;
         }
         state.jobs.push_back((channel, sed));
         true
      });
      if !queued {
         return messages_handler::Verdict::Keep;
      }
      defer(Hook::Send.into(), channel);
      messages_handler::Verdict::Drop
   }

   async fn deferred(_tag: Hook, _id: u64) {
      drain().await;
   }
}
