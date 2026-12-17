use std::{
   cell::RefCell,
   collections::HashMap,
};

use exports::sunbird::plugin::discord_write_handler;
use sunbird::plugin::{
   discord::{
      Interceptor,
      Method,
      Request,
      Route,
   },
   discord_write::intercept_requests,
   entities::Body,
   host::defer,
   json::Value,
   stores::{
      Cell,
      drawn_message,
      sql,
   },
   ui::{
      Decorator,
      Rendered,
      decorate,
   },
};
use sunbird_sdk::{
   Api,
   Decoration,
};

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Behaviour {
   #[choice(value = "false", label = "Do not ping the listed users / roles")]
   SkipListed,
   #[choice(value = "true", label = "Only ping the listed users / roles")]
   OnlyListed,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "userList",
      title = "User list",
      description = "List of user ids to allow or exempt pings for (separated by commas or spaces)",
      default = "1234567890123445,1234567890123445"
   )]
   users:         String,
   #[setting(
      key = "roleList",
      title = "Role list",
      description = "List of role ids to allow or exempt pings for (separated by commas or spaces)",
      default = "1234567890123445,1234567890123445"
   )]
   roles:         String,
   #[setting(
      key = "shouldPingListed",
      title = "Behaviour",
      description = "What being on a list does",
      default = Behaviour::OnlyListed
   )]
   behaviour:     Behaviour,
   #[setting(
      key = "inverseShiftReply",
      title = "Inverse shift reply",
      description = "Invert Discord's shift replying behaviour (enable to make shift reply mention \
                     user)",
      default = false
   )]
   inverse_shift: bool,
}

/// What the lists are filled with until they are set, nobody's id.
const PLACEHOLDER: u64 = 1_234_567_890_123_445;
/// Members whose roles are remembered, all forgotten past it.
const KEPT: usize = 4096;

#[derive(Default)]
struct State {
   hook:    Option<Interceptor>,
   /// Draws nothing. Discord's drawn messages are only kept while a plugin
   /// decorates them, and they say who a reply answers.
   watcher: Option<Decorator>,
   /// Whether a server member has a listed role.
   listed:  HashMap<(u64, u64), bool>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn ids(list: &str) -> Vec<u64> {
   list
      .split(|c: char| !c.is_ascii_digit())
      .filter_map(|id| id.parse().ok())
      .filter(|&id| id != PLACEHOLDER)
      .collect()
}

/// Whether a reply to message `id` is to someone on either list.
fn is_listed(options: &Options, id: u64) -> bool {
   let Some(drawn) = drawn_message(id) else {
      return false;
   };
   let Some(author) = drawn.author else {
      return false;
   };
   ids(&options.users).contains(&author)
      || drawn.guild.is_some_and(|guild| {
         STATE.with_borrow(|state| state.listed.get(&(guild, author)).copied())
            .unwrap_or(false)
      })
}

/// Whether a reply pings, when Discord set out to send it with `ping`, which
/// is off for a reply begun with shift held.
fn pings(options: &Options, listed: bool, ping: bool) -> bool {
   let exempt = listed == (options.behaviour == Behaviour::OnlyListed);
   if options.inverse_shift { ping != exempt } else { ping && exempt }
}

fn watch(options: &Options) {
   let wanted = !ids(&options.users).is_empty() || !ids(&options.roles).is_empty();
   STATE.with_borrow_mut(|state| {
      state.listed.clear();
      if !wanted {
         state.watcher = None;
      } else if state.watcher.is_none() {
         state.watcher = decorate(0, Decoration::MessageHeader.name(), 0).ok();
      }
   });
}

struct NoReplyMention;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [gateway, discord_write],
   description: "Disables reply pings by default",
   version: "0.3.0",
   author: "amaanq",
)]
impl Plugin for NoReplyMention {
   async fn init() -> Result<(), String> {
      let hook = intercept_requests(0, &Route {
         method:   Some(Method::Post),
         endpoint: Api::Messages.into(),
      });
      STATE.with_borrow_mut(|state| state.hook = Some(hook));
      watch(&Options::load());
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, options: Options) {
      watch(&options);
   }

   fn render(_tag: u32, id: u64) -> Option<Rendered> {
      if ids(&Options::load().roles).is_empty() {
         return None;
      }
      let drawn = drawn_message(id)?;
      let member = (drawn.guild?, drawn.author?);
      if !STATE.with_borrow(|state| state.listed.contains_key(&member)) {
         defer(0, id);
      }
      None
   }

   async fn deferred(_tag: u32, id: u64) {
      let Some(drawn) = drawn_message(id) else {
         return;
      };
      let (Some(guild), Some(author)) = (drawn.guild, drawn.author) else {
         return;
      };
      let query = "SELECT json_extract(CAST(v AS TEXT), '$.roles') FROM members WHERE k = ?";
      let rows = sql(query.to_owned(), vec![format!("{guild:020}:{author:020}")]).await;
      let held: Vec<u64> = rows
         .ok()
         .and_then(|rows| rows.rows.into_iter().next()?.into_iter().next())
         .and_then(|cell| {
            match cell {
               Cell::Text(text) => Value::parse(&text),
               _ => None,
            }
         })
         .map(|roles| roles.items().iter().filter_map(|role| role.unsigned()).collect())
         .unwrap_or_default();
      let wanted = ids(&Options::load().roles);
      STATE.with_borrow_mut(|state| {
         if state.listed.len() >= KEPT {
            state.listed.clear();
         }
         state
            .listed
            .insert((guild, author), held.iter().any(|role| wanted.contains(role)));
      });
   }

   fn discord_request(
      _tag: u32,
      _request: Request,
      body: &Body,
   ) -> discord_write_handler::RequestVerdict {
      let options = Options::load();
      for message in body.messages() {
         let Some(replied) = message.reply_to() else {
            continue;
         };
         let sent = message.reply_ping();
         let wanted = pings(&options, is_listed(&options, replied), sent);
         if wanted != sent {
            let _ = message.set_reply_ping(wanted);
         }
      }
      discord_write_handler::RequestVerdict::Keep
   }
}
