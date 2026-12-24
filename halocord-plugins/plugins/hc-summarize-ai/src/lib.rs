mod logic;

use std::cell::RefCell;

use logic::Style;
use sunbird::plugin::{
   commands::{
      Argument,
      Command,
      Outcome,
      Parameter,
      ParameterKind,
      Value,
      declare,
   },
   discord::get,
   host::{
      now,
      sleep,
   },
   http::{
      Method,
      Request,
      fetch,
   },
   json::Value as Json,
   types::Place,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "apiUrl",
      title = "AI service address",
      description = "Any OpenAI-style chat completions address. Groq has a free tier",
      default = "https://api.groq.com/openai/v1/chat/completions"
   )]
   url:         String,
   #[setting(
      key = "apiKey",
      title = "AI service key",
      description = "Your own key for that service. /summary does nothing while this is empty",
      default = "",
      secret
   )]
   key:         String,
   #[setting(
      key = "model",
      title = "Model",
      description = "The model name the service expects",
      default = "llama-3.3-70b-versatile"
   )]
   model:       String,
   #[setting(
      key = "temperature",
      title = "Temperature",
      description = "0 keeps it precise, 1 makes it creative",
      default = 0.3
   )]
   temperature: f64,
   #[setting(
      key = "maxTokens",
      title = "Longest answer (tokens)",
      description = "The most the AI may write, 100 to 8000",
      default = 2000.0
   )]
   max_tokens:  f64,
   #[setting(
      key = "systemPrompt",
      title = "Instructions for the AI",
      description = "What the AI is told before the chat log",
      default = "You are a helpful assistant that summarizes Discord chat conversations. Be \
                 concise and factual.",
      multiline
   )]
   prompt:      String,
}

thread_local! {
   static COMMAND: RefCell<Option<Command>> = const { RefCell::new(None) };
}

struct Ask {
   channel: u64,
   style:   Style,
   person:  Option<u64>,
   hours:   Option<i64>,
   limit:   usize,
}

fn read_args(arguments: Vec<Argument>, place: &Place) -> Option<Ask> {
   let mut ask = Ask {
      channel: place.channel?,
      style:   Style::Medium,
      person:  None,
      hours:   None,
      limit:   logic::limit(None),
   };
   for argument in arguments {
      match (argument.name.as_str(), argument.value) {
         ("channel", Value::Channel(channel)) => ask.channel = channel,
         ("style", Value::Text(text)) => ask.style = Style::parse(&text),
         ("person", Value::User(user)) => ask.person = Some(user),
         ("timeframe", Value::Integer(hours)) => ask.hours = Some(hours),
         ("messages", Value::Integer(count)) => ask.limit = logic::limit(Some(count)),
         _ => {},
      }
   }
   Some(ask)
}

fn name_of(author: &Json) -> String {
   ["global_name", "username"]
      .into_iter()
      .find_map(|key| author.get(key).and_then(|value| value.text()))
      .unwrap_or_else(|| "Unknown".to_owned())
}

/// The chat log, oldest first, and the chosen person's name when one was given.
async fn read_log(ask: &Ask) -> Result<(Vec<String>, Option<String>), String> {
   let cutoff = ask.hours.and_then(|hours| logic::cutoff(now(), hours));
   let mut lines = Vec::new();
   let mut person = None;
   let mut before: Option<u64> = None;
   'pages: while lines.len() < ask.limit {
      let size = (ask.limit - lines.len()).min(100);
      let mut path = format!("/channels/{}/messages?limit={size}", ask.channel);
      if let Some(before) = before {
         path.push_str(&format!("&before={before}"));
      }
      let response = get(path).await.map_err(|err| format!("{err:?}"))?;
      if !(200..300).contains(&response.status) {
         return Err(format!("Discord answered {} when reading the channel", response.status));
      }
      let page = Json::parse(&response.body).map(|json| json.items()).unwrap_or_default();
      for message in &page {
         let Some(id) = message.get("id").and_then(|id| id.text()?.parse::<u64>().ok()) else {
            continue;
         };
         before = Some(id);
         if cutoff.is_some_and(|cutoff| id < cutoff) {
            break 'pages;
         }
         let Some(author) = message.get("author") else { continue };
         let author_id = author.get("id").and_then(|id| id.text()?.parse::<u64>().ok());
         if ask.person.is_some() && author_id != ask.person {
            continue;
         }
         let name = name_of(&author);
         if ask.person.is_some() {
            person = Some(name.clone());
         }
         let time = message.get("timestamp").and_then(|value| value.text()).unwrap_or_default();
         let text = message.get("content").and_then(|value| value.text()).unwrap_or_default();
         lines.push(logic::line(&time, &name, &text));
      }
      if page.len() < size {
         break;
      }
      sleep(250).await;
   }
   lines.reverse();
   Ok((lines, person))
}

