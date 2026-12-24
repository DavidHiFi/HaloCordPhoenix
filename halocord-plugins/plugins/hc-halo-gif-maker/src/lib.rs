mod captions;
mod editor;
mod logic;
mod making;

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler::Event;
use sunbird::plugin::{
   commands::{
      Branch,
      Command,
      CommandOption,
      CommandShape,
      Invocation,
      OptionKind,
      OptionValue,
      Outcome,
      Subcommand,
      declare_command,
   },
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   entities::Message,
   host::{
      current_user,
      now,
      sleep,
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
   types::{
      Icon,
      Place,
   },
   ui::{
      Action,
      Choice,
      MessageAction,
      add_message_action,
      choose,
      current_place,
      toast,
   },
};

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Speed {
   #[choice(value = "100", label = "0.1 seconds")]
   Tenth,
   #[choice(value = "200", label = "0.2 seconds")]
   Fifth,
   #[choice(value = "500", label = "0.5 seconds")]
   Half,
   #[choice(value = "1000", label = "1 second")]
   One,
   #[choice(value = "2000", label = "2 seconds")]
   Two,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "speed",
      title = "Time on each picture",
      description = "How long each picture stays before the next",
      default = Speed::Half
   )]
   speed:      Speed,
   #[setting(
      key = "maxWidth",
      title = "Max width",
      description = "Maximum auto-fit width.",
      default = 1024.0
   )]
   max_width:  f64,
   #[setting(
      key = "maxHeight",
      title = "Max height",
      description = "Maximum auto-fit height.",
      default = 576.0
   )]
   max_height: f64,
   #[setting(
      key = "askFirst",
      title = "Ask before sending",
      description = "Show a yes or no box with the GIF's size before /gifmaker sends it here",
      default = true
   )]
   ask_first:  bool,
}

const FILENAME: &str = "gif-maker.gif";

thread_local! {
   static COMMAND: RefCell<Option<Command>> = const { RefCell::new(None) };
   static ROW: RefCell<Option<Action>> = const { RefCell::new(None) };
   static BUSY: RefCell<bool> = const { RefCell::new(false) };
}

fn log(text: &str) {
   write(Level::Warn, &format!("gif-maker: {text}"));
}

fn delay(speed: Speed) -> u32 {
   match speed {
      Speed::Tenth => 100,
      Speed::Fifth => 200,
      Speed::Half => 500,
      Speed::One => 1000,
      Speed::Two => 2000,
   }
}

/// A size setting as whole pixels, kept between 16 and 4096 so a typo can't make a huge GIF.
fn pixels(value: f64, fallback: u32) -> u32 {
   if !value.is_finite() || value < 1.0 {
      return fallback;
   }
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped first")]
   let whole = value.round().clamp(16.0, 4096.0) as u32;
   whole
}

fn declare() -> Result<(), String> {
   let branches = (logic::FEWEST..=logic::MOST)
      .map(|count| {
         let mut options: Vec<CommandOption> = (1..=count)
            .map(|at| CommandOption {
               name: format!("picture{at}"),
               description: format!("Picture {at} of {count}"),
               kind: OptionKind::Attachment,
               required: true,
               ..Default::default()
            })
            .collect();
         options.push(CommandOption {
            name: "text".to_owned(),
            description: "A message to send with the GIF".to_owned(),
            kind: OptionKind::Text,
            required: false,
            ..Default::default()
         });
         Branch::Subcommand(Subcommand {
            name: count.to_string(),
            description: format!("Make a looping GIF of {count} pictures and send it here"),
            options,
         })
      })
      .collect();
   let command = declare_command(
      Hook::Command.into(),
      "gifmaker",
      "Turn pictures into one looping GIF and send it here",
      None,
      &CommandShape::Subcommands(branches),
   )
   .map_err(|err| format!("/gifmaker: {err:?}"))?;
   COMMAND.set(Some(command));
   Ok(())
}

async fn confirm(count: usize, size: (u32, u32), bytes: usize) -> bool {
   let text = format!(
      "Send a GIF of {count} pictures ({} by {}, {}) here?",
      size.0,
      size.1,
      logic::size(bytes)
   );
   let options = vec![
      Choice {
         label: "Send".to_owned(),
         icon: None,
         danger: false,
      },
      Choice {
         label: "Cancel".to_owned(),
         icon: None,
         danger: false,
      },
   ];
   choose(Some("GIF maker".to_owned()), Some(text), options).await == Some(0)
}

