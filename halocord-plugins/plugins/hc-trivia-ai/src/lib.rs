mod logic;

use std::cell::RefCell;

use hcs_logic::{
   json,
   local::{
      self,
      Author,
      Local,
   },
};
use logic::{
   Content,
   Embed,
   Part,
   Said,
   Shape,
   Turn,
};
use sunbird::plugin::{
   discord::get,
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   entities::Message,
   host::{
      current_user,
      local_offset,
      now,
   },
   http::{
      Method,
      Request,
      fetch,
   },
   json::Value,
   log::{
      Level,
      write,
   },
   rewrite::enqueue,
   ui::{
      Action,
      Choice,
      Icon,
      MessageAction,
      add_message_action,
      insert_composer,
      toast,
   },
};
use sunbird_sdk::Event;

const ANSWER: u32 = 0;
/// Discord's retired Clyde bot, whose look Vencord gives its local bot
/// messages.
const CLYDE: u64 = 1_081_004_946_872_352_958;
/// A long API error body would fill the screen; the log keeps the whole of it.
const TOAST_LIMIT: usize = 300;
const ROBOT: &str = "M20 9V7c0-1.1-.9-2-2-2h-3c0-1.66-1.34-3-3-3S9 3.34 9 5H6c-1.1 0-2 .9-2 \
                     2v2c-1.66 0-3 1.34-3 3s1.34 3 3 3v4c0 1.1.9 2 2 2h12c1.1 0 2-.9 2-2v-4c1.66 \
                     0 3-1.34 3-3s-1.34-3-3-3zM7.5 11.5c0-.83.67-1.5 1.5-1.5s1.5.67 1.5 1.5S9.83 \
                     13 9 13s-1.5-.67-1.5-1.5zM16 17H8v-2h8v2zm-1-4c-.83 0-1.5-.67-1.5-1.5S14.17 \
                     10 15 10s1.5.67 1.5 1.5S15.83 13 15 13z";

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Mode {
   #[choice(value = "autoreply", label = "Auto Reply")]
   AutoReply,
   #[choice(value = "chatbar", label = "Replace Chatbar Text")]
   Chatbar,
   #[choice(value = "bot", label = "Clyde")]
   Bot,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "apiKey",
      title = "API key",
      description = "API Key.",
      default = "",
      secret
   )]
   api_key:   String,
   #[setting(
      key = "model",
      title = "Model",
      description = "AI Model to use.",
      default = "google/gemini-3-flash-preview"
   )]
   model:     String,
   #[setting(
      key = "systemPrompt",
      title = "System prompt",
      description = "System Prompt for the AI. Placeholders: {current_user}, {current_time}",
      default = "You are a helpful assistant who answers questions for the user in a concise and \
                 short way while using the least amount of words and punctuation.\nCurrent user: \
                 {current_user}\nCurrent time: {current_time}",
      multiline
   )]
   prompt:    String,
   #[setting(
      key = "maxTokens",
      title = "Max tokens",
      description = "Maximum number of tokens in the response.",
      default = 500.0
   )]
   tokens:    f64,
   #[setting(
      key = "endpoint",
      title = "Endpoint",
      description = "OpenAI Compatible AI Endpoint.",
      default = "https://openrouter.ai/api/v1/chat/completions"
   )]
   endpoint:  String,
   #[setting(
      key = "context",
      title = "Context",
      description = "Number of previous messages to include as context (up to 100).",
      default = 0.0
   )]
   context:   f64,
   #[setting(
      key = "passMessageAuthorName",
      title = "Pass message author name",
      description = "Prepend the author's name to the message content when passing it to the AI. \
                     This can help the AI distinguish between different users in a conversation.",
      default = true
   )]
   names:     bool,
   #[setting(
      key = "treatSelfAsAssistant",
      title = "Treat self as assistant",
      description = "When enabled, your own messages will be treated as assistant messages in the \
                     context. This causes some models to start generating fanfic.",
      default = false
   )]
   assistant: bool,
   #[setting(
      key = "mode",
      title = "Mode",
      description = "How should answers be handled?",
      default = Mode::Chatbar
   )]
   mode:      Mode,
   #[setting(
      key = "supportImages",
      title = "Support images",
      description = "Pass images to the AI for context (if any). This is not supported by all \
                     models.",
      default = true
   )]
   images:    bool,
   #[setting(
      key = "sendImagesAsBase64",
      title = "Send images as base64",
      description = "Send images to the AI as base64.",
      default = false
   )]
   base64:    bool,
}

