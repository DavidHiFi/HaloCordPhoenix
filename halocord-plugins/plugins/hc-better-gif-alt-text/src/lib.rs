//! Better GIF Alt Text (Vencord's BetterGifAltText): a GIF's alt text says what is in it, taken
//! from its file name, in place of plain "GIF".
//!
//! Messages are rewritten on this device as they arrive and as history, search and pins load:
//! a GIF attachment with no description gets one, and a GIF embed with no title gets one, as
//! "GIF - happy cat dance". Forwarded messages inside a message get the same. Nothing is sent.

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

#[derive(Default)]
struct State {
   hooks:    Vec<Subscription>,
   watchers: Vec<Interceptor>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

fn text(value: &Value, key: &str) -> Option<String> {
   value.get(key)?.text()
}

/// The first address found under `keys`, where a key may be `parent.child`.
fn first_url(value: &Value, keys: &[&str]) -> Option<String> {
   keys.iter().find_map(|key| match key.split_once('.') {
      Some((parent, child)) => text(&value.get(parent)?, child),
      None => text(value, key),
   })
   .filter(|url| !url.is_empty())
}

/// Rewrites each item of the array under `key` with `fix`, putting the array back when any changed.
fn each(message: &Value, key: &str, fix: impl Fn(&Value) -> bool) -> bool {
   let Some(list) = message.get(key).filter(|list| list.kind() == Kind::Array) else {
      return false;
   };
   let items = list.items();
   let mut changed = false;
   for item in &items {
      changed |= fix(item);
   }
   if changed {
      let texts: Vec<String> = items.iter().map(Value::to_text).collect();
      message.set(key, &format!("[{}]", texts.join(",")));
   }
   changed
}

fn attachment(item: &Value) -> bool {
   let gif = text(item, "content_type").as_deref() == Some("image/gif")
      || first_url(item, &["filename", "url"]).is_some_and(|name| logic::gif_name(&name));
   if !gif || !logic::plain(text(item, "description").as_deref()) {
      return false;
   }
   first_url(item, &["url", "proxy_url", "filename"])
      .and_then(|url| logic::alt(&url))
      .is_some_and(|alt| item.set("description", &logic::quote(&alt)))
}

fn embed(item: &Value) -> bool {
   let kind = text(item, "type");
   let gif = kind.as_deref() == Some("gifv")
      || kind.as_deref() == Some("image") && first_url(item, &["url", "image.url"]).is_some_and(|url| logic::gif_name(&url));
   if !gif || !logic::plain(text(item, "title").as_deref()) {
      return false;
   }
   first_url(item, &["url", "video.url", "image.url", "thumbnail.url"])
      .and_then(|url| logic::alt(&url))
      .is_some_and(|alt| item.set("title", &logic::quote(&alt)))
}

/// Fixes one message and any forwarded message inside it. True when anything changed.
fn message(value: &Value) -> bool {
   let mut changed = each(value, "attachments", attachment);
   changed |= each(value, "embeds", embed);
   changed |= each(value, "message_snapshots", |snap| {
      let Some(inner) = snap.get("message") else {
         return false;
      };
      message(&inner) && snap.set("message", &inner.to_text())
   });
   changed
}

/// Walks a loaded body (a message, a list of them, search results or pins), fixing every message
/// in it. The body's new text when anything changed.
fn walk(value: &Value) -> Option<String> {
   match value.kind() {
      Kind::Array => {
         let mut changed = false;
         let texts: Vec<String> = value
            .items()
            .iter()
            .map(|item| {
               walk(item).inspect(|_| changed = true).unwrap_or_else(|| item.to_text())
            })
            .collect();
         changed.then(|| format!("[{}]", texts.join(",")))
      },
      Kind::Object => {
         if value.get("id").is_some() && (value.get("attachments").is_some() || value.get("embeds").is_some()) {
            return message(value).then(|| value.to_text());
         }
         let mut changed = false;
         for (key, child) in value.entries() {
            if matches!(child.kind(), Kind::Array | Kind::Object)
               && let Some(text) = walk(&child)
            {
               changed |= value.set(&key, &text);
            }
         }
         changed.then(|| value.to_text())
      },
      _ => None,
   }
}

struct BetterGifAltText;

#[sunbird_sdk::plugin(
   platform: "desktop",
   grants: [rewrite, discord_write],
   description: "Change GIF alt text from simply being 'GIF' to containing the gif tags / filename",
   version: "0.1.0",
   author: "HaloCord (from Vencord's BetterGifAltText by Ven)",
)]
impl Plugin for BetterGifAltText {
   async fn init() -> Result<(), String> {
      let all = Filter { channel: None, guild: None, author: None };
      let hooks = vec![
         intercept(0, Event::MessageCreate.name(), all).map_err(|err| format!("{err:?}"))?,
         intercept(0, Event::MessageUpdate.name(), all).map_err(|err| format!("{err:?}"))?,
      ];
      let route = |endpoint: Api| Route { method: Some(Method::Get), endpoint: endpoint.into() };
      let watchers = [Api::Messages, Api::Message, Api::Search, Api::Pins]
         .into_iter()
         .map(|endpoint| intercept_responses(0, &route(endpoint)))
         .collect();
      STATE.with_borrow_mut(|state| {
         state.hooks = hooks;
         state.watchers = watchers;
      });
      Ok(())
   }

   fn rewrite(_tag: u32, payload: &Payload) -> rewrite_handler::Verdict {
      let json = payload.json();
      if message(&json)
         && let Err(err) = set_raw_json(payload, &json.to_text())
      {
         write(Level::Info, &format!("hc-better-gif-alt-text: rewriting a message: {err:?}"));
      }
      rewrite_handler::Verdict::Keep
   }

   async fn discord_rewrite_response(
      _tag: u32,
      _request: Request,
      status: u16,
      body: &sunbird::plugin::entities::Body,
   ) -> Option<Response> {
      if !(200..300).contains(&status) {
         return None;
      }
      let root = Value::parse(&body.text()?)?;
      walk(&root).map(|body| Response { status, body })
   }
}
