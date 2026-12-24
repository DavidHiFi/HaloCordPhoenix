mod logic;

use std::cell::{
   Cell,
   RefCell,
};

use exports::sunbird::plugin::ui_handler;
use logic::{
   Embed,
   File,
   Format,
   Include,
   Msg,
   Reply,
};
use sunbird::plugin::{
   commands::{
      Argument,
      Command,
      Outcome,
      Parameter,
      ParameterKind,
      Value as CommandValue,
      declare,
   },
   discord::get,
   host::{
      now,
      sleep,
   },
   json::Value,
   log::{
      Level,
      write,
   },
   types::{
      Icon,
      Place,
   },
   ui::{
      Button,
      ButtonStyle,
      Component,
      Mounted,
      Node,
      current_place,
      mount,
      save_file,
      toast,
   },
};
use sunbird_sdk::Slot;

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Kind {
   #[choice(value = "html", label = "Web page (HTML), with pictures and videos")]
   Html,
   #[choice(value = "txt", label = "Plain text (TXT)")]
   Txt,
   #[choice(value = "md", label = "Markdown (MD)")]
   Md,
   #[choice(value = "json", label = "Everything, structured (JSON)")]
   Json,
   #[choice(value = "csv", label = "Spreadsheet (CSV)")]
   Csv,
}

impl Kind {
   const fn format(self) -> Format {
      match self {
         Self::Html => Format::Html,
         Self::Txt => Format::Txt,
         Self::Md => Format::Md,
         Self::Json => Format::Json,
         Self::Csv => Format::Csv,
      }
   }
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(key = "format", title = "File type", description = "What kind of file the export saves", default = Kind::Html)]
   format:    Kind,
   #[setting(key = "includeMedia", title = "Include pictures and files", description = "List each message's pictures, videos and files. The web page shows them", default = true)]
   media:     bool,
   #[setting(key = "includeEmbeds", title = "Include link previews", description = "Keep the previews Discord made for links", default = true)]
   embeds:    bool,
   #[setting(key = "includeReactions", title = "Include reactions", description = "Keep each message's reactions and their counts", default = true)]
   reactions: bool,
   #[setting(key = "maxMessages", title = "Most messages", description = "Stop after this many of the newest messages. 0 saves the whole chat", default = 0.0)]
   most:      f64,
   #[setting(key = "button", title = "Show the button", description = "Put an export button in the title bar", default = true)]
   button:    bool,
   #[setting(key = "command", title = "Add /exportdm", description = "Export the open chat by command, with an optional file type", default = true)]
   command:   bool,
}

const BUTTON: u32 = 1;
const COMMAND: u32 = 2;

/// Discord's own per-request most.
const PAGE: usize = 100;

#[derive(Default)]
struct State {
   _button:  Option<(Node, Mounted)>,
   _command: Option<Command>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
   static BUSY: Cell<bool> = const { Cell::new(false) };
}

fn button(wanted: bool) -> Option<(Node, Mounted)> {
   if !wanted {
      return None;
   }
   let look = Component::Button(Button {
      label:    "Export this chat".to_owned(),
      icon:     Some(Icon::Mana("Download".to_owned())),
      style:    ButtonStyle::Icon,
      active:   false,
      disabled: false,
   });
   Node::create(BUTTON, &look)
      .map_err(|err| err.name().to_owned())
      .and_then(|node| mount("title-bar", &node).or_else(|_| mount(Slot::HeaderActions.name(), &node)).map(|mounted| (node, mounted)).map_err(|err| err.name().to_owned()))
      .inspect_err(|err| write(Level::Info, &format!("hc-export-dm: no title bar button: {err}")))
      .ok()
}

fn command(wanted: bool) -> Option<Command> {
   if !wanted {
      return None;
   }
   let parameters = [Parameter {
      name:        "format".to_owned(),
      description: "html, txt, md, json or csv. Leave it out to use the setting".to_owned(),
      kind:        ParameterKind::Text,
      required:    false,
   }];
   declare(COMMAND, "exportdm", "Save the open DM or channel as a file", None, &parameters)
      .inspect_err(|err| write(Level::Info, &format!("hc-export-dm: no /exportdm: {err:?}")))
      .ok()
}

