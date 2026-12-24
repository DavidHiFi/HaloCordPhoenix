//! Auto Jump to Message: opens the chat a desktop notification came from.
//!
//! Plugins can't ask whether Discord's window is focused. Discord shows no notification for the
//! chat you are reading, so the unfocused-only setting goes by the chat that is open.

mod logic;

use std::cell::RefCell;

use sunbird::plugin::{
   json::Value,
   log::{
      Level,
      write,
   },
   messages::{
      NotificationHook,
      hook_notifications,
   },
   stores::{
      Cell,
      sql,
   },
   ui::{
      current_place,
      navigate,
   },
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "onlyWhenUnfocused",
      title = "Only when Discord is not focused",
      description = "Leaves the chat alone when it is the one already open. Turn it off to always jump",
      default = true
   )]
   only_unfocused: bool,
}

thread_local! {
   static HOOK: RefCell<Option<NotificationHook>> = const { RefCell::new(None) };
}

async fn row(query: &str, key: String) -> Option<Vec<String>> {
   let row = sql(query.to_owned(), vec![key]).await.ok()?.rows.into_iter().next()?;
   Some(
      row.into_iter()
         .map(|cell| match cell {
            Cell::Text(text) => text,
            _ => String::new(),
         })
         .collect(),
   )
}

/// The first of `ids` that is a channel, with its server and its category.
async fn channel(ids: Vec<u64>) -> Option<(Option<u64>, u64, Option<u64>)> {
   for id in ids {
      let found = row(
         "SELECT k, json_extract(CAST(v AS TEXT), '$.parent_id') FROM channels WHERE k LIKE ? LIMIT 1",
         format!("%:{id:020}"),
      )
      .await;
      if let Some([key, parent]) = found.as_deref() {
         let guild = key.split(':').next().and_then(|guild| guild.parse().ok());
         return Some((guild.filter(|guild| *guild != 0), id, parent.parse().ok()));
      }
   }
   None
}

/// Whether you muted the server, the category or the channel.
async fn muted(guild: Option<u64>, channel: u64, parent: Option<u64>) -> bool {
   let key = format!("{:020}", guild.unwrap_or(0));
   let found = row("SELECT CAST(v AS TEXT) FROM user_guild_settings WHERE k = ?", key).await;
   let Some(settings) = found.and_then(|row| Value::parse(row.first()?)) else {
      return false;
   };
   let on = |value: &Value| value.get("muted").and_then(|muted| muted.boolean()).unwrap_or(false);
   let overrides = settings.get("channel_overrides").map(|list| list.items()).unwrap_or_default();
   on(&settings)
      || overrides.iter().any(|each| {
         let id = each.get("channel_id").and_then(|id| {
            id.text().and_then(|id| id.parse().ok()).or_else(|| id.unsigned())
         });
         id.is_some() && (id == Some(channel) || id == parent) && on(each)
      })
}

struct AutoJumpToMessage;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway, messages],
   description: "Automatically opens the channel from a desktop notification",
   version: "0.1.1",
   author: "DavidHiFi",
)]
impl Plugin for AutoJumpToMessage {
   async fn init() -> Result<(), String> {
      HOOK.set(Some(hook_notifications(0)));
      Ok(())
   }

   async fn notification(_tag: u32, _title: String, _body: String, ids: Vec<u64>) -> Option<(String, String)> {
      let (guild, channel, parent) = channel(ids).await?;
      let muted = muted(guild, channel, parent).await;
      if logic::should_jump(Options::load().only_unfocused, current_place().channel, channel, muted)
         && let Err(err) = navigate(guild, channel, None)
      {
         write(Level::Warn, &format!("hc-auto-jump-to-message: could not jump: {}", err.name()));
      }
      None
   }
}
