mod logic;

use std::cell::RefCell;

use logic::{
   Batch,
   Who,
};
use sunbird::plugin::{
   gateway::{
      Filter,
      GatewayError,
      Payload,
      Subscription,
      subscribe,
   },
   host::{
      current_user,
      sleep,
   },
   json::Value,
   ui::{
      PictureShape,
      notify,
      notify_picture,
   },
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "delay",
      title = "Delay",
      description = "Delay between notifications in seconds (the lower the more notifications will be sent)",
      default = 15.0
   )]
   delay:       f64,
   #[setting(
      key = "ignoreSelf",
      title = "Ignore self",
      description = "Ignores yourself from being logged",
      default = true
   )]
   ignore_self: bool,
}

#[derive(Default)]
struct State {
   hook:  Option<Subscription>,
   batch: Batch,
   round: u64,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

fn id(json: &Value, key: &str) -> Option<u64> {
   json.get(key).and_then(|value| value.unsigned())
}

/// The reacting member's name and avatar, when the event carries a member.
fn who(json: &Value) -> Who {
   let member = json.get("member");
   let user = member.as_ref().and_then(|member| member.get("user"));
   let name = user
      .as_ref()
      .and_then(|user| user.get("username")?.text())
      .unwrap_or_else(|| "Someone".to_owned());
   let avatar = user.as_ref().and_then(|user| {
      let id = user.get("id")?.text()?;
      let hash = user.get("avatar")?.text()?;
      Some(format!("https://cdn.discordapp.com/avatars/{id}/{hash}.png?size=128"))
   });
   Who { name, avatar }
}

struct ReactionLogger;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway],
   description: "Get notified when a user reacts to your messages",
   version: "0.1.1",
   author: "DavidHiFi",
)]
impl Plugin for ReactionLogger {
   async fn init() -> Result<(), String> {
      let hook = subscribe(0, "MESSAGE_REACTION_ADD", Filter {
         channel: None,
         guild:   None,
         author:  None,
      })
      .map_err(|err: GatewayError| format!("MESSAGE_REACTION_ADD: {}", err.name()))?;
      STATE.with_borrow_mut(|state| state.hook = Some(hook));
      Ok(())
   }

   async fn gateway_event(_tag: u32, payload: &Payload) {
      let Some(me) = current_user() else { return };
      let json = payload.json();
      let Some(user) = id(&json, "user_id") else { return };
      let options = Options::load();
      if !logic::wanted(me, user, id(&json, "message_author_id"), options.ignore_self) {
         return;
      }
      let emoji = json
         .get("emoji")
         .and_then(|emoji| emoji.get("name")?.text())
         .unwrap_or_default();
      let round = STATE.with_borrow_mut(|state| {
         state.batch.add(&emoji, who(&json));
         state.round += 1;
         state.round
      });
      #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
      sleep((options.delay.clamp(0.0, 3600.0) * 1000.0) as u32).await;
      let banners = STATE.with_borrow_mut(|state| {
         if state.round == round { state.batch.drain() } else { Vec::new() }
      });
      for (body, avatar) in banners {
         match avatar {
            Some(url) => notify_picture("Reaction Logger", Some(&body), false, &url, PictureShape::Circle),
            None => notify("Reaction Logger", Some(&body), false),
         }
      }
   }
}
