//! Hide Soap (TestCord's AntiSoap, hideSoap): hides messages from people you
//! list, and from people who send Hebrew letters or common Hebrew words.
//!
//! Live messages that match are dropped before Discord shows them. People you
//! list in settings, and people caught sending Hebrew text, also get a local
//! hide override, so their earlier messages disappear too and stay hidden while
//! the plugin runs. Caught people are kept in plugin storage, because a plugin
//! cannot rewrite its own settings the way the original did. The original's
//! friends-list, Active Now, DM-list and blocked-count hiding have no Phoenix
//! hooks and are not ported.

mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::rewrite_handler::Verdict;
use sunbird::plugin::{
   gateway::{
      Filter,
      Payload,
      Subscription,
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
   rewrite::{
      LocalOverride,
      hide_user,
      intercept,
   },
   storage,
};
use sunbird_sdk::Event;

const DETECTED: &str = "detected";

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "detectHebrewChars",
      title = "Hebrew letters",
      description = "Hide a message that holds Hebrew letters",
      default = true
   )]
   letters: bool,
   #[setting(
      key = "detectHebrewWords",
      title = "Common Hebrew words",
      description = "Hide a message that holds a common Hebrew word, in Latin or Hebrew letters",
      default = true
   )]
   words:   bool,
   #[setting(
      key = "caseSensitiveWordDetection",
      title = "Match capitals exactly",
      description = "Latin Hebrew words only count when their capitals match as written",
      default = false
   )]
   exact:   bool,
   #[setting(
      key = "customBlockedUsers",
      title = "People to hide",
      description = "User IDs whose messages stay hidden, split by commas",
      default = ""
   )]
   people:  String,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Create,
   Update,
   Apply,
}

#[derive(Default)]
struct State {
   hooks:    Vec<Subscription>,
   held:     Vec<LocalOverride>,
   listed:   Vec<u64>,
   detected: Vec<u64>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

fn id(json: &Value, key: &str) -> Option<u64> {
   let value = json.get(key)?;
   value.unsigned().or_else(|| value.text()?.parse().ok())
}

fn save(detected: &[u64]) {
   let joined = detected.iter().map(u64::to_string).collect::<Vec<String>>().join(",");
   if let Err(err) = storage::set(DETECTED, &joined) {
      write(Level::Warn, &format!("hide-soap: could not keep the detected list ({err})"));
   }
}

/// Hides every listed and detected person, replacing the overrides held now.
async fn apply_people() {
   let people: Vec<u64> = STATE.with_borrow(|state| {
      let mut all = state.listed.clone();
      for user in &state.detected {
         if !all.contains(user) {
            all.push(*user);
         }
      }
      all
   });
   let mut held = Vec::new();
   for user in people {
      match hide_user(user).await {
         Ok(kept) => held.push(kept),
         Err(err) => write(Level::Warn, &format!("hide-soap: could not hide {user} ({err})")),
      }
   }
   STATE.with_borrow_mut(|state| state.held = held);
}

fn hidden(author: u64) -> bool {
   STATE.with_borrow(|state| state.listed.contains(&author) || state.detected.contains(&author))
}

fn hebrew(options: &Options, text: &str) -> bool {
   logic::is_hebrew_text(text, options.letters, options.words, options.exact)
}

fn embed_text(json: &Value) -> String {
   let mut text = String::new();
   for embed in json.get("embeds").map(|list| list.items()).unwrap_or_default() {
      for key in ["title", "description"] {
         if let Some(part) = embed.get(key).and_then(|part| part.text()) {
            text.push_str(&part);
            text.push('\n');
         }
      }
   }
   text
}

struct HideSoap;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [rewrite],
   description: "Hides messages from people you list, and ones with Hebrew letters or common Hebrew words",
   version: "0.1.0",
   author: "HaloCord (from TestCord's AntiSoap by x2b)",
   tags: Hook,
)]
impl Plugin for HideSoap {
   async fn init() -> Result<(), String> {
      let detected = storage::get(DETECTED).map(|saved| logic::parse_ids(&saved)).unwrap_or_default();
      STATE.with_borrow_mut(|state| {
         state.listed = logic::parse_ids(&Options::load().people);
         state.detected = detected;
      });
      let all = Filter { channel: None, guild: None, author: None };
      let gateway = |err: sunbird::plugin::gateway::GatewayError| err.name().to_owned();
      let hooks = vec![
         intercept(Hook::Create.into(), Event::MessageCreate.name(), all).map_err(gateway)?,
         intercept(Hook::Update.into(), Event::MessageUpdate.name(), all).map_err(gateway)?,
      ];
      STATE.with_borrow_mut(|state| state.hooks = hooks);
      apply_people().await;
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      if key == OptionsKey::People {
         STATE.with_borrow_mut(|state| state.listed = logic::parse_ids(&settings.people));
         apply_people().await;
      }
   }

   fn rewrite(tag: Hook, payload: &Payload) -> Verdict {
      let options = Options::load();
      let json = payload.json();
      let Some(author) = payload.author().or_else(|| json.get("author").and_then(|a| id(&a, "id"))) else {
         return Verdict::Keep;
      };
      if current_user() == Some(author) {
         return Verdict::Keep;
      }
      let bot = json
         .get("author")
         .and_then(|a| a.get("bot"))
         .and_then(|bot| bot.boolean())
         .unwrap_or(false);
      if bot {
         return Verdict::Keep;
      }
      if hidden(author) {
         return Verdict::Drop;
      }
      let mut text = payload.content().unwrap_or_default();
      text.push('\n');
      text.push_str(&embed_text(&json));
      if !hebrew(&options, &text) {
         return Verdict::Keep;
      }
      // A live message from a new Hebrew sender: keep them hidden from now on.
      // The override itself is applied on the next deferred turn, which can await.
      if tag == Hook::Create {
         let fresh = STATE.with_borrow_mut(|state| {
            if state.detected.contains(&author) {
               false
            } else {
               state.detected.push(author);
               save(&state.detected.clone());
               true
            }
         });
         if fresh {
            defer(Hook::Apply.into(), 0);
         }
      }
      Verdict::Drop
   }

   async fn deferred(tag: Hook, _id: u64) {
      if tag == Hook::Apply {
         apply_people().await;
      }
   }
}
