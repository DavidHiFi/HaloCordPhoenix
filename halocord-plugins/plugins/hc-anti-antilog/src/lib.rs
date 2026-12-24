//! Anti-Antilog: keeps embeds and attachments an edit tried to take away.
//!
//! Logger bots copy a message, then the sender edits the real one to strip
//! its embeds or files, or sends a lookalike carrying the original's id as
//! its nonce so loggers pair them up and drop the copy. This strips that
//! nonce before Discord handles the message, and puts embeds and attachments
//! an edit removed back, as the TestCord plugin did in Discord's stores.

mod logic;

use std::{
   cell::RefCell,
   collections::{
      HashMap,
      VecDeque,
   },
};

use exports::sunbird::plugin::rewrite_handler;
use sunbird::plugin::{
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::current_user,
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
use sunbird_sdk::Event;

/// How many messages to remember their embeds and attachments for.
const KEPT: usize = 1000;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "blockNonceAntilog",
      title = "Block nonce antilog",
      description = "Take the dedupe nonce out of incoming lookalike messages, so antilogged messages still show as deleted with their original content",
      default = true
   )]
   block_nonce:          bool,
   #[setting(
      key = "includeOwnMessages",
      title = "Include your own messages",
      description = "Also strip nonces from your own messages",
      default = false
   )]
   include_own:          bool,
   #[setting(
      key = "preserveRemovedEmbeds",
      title = "Keep removed embeds",
      description = "Put embeds back when an edit removes them or takes their text away, including link preview title, description, fields and images",
      default = true
   )]
   preserve_embeds:      bool,
   #[setting(
      key = "preserveRemovedAttachments",
      title = "Keep removed attachments",
      description = "Put attachments back when an edit strips them from a message",
      default = true
   )]
   preserve_attachments: bool,
   #[setting(
      key = "logActivity",
      title = "Log blocked attempts",
      description = "Write a line to HaloCord's console each time something is blocked or restored",
      default = false
   )]
   log_activity:         bool,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   MessageCreate,
   MessageUpdate,
}

struct KeptEmbed {
   url: String,
   raw: String,
}

struct Kept {
   embeds:      Vec<KeptEmbed>,
   attachments: Vec<(u64, String)>,
   flags:       u64,
}

