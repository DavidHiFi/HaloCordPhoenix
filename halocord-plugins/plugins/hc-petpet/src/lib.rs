//! PetPet (Vencord's PetPet): `/petpet` pats a picture into a looping GIF and sends it.
//!
//! The hand pictures are VenPlugs' petpet frames, fetched the first time and kept while
//! Discord is open. The original puts the GIF in the message box for you to send;
//! Sunbird cannot, so this sends it here after asking (see the README).

mod logic;
mod making;

use std::cell::RefCell;

use image::RgbaImage;
use sunbird::plugin::{
   commands::{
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
   discord_write::{
      Upload,
      Write,
      WriteMethod,
      send_multipart,
   },
   host::{
      current_user,
      now,
      sleep,
   },
   http::{
      FetchError,
      Method,
      Request,
      fetch,
   },
   json::Value,
   log::{
      Level,
      write,
   },
   types::Place,
   ui::{
      Choice,
      choose,
      current_place,
      toast,
   },
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "askFirst",
      title = "Ask before sending",
      description = "Show a yes or no box with the GIF's size before it is sent here",
      default = true
   )]
   ask_first: bool,
}

#[derive(Default)]
struct State {
   command: Option<Command>,
   busy:    bool,
   /// The hand pictures, fetched and decoded once.
   hands:   Vec<RgbaImage>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn log(text: &str) {
   write(Level::Warn, &format!("petpet: {text}"));
}

fn fetch_error(err: &FetchError) -> String {
   match err {
      FetchError::BadUrl => "that link is not a usable web address".to_owned(),
      FetchError::Timeout => "fetching that link took too long".to_owned(),
      FetchError::TooLarge => "that picture is too big to fetch".to_owned(),
      FetchError::Network(why) => format!("could not reach that link ({why})"),
   }
}

/// Downloads `url`'s bytes.
async fn download(url: &str, what: &str) -> Result<Vec<u8>, String> {
   let reply = fetch(Request {
      method:  Method::Get,
      url:     url.to_owned(),
      headers: Vec::new(),
      body:    None,
   })
   .await
   .map_err(|err| format!("{what}: {}", fetch_error(&err)))?;
   if reply.status == 200 {
      Ok(reply.body)
   } else {
      Err(format!("{what} could not be fetched (Discord said {})", reply.status))
   }
}

/// The hand pictures, fetching and decoding them on first use.
async fn hand_frames() -> Result<Vec<RgbaImage>, String> {
   let cached = STATE.with_borrow(|state| state.hands.clone());
   if !cached.is_empty() {
      return Ok(cached);
   }
   let mut frames = Vec::with_capacity(logic::FRAMES);
   for at in 0..logic::FRAMES {
      let bytes = download(&logic::hand_url(at), "a hand picture").await?;
      frames.push(making::decode(&bytes, "a hand picture")?);
   }
   STATE.with_borrow_mut(|state| state.hands.clone_from(&frames));
   Ok(frames)
}

/// A person's avatar bytes: their server avatar when there is one and it is wanted,
/// else their normal avatar, both at 2048 pixels.
async fn avatar_bytes(user: u64, place: Place, no_server_pfp: bool) -> Result<Vec<u8>, String> {
   if !no_server_pfp
      && let Some(guild) = place.guild
      && let Ok(reply) = get(format!("/guilds/{guild}/members/{user}")).await
      && reply.status == 200
      && let Some(hash) = Value::parse(&reply.body)
         .and_then(|json| json.get("avatar"))
         .and_then(|avatar| avatar.text())
   {
      return download(&logic::guild_avatar_url(guild, user, &hash, 2048), "their server avatar").await;
   }
   let reply = get(format!("/users/{user}")).await.map_err(|err| format!("{err:?}"))?;
   if reply.status != 200 {
      return Err("Discord doesn't know that person".to_owned());
   }
   let hash = Value::parse(&reply.body)
      .and_then(|json| json.get("avatar"))
      .and_then(|avatar| avatar.text())
      .ok_or("that person has no avatar Discord will show")?;
   download(&logic::avatar_url(user, &hash, 2048), "their avatar").await
}

/// What `/petpet` was asked to pat.
#[derive(Default)]
struct Picked {
   image:          Option<Vec<u8>>,
   url:            Option<String>,
   user:           Option<u64>,
   no_server_pfp:  bool,
   delay:          Option<i64>,
   size:           Option<i64>,
}

fn picked(invocation: Invocation) -> Picked {
   let mut picked = Picked::default();
   for argument in invocation.arguments {
      match (argument.name.as_str(), argument.value) {
         (_, OptionValue::Attachment(file)) => picked.image = Some(file.bytes),
         (_, OptionValue::User(user)) => picked.user = Some(user),
         ("url", OptionValue::Text(value)) => picked.url = Some(value),
         ("delay", OptionValue::Integer(value)) => picked.delay = Some(value),
         ("resolution", OptionValue::Integer(value)) => picked.size = Some(value),
         ("no-server-pfp", OptionValue::Boolean(value)) => picked.no_server_pfp = value,
         _ => {},
      }
   }
   picked
}

fn declare() -> Result<(), String> {
   let option = |name: &str, description: &str, kind: OptionKind| CommandOption {
      name: name.to_owned(),
      description: description.to_owned(),
      kind,
      required: false,
      ..Default::default()
   };
   let options = vec![
      option("delay", "Delay between frames in milliseconds (at least 20)", OptionKind::Integer),
      option("resolution", "GIF size in pixels (16 to 512)", OptionKind::Integer),
      option("image", "Image to pat", OptionKind::Attachment),
      option("url", "Link to an image to pat", OptionKind::Text),
      option("user", "Person whose avatar to pat", OptionKind::User),
      option("no-server-pfp", "For a person, use their normal avatar instead of their server one", OptionKind::Boolean),
   ];
   let command = declare_command(
      0,
      "petpet",
      "Pat a picture, link or person's avatar into a looping GIF and send it here",
      None,
      &CommandShape::Options(options),
   )
   .map_err(|err| format!("/petpet: {err:?}"))?;
   STATE.with_borrow_mut(|state| state.command = Some(command));
   Ok(())
}

async fn confirm(question: String) -> bool {
   let options = vec![
      Choice { label: "Send".to_owned(), icon: None, danger: false },
      Choice { label: "Cancel".to_owned(), icon: None, danger: false },
   ];
   choose(Some("PetPet".to_owned()), Some(question), options).await == Some(0)
}

async fn run(invocation: Invocation, place: Place) -> Result<String, String> {
   let channel = place.channel.ok_or("open the chat to send it to first")?;
   let account = current_user();
   let options = Options::load();
   let picked = picked(invocation);
   let bytes = match (picked.image, picked.url, picked.user) {
      (Some(bytes), ..) => bytes,
      (_, Some(url), ..) => download(&url, "that picture").await?,
      (_, _, Some(user)) => avatar_bytes(user, place, picked.no_server_pfp).await?,
      _ => return Err("tell me what to pat: attach an image, give a link, or pick a person".to_owned()),
   };
   let picture = making::decode(&bytes, "that picture")?;
   let hands = hand_frames().await?;
   let mut maker = making::Maker::new(logic::size(picked.size), logic::delay_ms(picked.delay));
   for hand in &hands {
      maker.push(&picture, hand)?;
      // One frame at a time, so Sunbird is not stopped for working too long without waiting.
      sleep(1).await;
   }
   let (gif, width, height) = maker.finish()?;
   let still_here = || current_place().channel == Some(channel) && current_user() == account;
   if options.ask_first {
      if !confirm(logic::question(width, height, gif.len())).await {
         return Ok("Nothing was sent.".to_owned());
      }
      if !still_here() {
         return Ok("You left the chat, so nothing was sent.".to_owned());
      }
   }
   toast("Sending the petpet GIF...");
   let filename = "petpet.gif";
   let request = Write {
      method: WriteMethod::Post,
      path:   format!("/channels/{channel}/messages"),
      body:   Some(logic::payload(filename, now() << 22)),
   };
   let upload = Upload {
      filename: filename.to_owned(),
      content_type: "image/gif".to_owned(),
      bytes: gif,
   };
   match send_multipart(request, vec![upload]).await {
      Ok(response) if (200..300).contains(&response.status) => Ok("Sent the petpet GIF.".to_owned()),
      Ok(response) if response.status == 413 => Err("Discord said it is too big for your upload limit".to_owned()),
      Ok(response) => Err(format!("Discord refused it ({})", response.status)),
      Err(err) => Err(format!("could not send it ({})", err.name())),
   }
}

struct PetPet;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [discord_read, discord_write, http],
   enabled: false,
   warning: "/petpet sends the GIF it makes here as you, after asking. The first time, it fetches the hand pictures from github.com/VenPlugs/petpet.",
   description: "PetPet: /petpet pats a picture, link or person's avatar into a looping GIF and sends it here",
   version: "0.1.0",
   author: "Halo (from Vencord's PetPet)",
)]
impl Plugin for PetPet {
   async fn init() -> Result<(), String> {
      declare()
   }

   async fn invoked(_tag: u32, invocation: Invocation, place: Place) -> Outcome {
      if STATE.with_borrow(|state| state.busy) {
         return Outcome::Reply("Still making the last petpet; try again in a moment.".to_owned());
      }
      STATE.with_borrow_mut(|state| state.busy = true);
      let result = run(invocation, place).await;
      STATE.with_borrow_mut(|state| state.busy = false);
      match result {
         Ok(done) => toast(&done),
         Err(reason) => {
            log(&reason);
            toast(&format!("Nothing sent: {reason}"));
         },
      }
      Outcome::None
   }
}
