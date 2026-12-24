mod logic;

use std::cell::RefCell;

use logic::{
   Incoming,
   Kept,
   Ping,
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
   ui::{
      notify,
      toast,
   },
};
use sunbird_sdk::Event;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "alertOnEveryone",
      title = "Count @everyone and @here",
      description = "Also tell me when a message that pinged @everyone or @here is deleted",
      default = true
   )]
   everyone: bool,
   #[setting(
      key = "banner",
      title = "Banner",
      description = "Show a banner. Off shows a small note inside Discord instead",
      default = true
   )]
   banner:   bool,
   #[setting(
      key = "sticky",
      title = "Keep banners up",
      description = "Leave the banner until it is closed",
      default = false
   )]
   sticky:   bool,
   #[setting(
      key = "remember",
      title = "Pings remembered",
      description = "How many of the newest pings are kept to check against deletions, from 50 to 5000",
      default = 500.0
   )]
   remember: f64,
   #[setting(
      key = "length",
      title = "Characters shown",
      description = "How much of the deleted message the banner shows, from 20 to 300",
      default = 80.0
   )]
   length:   f64,
}

const CREATE: u32 = 1;
const DELETE: u32 = 2;
const BULK: u32 = 3;

thread_local! {
   static HOOKS: RefCell<Vec<Subscription>> = const { RefCell::new(Vec::new()) };
   static KEPT: RefCell<Kept> = RefCell::new(Kept::default());
}

#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped first")]
fn whole(value: f64, low: f64, high: f64) -> usize {
   value.clamp(low, high) as usize
}

fn id_of(value: &Value) -> Option<u64> {
   value.unsigned()
}

/// The name the author shows under in the message: their server nickname, display name or
/// username.
fn author_name(json: &Value) -> String {
   let nick = json.get("member").and_then(|member| member.get("nick")?.text());
   let author = json.get("author");
   nick
      .or_else(|| author.as_ref()?.get("global_name")?.text())
      .or_else(|| author.as_ref()?.get("username")?.text())
      .filter(|name| !name.is_empty())
      .unwrap_or_else(|| "someone".to_owned())
}

fn on_create(payload: &Payload) {
   let Some(me) = current_user() else { return };
   let json = payload.json();
   let Some(id) = payload.id() else { return };
   let mentions: Vec<u64> = json
      .get("mentions")
      .map(|list| list.items())
      .unwrap_or_default()
      .iter()
      .filter_map(|user| user.get("id").as_ref().and_then(id_of))
      .collect();
   let everyone = json.get("mention_everyone").and_then(|value| value.boolean()).unwrap_or(false);
   let options = Options::load();
   let incoming = Incoming { me, author: payload.author(), mentions: &mentions, everyone };
   if !logic::is_ping(&incoming, options.everyone) {
      return;
   }
   let text = logic::excerpt(&payload.content().unwrap_or_default(), whole(options.length, 20.0, 300.0));
   let ping = Ping { author: author_name(&json), text };
   KEPT.with_borrow_mut(|kept| kept.keep(id, ping, whole(options.remember, 50.0, 5000.0)));
}

fn tell(ping: &Ping) {
   let options = Options::load();
   let title = logic::title(&ping.author);
   if options.banner {
      notify(&title, Some(&logic::body(ping)), options.sticky);
   } else {
      toast(&format!("{title}: {}", logic::body(ping)));
   }
}

fn on_delete(ids: &[u64]) {
   let gone: Vec<Ping> = KEPT.with_borrow_mut(|kept| ids.iter().filter_map(|id| kept.take(*id)).collect());
   for ping in &gone {
      tell(ping);
   }
}

struct GhostPing;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway],
   description: "Tells you when someone pings you and then deletes the message",
   version: "0.1.0",
   author: "Halo",
)]
impl Plugin for GhostPing {
   async fn init() -> Result<(), String> {
      let none = || Filter { channel: None, guild: None, author: None };
      let mut hooks = Vec::new();
      for (tag, event) in [(CREATE, Event::MessageCreate), (DELETE, Event::MessageDelete), (BULK, Event::MessageDeleteBulk)] {
         hooks.push(subscribe(tag, event.name(), none()).map_err(|err| format!("{}: {}", event.name(), err.name()))?);
      }
      HOOKS.set(hooks);
      Ok(())
   }

   async fn gateway_event(tag: u32, payload: &Payload) {
      match tag {
         CREATE => on_create(payload),
         DELETE => {
            if let Some(id) = payload.id() {
               on_delete(&[id]);
            }
         },
         BULK => {
            let ids: Vec<u64> = payload
               .json()
               .get("ids")
               .map(|list| list.items())
               .unwrap_or_default()
               .iter()
               .filter_map(id_of)
               .collect();
            on_delete(&ids);
         },
         _ => {},
      }
   }
}