#[derive(Default)]
struct State {
   action:   Option<Action>,
   /// Your username, read once for the `{current_user}` placeholder.
   username: Option<String>,
   sequence: u64,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn id(value: Option<Value>) -> u64 {
   value
      .and_then(|value| value.text()?.parse().ok())
      .unwrap_or_default()
}

fn text(value: &Value, keys: &[&str]) -> Option<String> {
   let mut at = value.get(keys[0])?;
   for key in &keys[1..] {
      at = at.get(key)?;
   }
   at.text()
}

fn media(value: &Value, key: &str) -> Option<String> {
   let media = value.get(key)?;
   media
      .get("proxy_url")
      .and_then(|url| url.text())
      .or_else(|| media.get("url")?.text())
}

/// A message as Discord's REST API returns it.
fn said(value: &Value) -> Said {
   let embeds = value
      .get("embeds")
      .map(|embeds| embeds.items())
      .unwrap_or_default()
      .iter()
      .map(|embed| {
         Embed {
            provider:    text(embed, &["provider", "name"]),
            author:      text(embed, &["author", "name"]),
            title:       text(embed, &["title"]),
            description: text(embed, &["description"]),
            fields:      embed
               .get("fields")
               .map(|fields| fields.items())
               .unwrap_or_default()
               .iter()
               .filter_map(|field| Some((text(field, &["name"])?, text(field, &["value"])?)))
               .collect(),
            footer:      text(embed, &["footer", "text"]),
            images:      ["image", "thumbnail"]
               .iter()
               .filter_map(|key| media(embed, key))
               .collect(),
         }
      })
      .collect();
   let attachments = value
      .get("attachments")
      .map(|files| files.items())
      .unwrap_or_default()
      .iter()
      .filter(|file| text(file, &["content_type"]).is_some_and(|kind| kind.starts_with("image/")))
      .filter_map(|file| text(file, &["proxy_url"]).or_else(|| text(file, &["url"])))
      .collect();
   Said {
      id: id(value.get("id")),
      author: id(value.get("author").and_then(|author| author.get("id"))),
      username: text(value, &["author", "username"]).unwrap_or_default(),
      content: text(value, &["content"]).unwrap_or_default(),
      embeds,
      attachments,
   }
}

/// The message from the client's own copy, when Discord's API could not be
/// read. Its embeds carry only a title and images.
fn said_local(message: &Message) -> Said {
   let embeds = message
      .embeds()
      .iter()
      .map(|embed| {
         Embed {
            title: embed.title(),
            images: [embed.image(), embed.thumbnail()]
               .into_iter()
               .flatten()
               .filter_map(|media| media.proxy_url().or_else(|| media.url()))
               .collect(),
            ..Embed::default()
         }
      })
      .collect();
   let attachments = message
      .attachments()
      .iter()
      .filter(|file| {
         file
            .content_type()
            .is_some_and(|kind| kind.starts_with("image/"))
      })
      .filter_map(|file| file.proxy_url().or_else(|| file.url()))
      .collect();
   let author = message.author();
   Said {
      id: message.id().unwrap_or_default(),
      author: author
         .as_ref()
         .and_then(|author| author.id())
         .unwrap_or_default(),
      username: author
         .and_then(|author| author.username())
         .unwrap_or_default(),
      content: message.content().unwrap_or_default(),
      embeds,
      attachments,
   }
}

async fn discord_json(path: String) -> Result<Value, String> {
   let response = get(path).await.map_err(|err| err.name().to_owned())?;
   if !(200..300).contains(&response.status) {
      return Err(format!("Discord answered {}", response.status));
   }
   Value::parse(&response.body).ok_or_else(|| "Discord sent something unreadable".to_owned())
}

/// The asked message and the `count` before it, oldest first, as the original
/// reads them from the chat it has loaded.
async fn history(message: &Message, channel: u64, count: u32) -> (Vec<Said>, Said) {
   let id = message.id().unwrap_or_default();
   let target =
      match discord_json(format!("/channels/{channel}/messages?around={id}&limit=1")).await {
         Ok(list) => list.items().iter().map(said).find(|found| found.id == id),
         Err(err) => {
            write(Level::Warn, &format!("could not read the message: {err}"));
            None
         },
      }
      .unwrap_or_else(|| said_local(message));
   if count == 0 {
      return (Vec::new(), target);
   }
   let path = format!("/channels/{channel}/messages?before={id}&limit={count}");
   let mut earlier: Vec<Said> = match discord_json(path).await {
      Ok(list) => list.items().iter().map(said).collect(),
      Err(err) => {
         write(
            Level::Warn,
            &format!("could not read the earlier messages: {err}"),
         );
         Vec::new()
      },
   };
   earlier.reverse();
   (earlier, target)
}

async fn username() -> Option<String> {
   if let Some(name) = STATE.with_borrow(|state| state.username.clone()) {
      return Some(name);
   }
   let name = text(&discord_json("/users/@me".to_owned()).await.ok()?, &[
      "username",
   ])?;
   STATE.with_borrow_mut(|state| state.username = Some(name.clone()));
   Some(name)
}

/// An image as a `data:` link, or `None` when it cannot be read, which drops it
/// as the original does.
async fn inline(url: &str) -> Option<String> {
   let request = Request {
      method:  Method::Get,
      url:     url.to_owned(),
      headers: Vec::new(),
      body:    None,
   };
   let response = match fetch(request).await {
      Ok(response) if (200..300).contains(&response.status) => response,
      Ok(response) => {
         write(Level::Warn, &format!("image answered {}", response.status));
         return None;
      },
      Err(err) => {
         write(
            Level::Warn,
            &format!("failed to convert image to base64: {err:?}"),
         );
         return None;
      },
   };
   let kind = response
      .headers
      .iter()
      .find(|(name, _)| name.eq_ignore_ascii_case("content-type"))
      .map_or("image/png", |(_, value)| value.as_str());
   Some(format!(
      "data:{kind};base64,{}",
      logic::base64(&response.body)
   ))
}

async fn content_json(content: &Content, base64: bool) -> String {
   let parts = match content {
      Content::Text(text) => return json::string(text),
      Content::Parts(parts) => parts,
   };
   let mut items = Vec::with_capacity(parts.len());
   for part in parts {
      match part {
         Part::Text(text) => {
            items.push(json::object([
               ("type", json::string("text")),
               ("text", json::string(text)),
            ]));
         },
         Part::Image(url) => {
            let url = if base64 {
               let Some(data) = inline(url).await else {
                  continue;
               };
               data
            } else {
               url.clone()
            };
            let image = json::object([("url", json::string(&url))]);
            items.push(json::object([
               ("type", json::string("image_url")),
               ("image_url", image),
            ]));
         },
      }
   }
   json::array(items)
}

fn clip(text: &str) -> String {
   match text.char_indices().nth(TOAST_LIMIT) {
      Some((at, _)) => format!("{}...", &text[..at]),
      None => text.to_owned(),
   }
}

async fn answer(options: &Options, turns: &[Turn]) -> Option<String> {
   let (key, endpoint, model) = (
      options.api_key.trim(),
      options.endpoint.trim(),
      options.model.trim(),
   );
   if key.is_empty() || endpoint.is_empty() || model.is_empty() {
      toast("TriviaAI: API settings are incomplete.");
      return None;
   }
   let user = username().await;
   let at = now();
   let offset = local_offset(at).unwrap_or_default();
   let time = logic::js_time(i64::try_from(at).unwrap_or_default(), offset);
   let system = logic::system_prompt(&options.prompt, user.as_deref(), &time);
   let mut messages = vec![json::object([
      ("role", json::string("system")),
      ("content", json::string(&system)),
   ])];
   for turn in turns {
      let content = content_json(&turn.content, options.base64).await;
      messages.push(json::object([
         ("role", json::string(turn.role)),
         ("content", content),
      ]));
   }
   let body = json::object([
      ("model", json::string(model)),
      ("messages", json::array(messages)),
      ("max_tokens", logic::max_tokens(options.tokens).to_string()),
   ]);
   let request = Request {
      method:  Method::Post,
      url:     endpoint.to_owned(),
      headers: vec![
         ("Content-Type".to_owned(), "application/json".to_owned()),
         ("Authorization".to_owned(), format!("Bearer {key}")),
      ],
      body:    Some(body.into_bytes()),
   };
   let response = match fetch(request).await {
      Ok(response) => response,
      Err(err) => {
         write(
            Level::Error,
            &format!("Error getting response from AI model: {err:?}"),
         );
         toast("Error getting response from AI model");
         return None;
      },
   };
   let raw = String::from_utf8_lossy(&response.body).into_owned();
   let data = Value::parse(&raw);
   let error = data.as_ref().and_then(|data| data.get("error"));
   if !(200..300).contains(&response.status) || error.is_some() {
      let message = error
         .and_then(|error| text(&error, &["message"]))
         .or_else(|| (!raw.is_empty()).then(|| raw.clone()))
         .unwrap_or_else(|| format!("Status {}", response.status));
      write(Level::Error, &format!("API Error: {message}"));
      toast(&clip(&message));
      return None;
   }
   let reply = data
      .and_then(|data| data.get("choices")?.items().into_iter().next())
      .and_then(|choice| text(&choice, &["message", "content"]))
      .filter(|reply| !reply.trim().is_empty());
   if reply.is_none() {
      write(Level::Warn, "no response from AI model");
   }
   reply
}

async fn reply(channel: u64, target: u64, content: &str) {
   let reference = json::object([
      ("channel_id", json::string(&channel.to_string())),
      ("message_id", json::string(&target.to_string())),
   ]);
   let body = json::object([
      ("content", json::string(content)),
      ("message_reference", reference),
   ]);
   let sent = send(Write {
      method: WriteMethod::Post,
      path:   format!("/channels/{channel}/messages"),
      body:   Some(body),
   })
   .await;
   match sent {
      Ok(response) if (200..300).contains(&response.status) => {},
      Ok(response) => {
         toast(&format!(
            "TriviaAI: Discord refused the reply ({})",
            response.status
         ))
      },
      Err(err) => {
         toast(&format!(
            "TriviaAI: could not send the reply ({})",
            err.name()
         ))
      },
   }
}

/// A message only you see, from Clyde, as Vencord's `sendBotMessage` adds.
fn bot_message(channel: u64, guild: Option<u64>, content: &str) {
   let at = now();
   let sequence = STATE.with_borrow_mut(|state| {
      state.sequence = state.sequence.wrapping_add(1);
      state.sequence
   });
   let json = local::message_create(&Local {
      id: local::snowflake(at, sequence),
      channel,
      guild,
      author: Author {
         id:          CLYDE,
         username:    "Clyde",
         global_name: None,
         avatar:      None,
         bot:         true,
      },
      content,
      flags: local::EPHEMERAL,
      now_ms: at,
      reply_to: None,
   });
   if let Err(err) = enqueue(Event::MessageCreate.name(), &json) {
      write(Level::Warn, &format!("could not show the answer: {err:?}"));
      toast("TriviaAI: could not show the answer");
   }
}

struct TriviaAi;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [discord_read, discord_write, http, rewrite],
   enabled: false,
   warning: "Sends the message you pick, and any earlier ones you ask for, to the AI service you \
             set, with your own API key. Auto Reply mode sends the answer to the chat as you.",
   description: "A plugin that helps you answer trivia questions using AI.",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for TriviaAi {
   async fn init() -> Result<(), String> {
      let action = MessageAction {
         row:         Choice {
            label:  "Answer With AI".to_owned(),
            icon:   Some(Icon::Svg(format!(
               "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\"><path \
                fill=\"currentColor\" d=\"{ROBOT}\"/></svg>"
            ))),
            danger: false,
         },
         priority:    0,
         conditional: true,
         children:    Vec::new(),
      };
      let action = add_message_action(ANSWER, &action).map_err(|err| err.name().to_owned())?;
      STATE.with_borrow_mut(|state| state.action = Some(action));
      Ok(())
   }

   fn action_visible(_tag: u32, message: &Message) -> bool {
      let images = Options::load().images;
      let image_attachment = images
         && message.attachments().iter().any(|file| {
            file
               .content_type()
               .is_some_and(|kind| kind.starts_with("image/"))
         });
      logic::offered(
         &message.content().unwrap_or_default(),
         message.embeds().len(),
         image_attachment,
         images,
      )
   }

   async fn message_action(_tag: u32, _child: Option<u32>, message: &Message) {
      let (Some(target), Some(channel)) = (message.id(), message.channel()) else {
         return;
      };
      let guild = message.guild();
      let options = Options::load();
      let (earlier, asked) = history(message, channel, logic::context(options.context)).await;
      let shape = Shape {
         images:    options.images,
         names:     options.names,
         assistant: options.assistant,
      };
      let turns = logic::turns(&earlier, &asked, current_user().unwrap_or_default(), shape);
      if turns.is_empty() {
         return;
      }
      let Some(text) = answer(&options, &turns).await else {
         return;
      };
      match options.mode {
         Mode::AutoReply => reply(channel, target, &text).await,
         Mode::Chatbar => {
            if let Err(err) = insert_composer(&text) {
               toast(&format!(
                  "TriviaAI: could not fill the chat bar ({})",
                  err.name()
               ));
            }
         },
         Mode::Bot => bot_message(channel, guild, &text),
      }
   }
}