async fn ask_ai(options: &Options, user: &str) -> Result<String, String> {
   let model = if options.model.trim().is_empty() { logic::DEFAULT_MODEL } else { &options.model };
   let url = if options.url.trim().is_empty() { logic::DEFAULT_URL } else { options.url.trim() };
   let system =
      if options.prompt.trim().is_empty() { logic::DEFAULT_PROMPT } else { &options.prompt };
   let body = logic::chat_body(model, system, user, options.temperature, options.max_tokens);
   let request = Request {
      method:  Method::Post,
      url:     url.to_owned(),
      headers: vec![
         ("Authorization".to_owned(), format!("Bearer {}", options.key.trim())),
         ("Content-Type".to_owned(), "application/json".to_owned()),
      ],
      body:    Some(body.into_bytes()),
   };
   let response = fetch(request).await.map_err(|err| format!("{err:?}"))?;
   if !(200..300).contains(&response.status) {
      return Err(format!("the AI service answered {}", response.status));
   }
   Json::parse(&String::from_utf8_lossy(&response.body))
      .and_then(|json| json.get("choices"))
      .map(|choices| choices.items())
      .and_then(|choices| choices.into_iter().next())
      .and_then(|choice| choice.get("message"))
      .and_then(|message| message.get("content"))
      .and_then(|content| content.text())
      .ok_or_else(|| "the answer had no text".to_owned())
}

async fn channel_name(channel: u64) -> String {
   let Ok(response) = get(format!("/channels/{channel}")).await else {
      return channel.to_string();
   };
   Json::parse(&response.body)
      .and_then(|json| json.get("name"))
      .and_then(|name| name.text())
      .unwrap_or_else(|| channel.to_string())
}

async fn summarize(ask: Ask) -> Result<String, String> {
   let options = Options::load();
   if options.key.trim().is_empty() {
      return Err("add your AI service key in Summarize AI's settings first".to_owned());
   }
   let name = channel_name(ask.channel).await;
   let (lines, person) = read_log(&ask).await?;
   let window = ask.hours.map(|hours| format!(", last {hours}h")).unwrap_or_default();
   if lines.is_empty() {
      return Ok(format!("No messages found in #{name}{window}."));
   }
   let prompt = logic::user_prompt(&lines.join("\n"), ask.style, &name, person.as_deref());
   let summary = ask_ai(&options, &prompt).await?;
   let from = person.map(|person| format!(", from {person}")).unwrap_or_default();
   let head = format!("**Summary of #{name}** ({} messages{window}{from})\n", lines.len());
   let room = 2000usize.saturating_sub(head.chars().count());
   Ok(format!("{head}{}", logic::fit(summary.trim(), room)))
}

fn parameter(name: &str, description: &str, kind: ParameterKind) -> Parameter {
   Parameter { name: name.to_owned(), description: description.to_owned(), kind, required: false }
}

struct SummarizeAi;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [discord_read, http],
   description: "Adds /summary, which sums up a channel's recent chat with your own AI key",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for SummarizeAi {
   async fn init() -> Result<(), String> {
      let command = declare(0, "summary", "Sum up a channel's recent messages with AI", None, &[
         parameter("channel", "Channel to sum up, or empty for this one", ParameterKind::Channel),
         parameter("style", "short, medium or detailed", ParameterKind::Text),
         parameter("person", "Only this person's messages", ParameterKind::User),
         parameter("timeframe", "Hours back to look, such as 1, 6 or 24", ParameterKind::Integer),
         parameter("messages", "Most messages to read, 10 to 500 (100)", ParameterKind::Integer),
      ])
      .map_err(|err| format!("{err:?}"))?;
      COMMAND.set(Some(command));
      Ok(())
   }

   async fn command_with(_tag: u32, arguments: Vec<Argument>, place: Place) -> Outcome {
      let Some(ask) = read_args(arguments, &place) else {
         return Outcome::Reply("/summary needs a channel.".to_owned());
      };
      match summarize(ask).await {
         Ok(text) => Outcome::Reply(text),
         Err(err) => Outcome::Reply(format!("Couldn't sum it up: {err}.")),
      }
   }
}
