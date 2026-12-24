//! I Love Spam: shows messages Discord would fold away as from a "likely spammer".
//!
//! Discord marks such accounts with a public user flag and hides their messages behind a
//! notice. This clears that flag from message authors as messages arrive, and from older
//! messages as they load, so the messages show like any other.

mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::rewrite_handler;
use sunbird::plugin::{
   discord::{
      Interceptor,
      Method,
      Request,
      Response,
      Route,
   },
   discord_write::intercept_responses,
   gateway::{
      Filter,
      Payload,
      Subscription,
   },
   json::{
      Kind,
      Value,
   },
   log::{
      Level,
      write,
   },
   rewrite::{
      intercept,
      set_raw_json,
   },
};
use sunbird_sdk::{
   Api,
   Event,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "newMessages",
      title = "New messages",
      description = "Show new messages from accounts Discord marks as likely spammers",
      default = true
   )]
   new_messages: bool,
   #[setting(
      key = "olderMessages",
      title = "Older messages",
      description = "Also show their older messages when a channel's history loads",
      default = true
   )]
   older_messages: bool,
   #[setting(
      key = "log",
      title = "Log",
      description = "Write a line to the plugin log each time a message is unhidden",
      default = false
   )]
   log: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   MessageCreate,
   MessageUpdate,
   MessagesGet,
}

thread_local! {
   static HOOKS: RefCell<Vec<Subscription>> = const { RefCell::new(Vec::new()) };
   static INTERCEPTORS: RefCell<Vec<Interceptor>> = const { RefCell::new(Vec::new()) };
}

/// Clears the spammer flag on `message`'s author. True when something changed.
fn unflag(message: &Value) -> bool {
   let Some(author) = message.get("author") else {
      return false;
   };
   let mut changed = false;
   for key in logic::FLAG_KEYS {
      let Some(flags) = author.get(key).and_then(|v| v.unsigned()) else {
         continue;
      };
      if let Some(clean) = logic::cleared(flags) {
         changed |= author.set(key, &clean.to_string());
      }
   }
   if changed {
      message.set("author", &author.to_text());
      if Options::load().log {
         write(Level::Info, "showed a message from a likely spammer");
      }
   }
   changed
}

struct ILoveSpam;

#[sunbird_sdk::plugin(
   grants: [rewrite, discord_write],
   description: "Shows messages from accounts Discord marks as likely spammers",
   version: "0.1.0",
   author: "DavidHiFi",
   tags: Hook,
   settings: Options,
)]
impl Plugin for ILoveSpam {
   async fn init() -> Result<(), String> {
      let all = Filter {
         channel: None,
         guild:   None,
         author:  None,
      };
      HOOKS.set(vec![
         intercept(Hook::MessageCreate.into(), Event::MessageCreate.name(), all)?,
         intercept(Hook::MessageUpdate.into(), Event::MessageUpdate.name(), all)?,
      ]);
      INTERCEPTORS.set(vec![intercept_responses(Hook::MessagesGet.into(), &Route {
         method:   Some(Method::Get),
         endpoint: Api::Messages.into(),
      })]);
      Ok(())
   }

   fn rewrite(tag: Hook, payload: &Payload) -> rewrite_handler::Verdict {
      if matches!(tag, Hook::MessageCreate | Hook::MessageUpdate) && Options::load().new_messages {
         let json = payload.json();
         if unflag(&json)
            && let Err(err) = set_raw_json(payload, &json.to_text())
         {
            write(Level::Warn, &format!("rewriting a message: {err:?}"));
         }
      }
      rewrite_handler::Verdict::Keep
   }

   async fn discord_rewrite_response(
      tag: Hook,
      _request: Request,
      status: u16,
      body: &sunbird::plugin::entities::Body,
   ) -> Option<Response> {
      if tag != Hook::MessagesGet
         || !(200..300).contains(&status)
         || !Options::load().older_messages
      {
         return None;
      }
      let list = Value::parse(&body.text()?)?;
      if list.kind() != Kind::Array {
         return None;
      }
      let items = list.items();
      let mut changed = false;
      for item in &items {
         changed |= unflag(item);
      }
      if !changed {
         return None;
      }
      let texts: Vec<String> = items.iter().map(Value::to_text).collect();
      Some(Response {
         status,
         body: format!("[{}]", texts.join(",")),
      })
   }
}