fn text(value: &Value, key: &str) -> Option<String> {
   value.get(key)?.text().filter(|text| !text.is_empty())
}

fn snowflake(value: &Value, key: &str) -> Option<String> {
   let field = value.get(key)?;
   field.text().or_else(|| field.unsigned().map(|id| id.to_string()))
}

fn author(user: Option<&Value>) -> (String, String, Option<String>) {
   let Some(user) = user else {
      return (String::new(), "Unknown".to_owned(), None);
   };
   let name = text(user, "global_name").or_else(|| text(user, "username")).unwrap_or_else(|| "Unknown".to_owned());
   (snowflake(user, "id").unwrap_or_default(), name, text(user, "avatar"))
}

fn message(value: &Value) -> Msg {
   let (author_id, author_name, avatar) = author(value.get("author").as_ref());
   let attachments = value
      .get("attachments")
      .map(|list| {
         list
            .items()
            .iter()
            .map(|file| File {
               filename:     text(file, "filename").unwrap_or_else(|| "file".to_owned()),
               url:          text(file, "url").unwrap_or_default(),
               size:         file.get("size").and_then(|size| size.unsigned()).unwrap_or_default(),
               content_type: text(file, "content_type").unwrap_or_default(),
            })
            .collect()
      })
      .unwrap_or_default();
   let embeds = value
      .get("embeds")
      .map(|list| {
         list
            .items()
            .iter()
            .map(|embed| Embed {
               title:       text(embed, "title"),
               description: text(embed, "description"),
               url:         text(embed, "url"),
               image:       embed.get("image").or_else(|| embed.get("thumbnail")).and_then(|image| text(&image, "url")),
            })
            .filter(|embed| embed.title.is_some() || embed.description.is_some() || embed.url.is_some() || embed.image.is_some())
            .collect()
      })
      .unwrap_or_default();
   let stickers = value.get("sticker_items").map(|list| list.items().iter().filter_map(|sticker| text(sticker, "name")).collect()).unwrap_or_default();
   let reactions = value
      .get("reactions")
      .map(|list| {
         list
            .items()
            .iter()
            .filter_map(|reaction| {
               let emoji = reaction.get("emoji")?;
               let name = text(&emoji, "name")?;
               let shown = if emoji.get("id").is_some_and(|id| id.kind() != sunbird::plugin::json::Kind::Null) { format!(":{name}:") } else { name };
               Some((shown, reaction.get("count").and_then(|count| count.unsigned()).unwrap_or(1)))
            })
            .collect()
      })
      .unwrap_or_default();
   let reply = value.get("referenced_message").filter(|reply| reply.kind() == sunbird::plugin::json::Kind::Object).map(|reply| Reply {
      id:      snowflake(&reply, "id").unwrap_or_default(),
      author:  author(reply.get("author").as_ref()).1,
      content: text(&reply, "content").unwrap_or_default(),
   });
   Msg {
      id: snowflake(value, "id").unwrap_or_default(),
      timestamp: text(value, "timestamp").unwrap_or_default(),
      edited: text(value, "edited_timestamp"),
      author_id,
      author: author_name,
      avatar,
      content: text(value, "content").unwrap_or_default(),
      attachments,
      embeds,
      stickers,
      reactions,
      reply,
      pinned: value.get("pinned").and_then(|pinned| pinned.boolean()).unwrap_or(false),
   }
}

/// One Discord read, waiting out "slow down" answers.
async fn read(path: &str) -> Result<Value, String> {
   for _ in 0..5 {
      let response = get(path.to_owned()).await.map_err(|err| format!("{err:?}"))?;
      match response.status {
         200..300 => return Value::parse(&response.body).ok_or_else(|| "Discord's answer is not JSON".to_owned()),
         429 => sleep(logic::retry_after_ms(&response.body)).await,
         403 => return Err("you can't read this chat's history".to_owned()),
         404 => return Err("Discord can't find this chat".to_owned()),
         status => return Err(format!("Discord said {status}")),
      }
   }
   Err("Discord kept saying slow down".to_owned())
}

