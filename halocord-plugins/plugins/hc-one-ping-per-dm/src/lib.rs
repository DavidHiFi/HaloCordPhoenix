//! Vencord's OnePingPerDM. Phoenix has no hook on the sound itself, so a message after the first
//! unread one gets Discord's own "silent message" flag before Discord sees it. It still arrives
//! and counts as unread.

mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::rewrite_handler;
use logic::{
   Kind,
   Seen,
   Wants,
};
use sunbird::plugin::{
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::current_user,
   json::Value,
   log::{
      Level,
      write,
   },
   rewrite::{
      intercept,
      set_raw_json,
   },
   types::Place,
};
use sunbird_sdk::Event;

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Affect {
   #[choice(value = "both_dms", label = "Both")]
   Both,
   #[choice(value = "user_dm", label = "User DMs")]
   User,
   #[choice(value = "group_dm", label = "Group DMs")]
   Group,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "channelToAffect",
      title = "Channels to affect",
      description = "Select the type of DM for the plugin to affect",
      default = Affect::Both
   )]
   affect:   Affect,
   #[setting(
      key = "allowMentions",
      title = "Allow mentions",
      description = "Receive audio pings for @mentions",
      default = false
   )]
   mentions: bool,
   #[setting(
      key = "allowEveryone",
      title = "Allow everyone",
      description = "Receive audio pings for @everyone and @here in group DMs",
      default = false
   )]
   everyone: bool,
   #[setting(
      key = "ignoreUsers",
      title = "Ignore users",
      description = "User IDs (comma + space) whose pings should NEVER be throttled",
      default = ""
   )]
   ignore:   String,
}

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {
   Message,
   Ack,
}

#[derive(Default)]
struct State {
   hooks: Vec<Subscription>,
   seen:  Seen,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

const fn everywhere() -> Filter {
   Filter {
      channel: None,
      guild:   None,
      author:  None,
   }
}

fn id(json: &Value, key: &str) -> Option<u64> {
   json.get(key)?.unsigned()
}

fn mentions(json: &Value, me: u64) -> bool {
   json.get("mentions")
      .is_some_and(|list| list.items().iter().any(|user| id(user, "id") == Some(me)))
}

struct OnePingPerDm;

#[sunbird_sdk::plugin(
   platform: "desktop",
   tags: Hook,
   settings: Options,
   grants: [gateway, rewrite],
   description: "If unread messages are sent by a user in DMs multiple times, you'll only receive one audio ping. Read the messages to reset the limit",
   version: "0.1.0",
   author: "HaloCord (from Vencord's OnePingPerDM by ProffDea)",
   enabled: false,
)]
impl Plugin for OnePingPerDm {
   async fn init() -> Result<(), String> {
      let ack = subscribe(Hook::Ack.into(), "MESSAGE_ACK", everywhere())
         .map_err(|err| err.name().to_owned())?;
      let message = intercept(Hook::Message.into(), Event::MessageCreate.name(), everywhere())
         .map_err(|err| err.name().to_owned())?;
      STATE.with_borrow_mut(|state| state.hooks = vec![ack, message]);
      Ok(())
   }

   async fn gateway_event(_tag: Hook, payload: &Payload) {
      if let Some(channel) = id(&payload.json(), "channel_id") {
         STATE.with_borrow_mut(|state| state.seen.read(channel));
      }
   }

   async fn place_changed(place: Place) {
      if let Some(channel) = place.channel {
         STATE.with_borrow_mut(|state| state.seen.read(channel));
      }
   }

   fn rewrite(_tag: Hook, payload: &Payload) -> rewrite_handler::Verdict {
      if payload.guild().is_some() {
         return rewrite_handler::Verdict::Keep;
      }
      let Some(me) = current_user() else {
         return rewrite_handler::Verdict::Keep;
      };
      let json = payload.json();
      let (Some(channel), Some(author)) =
         (id(&json, "channel_id"), json.get("author").and_then(|author| id(&author, "id")))
      else {
         return rewrite_handler::Verdict::Keep;
      };
      if author == me {
         STATE.with_borrow_mut(|state| state.seen.read(channel));
         return rewrite_handler::Verdict::Keep;
      }
      let options = Options::load();
      let wants = Wants {
         users:  options.affect != Affect::Group,
         groups: options.affect != Affect::User,
      };
      let kind = if id(&json, "channel_type") == Some(3) { Kind::Group } else { Kind::User };
      let first = STATE.with_borrow_mut(|state| state.seen.first(channel));
      let always = !wants.covers(kind)
         || logic::listed(&options.ignore, author)
         || (options.mentions && mentions(&json, me))
         || (options.everyone
            && json.get("mention_everyone").and_then(|on| on.boolean()).unwrap_or(false));
      if first || always {
         return rewrite_handler::Verdict::Keep;
      }
      let flags = id(&json, "flags").unwrap_or(0) | logic::SILENT;
      json.set("flags", &flags.to_string());
      if let Err(err) = set_raw_json(payload, &json.to_text()) {
         write(Level::Warn, &format!("hc-one-ping-per-dm: {err:?}"));
      }
      rewrite_handler::Verdict::Keep
   }
}
