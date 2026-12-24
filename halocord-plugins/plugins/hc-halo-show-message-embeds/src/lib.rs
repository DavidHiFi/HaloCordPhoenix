mod logic;

use std::{
   cell::RefCell,
   collections::HashMap,
};

use sunbird::plugin::{
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   entities::Message,
   json::Value,
   log::{
      Level,
      write,
   },
   rewrite::enqueue,
   ui::{
      Action,
      Choice,
      MessageAction,
      add_message_action,
      toast,
   },
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "showLabel",
      title = "Show row label",
      description = "The text of the row on a message's menu that asks Discord for its links' \
                     embeds",
      default = "Show Embed"
   )]
   show_label:   String,
   #[setting(
      key = "removeLabel",
      title = "Remove row label",
      description = "The text of the row that takes the embeds it added off again",
      default = "Remove Embed"
   )]
   remove_label: String,
   #[setting(
      key = "maxLinks",
      title = "Links per message",
      description = "How many of a message's links without an embed are asked about at once, 1 \
                     to 5",
      default = 3.0
   )]
   max_links:    f64,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Show,
   Remove,
}

/// Messages Show Embed changed, kept for Remove Embed; dropped all at once past this.
const MAX_KEPT: usize = 500;

#[derive(Default)]
struct State {
   rows:  Vec<Action>,
   /// The embeds each changed message had before, as JSON, by message id.
   added: HashMap<u64, String>,
   busy:  bool,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn log(text: &str) {
   write(Level::Warn, &format!("show-message-embeds: {text}"));
}

fn max_links() -> usize {
   let wanted = Options::load().max_links;
   if wanted.is_finite() {
      // Clamped to 1..=5 first, so the cast cannot lose anything.
      #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
      let count = wanted.round().clamp(1.0, 5.0) as usize;
      count
   } else {
      3
   }
}

fn embed_urls(message: &Message) -> Vec<String> {
   message.embeds().into_iter().filter_map(|embed| embed.url()).collect()
}

fn missing(message: &Message) -> Vec<String> {
   let text = message.content().unwrap_or_default();
   logic::missing(&logic::links(&text), &embed_urls(message), max_links())
}

fn row(label: String) -> MessageAction {
   MessageAction {
      row:         Choice {
         label,
         icon: None,
         danger: false,
      },
      priority:    0,
      conditional: true,
      children:    Vec::new(),
   }
}

fn add_rows(options: &Options) -> Result<(), String> {
   let rows = vec![
      add_message_action(Hook::Show.into(), &row(options.show_label.clone()))
         .map_err(|err| format!("show row: {}", err.name()))?,
      add_message_action(Hook::Remove.into(), &row(options.remove_label.clone()))
         .map_err(|err| format!("remove row: {}", err.name()))?,
   ];
   STATE.with_borrow_mut(|state| state.rows = rows);
   Ok(())
}

/// A writable copy of `message`'s JSON, as a MESSAGE_UPDATE carries it.
fn update_json(message: &Message) -> Option<Value> {
   let json = Value::parse(&message.json().to_text())?;
   if json.get("guild_id").is_none()
      && let Some(guild) = message.guild()
   {
      json.set("guild_id", &logic::json_string(&guild.to_string()));
   }
   Some(json)
}

/// Asks Discord's unfurler for `links`' embeds.
async fn unfurl(links: &[String]) -> Result<Vec<Value>, String> {
   let body = format!("{{\"urls\":{}}}", logic::json_strings(links));
   let request = Write {
      method: WriteMethod::Post,
      path:   "/unfurler/embed-urls".to_owned(),
      body:   Some(body),
   };
   let response = send(request).await.map_err(|err| err.name().to_owned())?;
   if !(200..300).contains(&response.status) {
      return Err(format!("Discord answered {}", response.status));
   }
   let answer = Value::parse(&response.body).ok_or("Discord's answer wasn't JSON")?;
   Ok(answer.get("embeds").map(|embeds| embeds.items()).unwrap_or_default())
}

async fn show(message: &Message) -> Result<usize, String> {
   let (Some(id), Some(json)) = (message.id(), update_json(message)) else {
      return Err("this message can't be changed here".to_owned());
   };
   let links = missing(message);
   if links.is_empty() {
      return Err("every link here has its embed".to_owned());
   }
   let found = unfurl(&links).await?;
   if found.is_empty() {
      return Err("Discord has no embed for that link".to_owned());
   }
   let before = json.get("embeds").map_or_else(|| "[]".to_owned(), |embeds| embeds.to_text());
   let mut all: Vec<String> =
      json.get("embeds").map(|embeds| embeds.items()).unwrap_or_default().iter().map(Value::to_text).collect();
   all.extend(found.iter().map(Value::to_text));
   if !json.set("embeds", &format!("[{}]", all.join(","))) {
      return Err("the embeds didn't fit the message".to_owned());
   }
   enqueue("MESSAGE_UPDATE", &json.to_text()).map_err(|err| err.name().to_owned())?;
   STATE.with_borrow_mut(|state| {
      if state.added.len() >= MAX_KEPT && !state.added.contains_key(&id) {
         state.added.clear();
      }
      state.added.entry(id).or_insert(before);
   });
   Ok(found.len())
}

fn remove(message: &Message) -> Result<(), String> {
   let Some(id) = message.id() else {
      return Err("this message has no id".to_owned());
   };
   let Some(before) = STATE.with_borrow(|state| state.added.get(&id).cloned()) else {
      return Err("no embeds were added to this message".to_owned());
   };
   let json = update_json(message).ok_or("this message can't be changed here")?;
   if !json.set("embeds", &before) {
      return Err("the embeds couldn't be put back".to_owned());
   }
   enqueue("MESSAGE_UPDATE", &json.to_text()).map_err(|err| err.name().to_owned())?;
   STATE.with_borrow_mut(|state| state.added.remove(&id));
   Ok(())
}

struct ShowMessageEmbeds;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   tags: Hook,
   grants: [rewrite, discord_write],
   description: "Show Embed on a message's menu asks Discord for the embeds of its links that show none, for you alone",
   version: "0.1.0",
   author: "Halo",
)]
impl Plugin for ShowMessageEmbeds {
   async fn init() -> Result<(), String> {
      add_rows(&Options::load())
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      if matches!(key, OptionsKey::ShowLabel | OptionsKey::RemoveLabel)
         && let Err(err) = add_rows(&settings)
      {
         log(&err);
      }
   }

   fn action_visible(tag: Hook, message: &Message) -> bool {
      match tag {
         Hook::Show => !missing(message).is_empty(),
         Hook::Remove => message
            .id()
            .is_some_and(|id| STATE.with_borrow(|state| state.added.contains_key(&id))),
      }
   }

   async fn message_action(tag: Hook, _child: Option<u32>, message: &Message) {
      if STATE.with_borrow_mut(|state| std::mem::replace(&mut state.busy, true)) {
         return;
      }
      let result = match tag {
         Hook::Show => show(message).await.map(|_| ()),
         Hook::Remove => remove(message),
      };
      STATE.with_borrow_mut(|state| state.busy = false);
      if let Err(reason) = result {
         log(&reason);
         toast(&format!("Couldn't change the embeds: {reason}"));
      }
   }
}