async fn discard(uploaded_filename: &str) {
   let request = Write {
      method: WriteMethod::Delete,
      path:   logic::discard_path(uploaded_filename),
      body:   None,
   };
   match send(request).await {
      Ok(response) if (200..300).contains(&response.status) || response.status == 404 => {},
      // Discord drops uploads no message took on its own after a while.
      Ok(response) => log(&format!("Discord kept an unused upload ({}); it expires by itself", response.status)),
      Err(err) => log(&format!("couldn't throw away an unused upload: {}", err.name())),
   }
}

/// Uploads `gif` to `channel` as a send would; the name Discord stored it under.
async fn upload(channel: u64, gif: &[u8]) -> Result<String, String> {
   let request = Write {
      method: WriteMethod::Post,
      path:   format!("/channels/{channel}/attachments"),
      body:   Some(logic::upload_request(FILENAME, gif.len())),
   };
   let response = send(request).await.map_err(|err| err.name().to_owned())?;
   if !(200..300).contains(&response.status) {
      return Err(format!("Discord refused the upload ({})", response.status));
   }
   let answer = Value::parse(&response.body).ok_or("Discord's upload answer wasn't JSON")?;
   let target = answer
      .get("attachments")
      .map(|list| list.items())
      .unwrap_or_default()
      .into_iter()
      .next()
      .ok_or("Discord's upload answer had no file")?;
   let (Some(url), Some(stored)) = (
      target.get("upload_url").and_then(|url| url.text()),
      target.get("upload_filename").and_then(|name| name.text()),
   ) else {
      return Err("Discord's upload answer had no address".to_owned());
   };
   // The upload address is signed, so it takes no login.
   let put = Request {
      method:  Method::Put,
      url,
      headers: Vec::new(),
      body:    Some(gif.to_vec()),
   };
   match fetch(put).await {
      Ok(response) if (200..300).contains(&response.status) => Ok(stored),
      Ok(response) => {
         discard(&stored).await;
         Err(format!("the file server refused the GIF ({})", response.status))
      },
      Err(err) => {
         discard(&stored).await;
         Err(format!("the GIF didn't upload ({err:?})"))
      },
   }
}

async fn make(invocation: Invocation, place: Place) -> Result<String, String> {
   let channel = place.channel.ok_or("open the chat to send it to first")?;
   let account = current_user();
   let count = logic::count(&invocation.path).ok_or("pick how many pictures, like /gifmaker 3")?;
   let mut pictures = Vec::new();
   let mut text = String::new();
   for argument in invocation.arguments {
      match argument.value {
         OptionValue::Attachment(file) => pictures.push(file.bytes),
         OptionValue::Text(value) if argument.name == "text" => text = value,
         _ => {},
      }
   }
   if pictures.len() != count as usize {
      return Err("not every picture was picked".to_owned());
   }
   let options = Options::load();
   toast("Making the GIF...");
   let mut maker = making::Maker::new(
      pixels(options.max_width, 1024),
      pixels(options.max_height, 576),
      delay(options.speed),
   );
   for (at, bytes) in pictures.into_iter().enumerate() {
      let picture = making::decode(&bytes, at)?;
      drop(bytes);
      // Each wait hands the CPU back to Sunbird, which stops plugin code that runs 5 s straight.
      sleep(1).await;
      maker.push(&picture)?;
      sleep(1).await;
   }
   let (gif, gif_width, gif_height) = maker.finish()?;
   // "Here" is the chat it was asked from: making the GIF takes a while, and the chat on screen
   // may have changed meanwhile.
   let still_here = || current_place().channel == Some(channel) && current_user() == account;
   if !still_here() {
      return Ok("You left the chat while the GIF was made, so nothing was sent.".to_owned());
   }
   if options.ask_first {
      if !confirm(count as usize, (gif_width, gif_height), gif.len()).await {
         return Ok("Nothing was sent.".to_owned());
      }
      if !still_here() {
         return Ok("You left the chat, so nothing was sent.".to_owned());
      }
   }
   deliver(channel, &gif, &text, still_here).await?;
   Ok("Sent the GIF.".to_owned())
}

/// Uploads `gif` and sends it to `channel` with `text`, unless `here` stops being so on the way.
async fn deliver(
   channel: u64,
   gif: &[u8],
   text: &str,
   here: impl Fn() -> bool,
) -> Result<(), String> {
   let stored = upload(channel, gif).await?;
   if !here() {
      discard(&stored).await;
      return Err("you left the chat while the GIF uploaded, so nothing was sent".to_owned());
   }
   let message = Write {
      method: WriteMethod::Post,
      path:   format!("/channels/{channel}/messages"),
      body:   Some(logic::message_body(text, FILENAME, &stored, now() << 22)),
   };
   match send(message).await {
      Ok(response) if (200..300).contains(&response.status) => Ok(()),
      Ok(response) => {
         discard(&stored).await;
         Err(format!("Discord refused the message ({})", response.status))
      },
      Err(err) => {
         discard(&stored).await;
         Err(err.name().to_owned())
      },
   }
}

