//! Equicord's MessageNotifier: a banner when chosen people send a message.

mod logic;

use std::cell::RefCell;

use sunbird::plugin::{
   gateway::{
      Filter,
      GatewayError,
      Payload,
      Subscription,
      subscribe,
   },
   json::Value,
   stores::{
      Cell,
      sql,
   },
   ui::{
      current_place,
      notify_jump,
   },
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "users",
      title = "Users",
      description = "Comma separated list of user ids to get message toasts for",
      default = ""
   )]
   users: String,
}

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {
   Message,
}

#[derive(Default)]
struct State {
   hook:  Option<Subscription>,
   users: Vec<u64>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

/// Keys in the client's cache are zero-padded to 20 digits; DMs sit under server 0.
const NICKNAME: &str = "SELECT json_extract(CAST(v AS TEXT), '$.nickname') FROM relationships
   WHERE k = printf('%020d', ?1)";
const GUILD_NAME: &str =
   "SELECT json_extract(CAST(v AS TEXT), '$.properties.name') FROM guilds WHERE k = printf('%020d', ?1)";
const CHANNEL_NAME: &str =
   "SELECT json_extract(CAST(v AS TEXT), '$.name') FROM channels WHERE k = printf('%020d:%020d', ?1, ?2)";

async fn first_text(query: &str, args: Vec<String>) -> Option<String> {
   match sql(query.to_owned(), args).await.ok()?.rows.into_iter().next()?.into_iter().next()? {
      Cell::Text(text) if !text.is_empty() => Some(text),
      _ => None,
   }
}

fn id(json: &Value, key: &str) -> Option<u64> {
   json.get(key).and_then(|value| value.unsigned())
}

fn text(json: &Value, key: &str) -> Option<String> {
   json.get(key).and_then(|value| value.text()).filter(|text| !text.is_empty())
}

async fn message(json: &Value) {
   // Only plain messages, like the original: replies, joins and pins are other types.
   if id(json, "type").unwrap_or(0) != 0 {
      return;
   }
   let (Some(channel), Some(message), Some(author)) = (id(json, "channel_id"), id(json, "id"), json.get("author"))
   else {
      return;
   };
   let Some(user) = id(&author, "id") else { return };
   if current_place().channel == Some(channel) || !STATE.with_borrow(|state| state.users.contains(&user)) {
      return;
   }
   let name = match first_text(NICKNAME, vec![user.to_string()]).await {
      Some(nick) => nick,
      None => text(&author, "global_name").or_else(|| text(&author, "username")).unwrap_or_default(),
   };
   let guild = id(json, "guild_id");
   let server = guild.unwrap_or(0).to_string();
   let guild_name = match guild {
      Some(_) => first_text(GUILD_NAME, vec![server.clone()]).await,
      None => None,
   };
   let channel_name = first_text(CHANNEL_NAME, vec![server, channel.to_string()]).await;
   let place = logic::location(guild_name.as_deref(), channel_name.as_deref());
   notify_jump(
      &format!("{name} sent a message"),
      Some(&format!("Click to jump to {place}")),
      false,
      None,
      guild,
      channel,
      Some(message),
   );
}

struct MessageNotifier;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway],
   description: "Get toasts for when chosen users send a message",
   version: "0.1.0",
   author: "HaloCord (from Equicord's MessageNotifier by cassie and mochienya)",
   tags: Hook,
   enabled: false,
)]
impl Plugin for MessageNotifier {
   async fn init() -> Result<(), String> {
      let all = Filter { channel: None, guild: None, author: None };
      let hook =
         subscribe(Hook::Message.into(), "MESSAGE_CREATE", all).map_err(|err: GatewayError| err.name().to_owned())?;
      let users = logic::ids(&Options::load().users);
      STATE.with_borrow_mut(|state| {
         state.hook = Some(hook);
         state.users = users;
      });
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, options: Options) {
      let users = logic::ids(&options.users);
      STATE.with_borrow_mut(|state| state.users = users);
   }

   async fn gateway_event(_tag: Hook, payload: &Payload) {
      message(&payload.json()).await;
   }
}