#[derive(Default)]
struct State {
   kept:  HashMap<(u64, u64), Kept>,
   order: VecDeque<(u64, u64)>,
   hooks: Vec<Subscription>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn id(json: &Value, key: &str) -> Option<u64> {
   let value = json.get(key)?;
   value.text().and_then(|text| text.parse().ok()).or_else(|| value.unsigned())
}

fn text(json: &Value, key: &str) -> String {
   json.get(key).and_then(|value| value.text()).unwrap_or_default()
}

/// The stable fingerprint of an embed, from the fields that say what it shows.
fn fingerprint(embed: &Value) -> String {
   let author = embed.get("author");
   let author_name = author
      .as_ref()
      .and_then(|author| author.get("name"))
      .and_then(|name| name.text())
      .or_else(|| author.and_then(|author| author.get("url")).and_then(|url| url.text()))
      .unwrap_or_default();
   let fields: Vec<String> = embed
      .get("fields")
      .map(|list| list.items())
      .unwrap_or_default()
      .iter()
      .map(|field| {
         format!(
            "{}={}={}",
            text(field, "name"),
            text(field, "value"),
            field.get("inline").and_then(|inline| inline.boolean()).unwrap_or(false)
         )
      })
      .collect();
   let nested = |key: &str| {
      embed
         .get(key)
         .and_then(|part| part.get("url"))
         .and_then(|url| url.text())
         .unwrap_or_default()
   };
   [
      text(embed, "url"),
      text(embed, "type"),
      text(embed, "title"),
      text(embed, "description"),
      author_name,
      embed
         .get("provider")
         .and_then(|provider| provider.get("name"))
         .and_then(|name| name.text())
         .unwrap_or_default(),
      fields.join("\u{1f}"),
      embed
         .get("footer")
         .and_then(|footer| footer.get("text"))
         .and_then(|footer_text| footer_text.text())
         .unwrap_or_default(),
      nested("image"),
      nested("thumbnail"),
      nested("video"),
   ]
   .join("\u{1e}")
}

fn fingerprint_of(raw: &str) -> String {
   Value::parse(raw).map_or_else(|| raw.to_owned(), |embed| fingerprint(&embed))
}

/// Reads a message's embeds, attachments and flags as they stand now.
fn read_kept(message: &Value) -> Kept {
   Kept {
      embeds:      message
         .get("embeds")
         .map(|list| list.items())
         .unwrap_or_default()
         .iter()
         .map(|embed| KeptEmbed {
            url: text(embed, "url"),
            raw: embed.to_text(),
         })
         .collect(),
      attachments: message
         .get("attachments")
         .map(|list| list.items())
         .unwrap_or_default()
         .iter()
         .filter_map(|attachment| id(attachment, "id").map(|gone| (gone, attachment.to_text())))
         .collect(),
      flags:       message.get("flags").and_then(|flags| flags.unsigned()).unwrap_or(0),
   }
}

fn remember(channel: u64, message_id: u64, kept: Kept) {
   STATE.with_borrow_mut(|state| {
      if !state.kept.contains_key(&(channel, message_id)) {
         state.order.push_back((channel, message_id));
         while state.order.len() > KEPT {
            if let Some(old) = state.order.pop_front() {
               state.kept.remove(&old);
            }
         }
      }
      state.kept.insert((channel, message_id), kept);
   });
}

/// Copies embed fields an edit took away back into the surviving embed at the
/// same link. True when anything was put back.
fn merge_middle(old: &[KeptEmbed], incoming: &[Value]) -> bool {
   let mut changed = false;
   for kept in old {
      if kept.url.is_empty() {
         continue;
      }
      let Some(source) = Value::parse(&kept.raw) else {
         continue;
      };
      for embed in incoming {
         if text(embed, "url") != kept.url {
            continue;
         }
         for key in ["description", "title", "fields", "author", "footer", "provider"] {
            let missing = match embed.get(key) {
               None => true,
               Some(value) => value.kind() == Kind::Null || (key == "fields" && value.items().is_empty()),
            };
            if missing
               && let Some(put_back) = source.get(key)
            {
               changed |= embed.set(key, &put_back.to_text());
            }
         }
         let footer_missing = embed
            .get("footer")
            .and_then(|footer| footer.get("text"))
            .and_then(|footer_text| footer_text.text())
            .is_none_or(|footer_text| footer_text.is_empty());
         if footer_missing
            && let Some(footer) = source.get("footer")
         {
            changed |= embed.set("footer", &footer.to_text());
         }
      }
   }
   changed
}

struct AntiAntilog;

#[sunbird_sdk::plugin(
   settings: Options,
   tags: Hook,
   grants: [rewrite, gateway],
   description: "Blocks nonce antilog and keeps embeds and attachments edits tried to remove",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for AntiAntilog {
   async fn init() -> Result<(), String> {
      let all = || Filter {
         channel: None,
         guild:   None,
         author:  None,
      };
      let gateway = |err: sunbird::plugin::gateway::GatewayError| err.name().to_owned();
      let mut hooks = Vec::new();
      for (tag, event) in [
         (Hook::MessageCreate, Event::MessageCreate.name()),
         (Hook::MessageUpdate, Event::MessageUpdate.name()),
      ] {
         hooks.push(subscribe(tag.into(), event, all()).map_err(gateway)?);
         hooks.push(intercept(tag.into(), event, all()).map_err(gateway)?);
      }
      STATE.with_borrow_mut(|state| state.hooks = hooks);
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, _settings: Options) {}

   async fn gateway_event(_tag: Hook, payload: &Payload) {
      // Runs after Discord's handler: remember the message as it now stands,
      // so the next edit can be compared with it. The rewrite for that edit
      // reads this before this handler sees the edit itself.
      let json = payload.json();
      if let (Some(channel), Some(message_id)) = (id(&json, "channel_id"), id(&json, "id")) {
         remember(channel, message_id, read_kept(&json));
      }
   }

   fn rewrite(tag: Hook, payload: &Payload) -> rewrite_handler::Verdict {
      let options = Options::load();
      let json = payload.json();
      match tag {
         Hook::MessageCreate => {
            let nonce = json.get("nonce").and_then(|nonce| nonce.text());
            let author = json.get("author").and_then(|author| id(&author, "id"));
            if logic::strip_nonce(
               options.block_nonce,
               nonce.is_some(),
               nonce.is_some() && id(&json, "id").is_some_and(|message_id| nonce.as_deref() == Some(&message_id.to_string())),
               current_user().is_some() && author == current_user(),
               options.include_own,
            ) {
               let channel = id(&json, "channel_id").unwrap_or(0);
               let message_id = id(&json, "id").unwrap_or(0);
               json.remove("nonce");
               if let Err(err) = set_raw_json(payload, &json.to_text()) {
                  write(Level::Warn, &format!("Anti-Antilog: taking a nonce out ({err:?})"));
               } else if options.log_activity {
                  write(Level::Info, &format!("Anti-Antilog: blocked antilog nonce for {channel}/{message_id}"));
               }
            }
         },
         Hook::MessageUpdate => {
            let edited = json
               .get("edited_timestamp")
               .is_some_and(|stamp| stamp.kind() != Kind::Null);
            let (Some(channel), Some(message_id)) = (id(&json, "channel_id"), id(&json, "id")) else {
               return rewrite_handler::Verdict::Keep;
            };
            if !edited {
               return rewrite_handler::Verdict::Keep;
            }
            let old = STATE.with_borrow(|state| {
               state.kept.get(&(channel, message_id)).map(|kept| Kept {
                  embeds:      kept
                     .embeds
                     .iter()
                     .map(|embed| KeptEmbed { url: embed.url.clone(), raw: embed.raw.clone() })
                     .collect(),
                  attachments: kept.attachments.clone(),
                  flags:       kept.flags,
               })
            });
            let Some(old) = old else {
               return rewrite_handler::Verdict::Keep;
            };
            let mut changed = false;
            if options.preserve_embeds && !old.embeds.is_empty() {
               let incoming_values: Vec<Value> = json.get("embeds").map_or_else(Vec::new, |list| list.items());
               let incoming_present = json.get("embeds").is_some();
               let was_suppressed = logic::suppressed(old.flags);
               let now_flags = json.get("flags").and_then(|flags| flags.unsigned()).unwrap_or(old.flags);
               let now_suppressed = logic::suppressed(now_flags);
               let merged = incoming_present && !(!was_suppressed && now_suppressed) && merge_middle(&old.embeds, &incoming_values);
               let old_fps: Vec<String> = old.embeds.iter().map(|embed| fingerprint_of(&embed.raw)).collect();
               let new_fps: Vec<String> = incoming_values.iter().map(fingerprint).collect();
               let removed = logic::removed_embeds(&old_fps, &new_fps, incoming_present, was_suppressed, now_suppressed);
               if !removed.is_empty() || merged {
                  let mut texts: Vec<String> = incoming_values.iter().map(Value::to_text).collect();
                  for index in &removed {
                     texts.push(old.embeds[*index].raw.clone());
                  }
                  changed |= json.set("embeds", &format!("[{}]", texts.join(",")));
                  if !removed.is_empty() && now_suppressed {
                     changed |= json.set("flags", &(now_flags & !logic::SUPPRESS_EMBEDS).to_string());
                  }
                  if options.log_activity {
                     write(
                        Level::Info,
                        &format!("Anti-Antilog: restored {} embed(s) in {channel}/{message_id}", removed.len()),
                     );
                  }
               }
            }
            if options.preserve_attachments && !old.attachments.is_empty() {
               let incoming: Vec<Value> = json.get("attachments").map_or_else(Vec::new, |list| list.items());
               if json.get("attachments").is_some() && old.attachments.len() > incoming.len() {
                  let new_ids: Vec<u64> = incoming.iter().filter_map(|attachment| id(attachment, "id")).collect();
                  let old_ids: Vec<u64> = old.attachments.iter().map(|(gone, _)| *gone).collect();
                  let removed = logic::removed_attachments(&old_ids, &new_ids);
                  if !removed.is_empty() {
                     let mut texts: Vec<String> = incoming.iter().map(Value::to_text).collect();
                     for index in &removed {
                        texts.push(old.attachments[*index].1.clone());
                     }
                     changed |= json.set("attachments", &format!("[{}]", texts.join(",")));
                     if options.log_activity {
                        write(
                           Level::Info,
                           &format!("Anti-Antilog: restored {} attachment(s) in {channel}/{message_id}", removed.len()),
                        );
                     }
                  }
               }
            }
            if changed
               && let Err(err) = set_raw_json(payload, &json.to_text())
            {
               write(Level::Warn, &format!("Anti-Antilog: putting media back ({err:?})"));
            }
         },
      }
      rewrite_handler::Verdict::Keep
   }
}