/// `width` by `height` shrunk to fit the size settings, its shape kept.
fn fitted(width: u32, height: u32) -> (u32, u32) {
   let options = Options::load();
   let (width, height) =
      making::fit(width, height, pixels(options.max_width, 1024), pixels(options.max_height, 576));
   let side = |value: u32| value.clamp(logic::LEAST_SIDE, logic::MOST_SIDE);
   (side(width), side(height))
}

/// The picture of `message` the editor opens, and its size when Discord says: the first picture
/// attached, a linked GIF, or the first embed's, as GifMaker looked.
fn picture(message: &Message) -> Option<(String, Option<(u32, u32)>)> {
   let json = message.json();
   let size = |value: &Value| {
      let side = |key| value.get(key).and_then(|side| side.unsigned());
      let side = |key| side(key).and_then(|side| u32::try_from(side).ok()).filter(|side| *side > 0);
      Some((side("width")?, side("height")?))
   };
   let text = |value: &Value, key: &str| {
      value.get(key).and_then(|text| text.text()).filter(|text| !text.is_empty())
   };
   let list = |key: &str| json.get(key).map(|list| list.items()).unwrap_or_default();
   for file in list("attachments") {
      if text(&file, "content_type").is_some_and(|kind| logic::takes(&kind))
         && let Some(url) = text(&file, "proxy_url").or_else(|| text(&file, "url"))
      {
         return Some((logic::source(&url)?, size(&file)));
      }
   }
   if let Some(link) = message.content().as_deref().and_then(logic::linked_gif) {
      return Some((logic::source(&link)?, None));
   }
   let address = |media: &Value| text(media, "proxy_url").or_else(|| text(media, "url"));
   for embed in list("embeds") {
      let still = embed.get("image").or_else(|| embed.get("thumbnail"));
      let still_url = still.as_ref().and_then(address);
      let still_size = still.as_ref().and_then(size);
      if let Some(gif) = [text(&embed, "url"), still_url.clone()]
         .into_iter()
         .flatten()
         .find(|url| logic::is_gif(url))
      {
         return Some((logic::source(&gif)?, still_size));
      }
      let video = embed.get("video");
      if let Some(url) = video.as_ref().and_then(address) {
         return Some((logic::source(&url)?, video.as_ref().and_then(size)));
      }
      if let Some(url) = still_url {
         return Some((logic::source(&url)?, still_size));
      }
   }
   None
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Command,
   Row,
   /// The editor's window.
   Window,
   ModeNone,
   ModeCaption,
   ModeBubble,
   Caption,
   Font,
   Size,
   Base,
   Across,
   Down,
   Width,
   Height,
   Send,
   Export,
}

struct GifMaker;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   tags: Hook,
   grants: [discord_write, http],
   enabled: false,
   warning: "/gifmaker and the editor's Send button post the GIF to the open chat as you",
   description: "GIF maker: put a caption or a speech bubble on any picture or GIF in chat, and /gifmaker joins pictures into one looping GIF",
   version: "0.2.0",
   author: "Halo",
)]
impl Plugin for GifMaker {
   async fn init() -> Result<(), String> {
      declare()?;
      let row = MessageAction {
         row:         Choice {
            label:  "Make GIF".to_owned(),
            icon:   Some(Icon::Mana("gif".to_owned())),
            danger: false,
         },
         priority:    0,
         conditional: true,
         children:    Vec::new(),
      };
      let row = add_message_action(Hook::Row.into(), &row)
         .map_err(|err| format!("message row: {}", err.name()))?;
      ROW.set(Some(row));
      Ok(())
   }

   fn action_visible(tag: Hook, message: &Message) -> bool {
      tag == Hook::Row && picture(message).is_some()
   }

   async fn message_action(_tag: Hook, _child: Option<u32>, message: &Message) {
      if let Some((url, size)) = picture(message) {
         editor::open(url, size.map(|(width, height)| fitted(width, height))).await;
      }
   }

   async fn ui_event(tag: Hook, event: Event, place: Place) {
      editor::ui_event(tag, event, place).await;
   }

   async fn invoked(_tag: Hook, invocation: Invocation, place: Place) -> Outcome {
      if BUSY.replace(true) {
         return Outcome::Reply("Still making the last GIF; try again in a moment.".to_owned());
      }
      let result = make(invocation, place).await;
      BUSY.set(false);
      match result {
         Ok(done) => {
            toast(&done);
            Outcome::None
         },
         // A toast, since Sunbird stops waiting for a command's answer after 10 s.
         Err(reason) => {
            log(&reason);
            toast(&format!("No GIF: {reason}"));
            Outcome::None
         },
      }
   }
}