async fn chat_name(channel: u64) -> String {
   let Ok(info) = read(&format!("/channels/{channel}")).await else {
      return format!("Chat {channel}");
   };
   if let Some(name) = text(&info, "name") {
      return name;
   }
   let people: Vec<String> = info.get("recipients").map(|list| list.items().iter().map(|user| author(Some(user)).1).collect()).unwrap_or_default();
   if people.is_empty() { format!("Chat {channel}") } else { format!("DM with {}", people.join(", ")) }
}

async fn messages(channel: u64, most: usize) -> Result<Vec<Msg>, String> {
   let mut out: Vec<Msg> = Vec::new();
   let mut before: Option<String> = None;
   loop {
      let want = PAGE.min(most - out.len());
      let path = before.as_ref().map_or_else(
         || format!("/channels/{channel}/messages?limit={want}"),
         |before| format!("/channels/{channel}/messages?limit={want}&before={before}"),
      );
      let page = read(&path).await?;
      let items = page.items();
      out.extend(items.iter().map(message));
      if items.len() < want || out.len() >= most {
         break;
      }
      before = out.last().map(|last| last.id.clone());
      if out.len() % 1000 == 0 {
         toast(&format!("Export DM: {} messages so far...", out.len()));
      }
   }
   out.reverse();
   Ok(out)
}

async fn export(place: Place, format: Option<Format>) -> String {
   let Some(channel) = place.channel else {
      return "Open a DM or channel first.".to_owned();
   };
   if BUSY.replace(true) {
      return "An export is already running. Wait for it to finish.".to_owned();
   }
   let options = Options::load();
   let format = format.unwrap_or_else(|| options.format.format());
   toast("Export DM: reading the chat...");
   let result = async {
      let name = chat_name(channel).await;
      let list = messages(channel, logic::most(options.most)).await?;
      if list.is_empty() {
         return Ok("This chat has no messages to export.".to_owned());
      }
      let include = Include { media: options.media, embeds: options.embeds, reactions: options.reactions };
      let file = logic::render(format, &name, &logic::date(now()), &list, include);
      match save_file(logic::file_name(&name, format), file.into_bytes()).await {
         Ok(true) => Ok(format!("Saved {} messages from {name}.", list.len())),
         Ok(false) => Ok("Export cancelled.".to_owned()),
         Err(err) => Err(format!("could not save the file ({})", err.name())),
      }
   }
   .await;
   BUSY.set(false);
   result.unwrap_or_else(|err: String| format!("Export failed: {err}."))
}

struct ExportDm;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [discord_read],
   description: "Save a DM or channel as a web page, text, markdown, JSON or spreadsheet file",
   version: "0.1.2",
   author: "HaloCord (from TestCord's ExportDM)",
)]
impl Plugin for ExportDm {
   async fn init() -> Result<(), String> {
      let options = Options::load();
      STATE.with_borrow_mut(|state| {
         state._button = button(options.button);
         state._command = command(options.command);
      });
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      STATE.with_borrow_mut(|state| match key {
         OptionsKey::Button => {
            state._button = None;
            state._button = button(options.button);
         },
         OptionsKey::Command => {
            state._command = None;
            state._command = command(options.command);
         },
         _ => {},
      });
   }

   async fn ui_event(_tag: u32, event: ui_handler::Event, place: Place) {
      if !matches!(event, ui_handler::Event::Press) {
         return;
      }
      let place = if place.channel.is_some() { place } else { current_place() };
      toast(&export(place, None).await);
   }

   async fn command_with(_tag: u32, arguments: Vec<Argument>, place: Place) -> Outcome {
      let mut format = None;
      for argument in arguments {
         if let CommandValue::Text(text) = argument.value {
            match Format::parse(&text) {
               Some(found) => format = Some(found),
               None => return Outcome::Reply(format!("\"{text}\" is not a file type. Use html, txt, md, json or csv.")),
            }
         }
      }
      Outcome::Reply(export(place, format).await)
   }
}
