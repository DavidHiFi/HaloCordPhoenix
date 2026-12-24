mod logic;

use std::cell::RefCell;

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
   host::now,
   types::Place,
   ui::copy,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "defaultColor",
      title = "Default color",
      description = "Default embed color (hex format, e.g. #5865F2)",
      default = "#5865F2"
   )]
   default_color: String,
   #[setting(
      key = "autoCopy",
      title = "Copy automatically",
      description = "Copy the JSON to your clipboard as soon as it is made",
      default = true
   )]
   auto_copy:     bool,
   #[setting(
      key = "site",
      title = "Embed site",
      description = "Where the reply says to paste the JSON",
      default = "https://discohook.org/"
   )]
   site:          String,
}

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {
   Build,
   Fields,
}

thread_local! {
   static COMMANDS: RefCell<Vec<Command>> = const { RefCell::new(Vec::new()) };
}

fn parameter(name: &str, description: &str, required: bool) -> Parameter {
   Parameter {
      name: name.to_owned(),
      description: description.to_owned(),
      kind: ParameterKind::Text,
      required,
   }
}

fn text(arguments: &[Argument], name: &str) -> String {
   arguments
      .iter()
      .find(|argument| argument.name == name)
      .and_then(|argument| {
         match &argument.value {
            Value::Text(text) => Some(text.clone()),
            _ => None,
         }
      })
      .unwrap_or_default()
}

struct EmbedBuilder;

#[sunbird_sdk::plugin(
   tags: Hook,
   settings: Options,
   description: "Builds embed JSON with /embedbuild and /embedfield, to paste into an embed site",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for EmbedBuilder {
   async fn init() -> Result<(), String> {
      let build = declare(Hook::Build.into(), "embedbuild", "Generate embed JSON", None, &[
         parameter("title", "Embed title", true),
         parameter("description", "Embed description", true),
         parameter("color", "Embed color (hex format, e.g. #FF0000)", false),
         parameter("image", "Image URL", false),
         parameter("thumbnail", "Thumbnail URL", false),
         parameter("footer", "Footer text", false),
      ])
      .map_err(|err| format!("{err:?}"))?;
      let fields = declare(Hook::Fields.into(), "embedfield", "Generate embed JSON with fields", None, &[
         parameter("title", "Embed title", true),
         parameter("fields", "Fields (format: Name1:Value1|Name2:Value2)", true),
         parameter("color", "Embed color (hex format)", false),
      ])
      .map_err(|err| format!("{err:?}"))?;
      COMMANDS.set(vec![build, fields]);
      Ok(())
   }

   async fn command_with(tag: Hook, arguments: Vec<Argument>, _place: Place) -> Outcome {
      let options = Options::load();
      let mut color = text(&arguments, "color");
      if color.is_empty() {
         color = options.default_color;
      }
      let json = match tag {
         Hook::Build => {
            logic::build(&logic::Embed {
               title:       &text(&arguments, "title"),
               description: &text(&arguments, "description"),
               color:       &color,
               image:       &text(&arguments, "image"),
               thumbnail:   &text(&arguments, "thumbnail"),
               footer:      &text(&arguments, "footer"),
               time:        now(),
            })
         },
         Hook::Fields => {
            logic::build_fields(&text(&arguments, "title"), &text(&arguments, "fields"), &color, now())
         },
      };
      let note = if options.auto_copy {
         copy(&json);
         format!("Copied to clipboard! Paste into {}", options.site)
      } else {
         format!("Copy this JSON and paste into {}", options.site)
      };
      Outcome::Reply(format!("```json\n{json}\n```\n{note}"))
   }
}
