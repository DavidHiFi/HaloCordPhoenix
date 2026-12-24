mod logic;

use std::cell::RefCell;

use logic::{
   Format,
   Icon,
};
use sunbird::plugin::{
   commands::{
      Choice as OptionChoice,
      ChoiceValue,
      Command,
      CommandOption,
      CommandShape,
      Invocation,
      OptionKind,
      OptionValue,
      Outcome,
      declare_command,
   },
   discord::get,
   json::Value,
   types::Place,
   ui::copy,
};

#[derive(Clone, Copy, sunbird_sdk::Choice)]
enum DefaultFormat {
   #[choice(value = "markdown", label = "Markdown table")]
   Markdown,
   #[choice(value = "json", label = "JSON")]
   Json,
   #[choice(value = "urls", label = "Link list")]
   Urls,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "format",
      title = "Default format",
      description = "The format /icons uses when you do not pick one",
      default = DefaultFormat::Markdown
   )]
   format: DefaultFormat,
   #[setting(
      key = "show",
      title = "Show the text too",
      description = "Also show what was copied in the reply, not only the count",
      default = false
   )]
   show:   bool,
}

thread_local! {
   static COMMAND: RefCell<Option<Command>> = const { RefCell::new(None) };
}

fn choices(values: &[(&str, &str)]) -> Vec<OptionChoice> {
   values
      .iter()
      .map(|(value, name)| {
         OptionChoice {
            name:  (*name).to_owned(),
            value: ChoiceValue::Text((*value).to_owned()),
         }
      })
      .collect()
}

fn shape() -> CommandShape {
   CommandShape::Options(vec![
      CommandOption {
         name: "type".to_owned(),
         description: "What to export (default: all)".to_owned(),
         kind: OptionKind::Text,
         required: false,
         choices: choices(&[("all", "Emojis and stickers"), ("emojis", "Emojis only"), ("stickers", "Stickers only")]),
         ..Default::default()
      },
      CommandOption {
         name: "format".to_owned(),
         description: "Output format (default: your setting)".to_owned(),
         kind: OptionKind::Text,
         required: false,
         choices: choices(&[("markdown", "Markdown table"), ("json", "JSON"), ("urls", "Link list")]),
         ..Default::default()
      },
   ])
}

fn text(invocation: &Invocation, name: &str) -> Option<String> {
   invocation.arguments.iter().find(|argument| argument.name == name).and_then(|argument| {
      match &argument.value {
         OptionValue::Text(text) => Some(text.clone()),
         _ => None,
      }
   })
}

async fn list(path: String) -> Result<Vec<Value>, String> {
   match get(path).await {
      Ok(response) if response.status == 200 => {
         Value::parse(&response.body).map(|body| body.items()).ok_or_else(|| "Discord sent something unreadable".to_owned())
      },
      Ok(response) => Err(format!("Discord said no (HTTP {})", response.status)),
      Err(err) => Err(format!("Could not ask Discord: {}", err.name())),
   }
}

fn field(value: &Value, key: &str) -> Option<String> {
   value.get(key)?.text()
}

struct IconExport;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [discord_read],
   description: "Adds /icons, which copies every emoji and sticker of the server you are in as a Markdown table, JSON or a link list",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for IconExport {
   async fn init() -> Result<(), String> {
      let command = declare_command(0, "icons", "Copy all emojis and stickers of this server to your clipboard", None, &shape())
         .map_err(|err| format!("/icons: {err:?}"))?;
      COMMAND.set(Some(command));
      Ok(())
   }

   async fn invoked(_tag: u32, invocation: Invocation, place: Place) -> Outcome {
      let Some(guild) = place.guild else {
         return Outcome::Reply("`/icons` only works inside a server.".to_owned());
      };
      let options = Options::load();
      let kind = text(&invocation, "type").unwrap_or_else(|| "all".to_owned());
      let format = text(&invocation, "format").and_then(|name| Format::parse(&name)).unwrap_or(match options.format {
         DefaultFormat::Markdown => Format::Markdown,
         DefaultFormat::Json => Format::Json,
         DefaultFormat::Urls => Format::Urls,
      });
      let mut items: Vec<Icon> = Vec::new();
      if kind != "stickers" {
         match list(format!("/guilds/{guild}/emojis")).await {
            Ok(emojis) => {
               items.extend(emojis.iter().filter_map(|emoji| {
                  let animated = emoji.get("animated").and_then(|flag| flag.boolean()).unwrap_or(false);
                  Some(logic::emoji(&field(emoji, "id")?, &field(emoji, "name").unwrap_or_default(), animated))
               }));
            },
            Err(note) => return Outcome::Reply(format!("Could not read the emojis. {note}")),
         }
      }
      if kind != "emojis" {
         match list(format!("/guilds/{guild}/stickers")).await {
            Ok(stickers) => {
               items.extend(stickers.iter().filter_map(|sticker| {
                  let format_type = sticker.get("format_type").and_then(|kind| kind.unsigned()).unwrap_or(1);
                  Some(logic::sticker(&field(sticker, "id")?, &field(sticker, "name").unwrap_or_default(), format_type))
               }));
            },
            Err(note) => return Outcome::Reply(format!("Could not read the stickers. {note}")),
         }
      }
      if items.is_empty() {
         return Outcome::Reply("This server has nothing to export.".to_owned());
      }
      let text = logic::format(&items, format);
      copy(&text);
      let emojis = items.iter().filter(|icon| icon.kind == logic::Kind::Emoji).count();
      let note = format!(
         "Copied {emojis} emojis and {} stickers as {}. Paste them anywhere.",
         items.len() - emojis,
         format.name()
      );
      if options.show {
         let fence = if format == Format::Json { "json" } else { "" };
         Outcome::Reply(format!("{note}\n```{fence}\n{text}\n```"))
      } else {
         Outcome::Reply(note)
      }
   }
}
