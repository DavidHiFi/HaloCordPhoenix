mod logic;

use std::cell::RefCell;

use logic::Host;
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
   host::now,
   http::{
      Method,
      Request,
      fetch,
   },
   log::{
      Level,
      write,
   },
   types::Place,
   ui::{
      Choice,
      choose,
      copy,
      current_place,
      insert_composer,
      toast,
   },
};

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum FileHost {
   #[choice(value = "catbox", label = "Catbox (kept for good, up to 200 MB)")]
   Catbox,
   #[choice(value = "litterbox", label = "Litterbox (kept for a while, up to 1 GB)")]
   Litterbox,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Keep {
   #[choice(value = "1h", label = "1 hour")]
   Hour,
   #[choice(value = "12h", label = "12 hours")]
   HalfDay,
   #[choice(value = "24h", label = "24 hours")]
   Day,
   #[choice(value = "72h", label = "72 hours")]
   ThreeDays,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "host",
      title = "File host",
      description = "Where /bigupload sends files. Anyone with the link can download them",
      default = FileHost::Catbox
   )]
   host:      FileHost,
   #[setting(
      key = "litterboxTime",
      title = "Litterbox keeps files for",
      description = "How long Litterbox keeps a file before deleting it",
      default = Keep::ThreeDays
   )]
   keep:      Keep,
   #[setting(
      key = "askFirst",
      title = "Ask before uploading",
      description = "Show a yes or no box naming the file and the host first",
      default = true
   )]
   ask_first: bool,
   #[setting(
      key = "putInBox",
      title = "Put the link in the message box",
      description = "Off, the link is copied instead",
      default = true
   )]
   put_in_box: bool,
}

thread_local! {
   static COMMAND: RefCell<Option<Command>> = const { RefCell::new(None) };
   static BUSY: RefCell<bool> = const { RefCell::new(false) };
}

fn log(text: &str) {
   write(Level::Warn, &format!("big-upload: {text}"));
}

fn host(options: &Options) -> Host {
   match options.host {
      FileHost::Catbox => Host::Catbox,
      FileHost::Litterbox => Host::Litterbox(match options.keep {
         Keep::Hour => "1h",
         Keep::HalfDay => "12h",
         Keep::Day => "24h",
         Keep::ThreeDays => "72h",
      }),
   }
}

fn declare() -> Result<(), String> {
   let options = vec![CommandOption {
      name: "file".to_owned(),
      description: "The file to upload (HaloCord reads files up to 25 MB)".to_owned(),
      kind: OptionKind::Attachment,
      required: true,
      ..Default::default()
   }];
   let command = declare_command(
      0,
      "bigupload",
      "Upload a file too big for Discord to Catbox or Litterbox, and get its link",
      None,
      &CommandShape::Options(options),
   )
   .map_err(|err| format!("/bigupload: {err:?}"))?;
   COMMAND.set(Some(command));
   Ok(())
}

async fn confirm(host: Host, filename: &str, bytes: usize) -> bool {
   let text = format!(
      "Upload {filename} ({}) to {}? Anyone with the link can download it.",
      logic::size(bytes as u64),
      host.name()
   );
   let options = vec![
      Choice {
         label: "Upload".to_owned(),
         icon: None,
         danger: false,
      },
      Choice {
         label: "Cancel".to_owned(),
         icon: None,
         danger: false,
      },
   ];
   choose(Some("Big file upload".to_owned()), Some(text), options).await == Some(0)
}

async fn upload(invocation: Invocation, place: Place) -> Result<String, String> {
   let options = Options::load();
   let host = host(&options);
   let file = invocation
      .arguments
      .into_iter()
      .find_map(|argument| match argument.value {
         OptionValue::Attachment(file) => Some(file),
         _ => None,
      })
      .ok_or("no file was picked")?;
   if file.bytes.len() as u64 > host.limit() {
      return Err(format!("{} takes files up to {}", host.name(), logic::size(host.limit())));
   }
   if options.ask_first && !confirm(host, &file.filename, file.bytes.len()).await {
      return Ok("Nothing was uploaded.".to_owned());
   }
   toast(&format!("Uploading {} to {}...", file.filename, host.name()));
   let (boundary, body) = logic::form(host, &file.filename, &file.content_type, &file.bytes, now());
   let request = Request {
      method:  Method::Post,
      url:     host.url().to_owned(),
      headers: vec![("Content-Type".to_owned(), format!("multipart/form-data; boundary={boundary}"))],
      body:    Some(body),
   };
   let response = fetch(request).await.map_err(|err| match err {
      sunbird::plugin::http::FetchError::Timeout => format!("{} took too long (HaloCord waits 15 s)", host.name()),
      other => format!("the upload failed ({other:?})"),
   })?;
   let link = logic::link(host, response.status, &response.body)?;
   // Only into the chat it was asked from: a link typed into another chat could end up sent there.
   let same_chat = place.channel.is_some() && current_place().channel == place.channel;
   if options.put_in_box && same_chat && insert_composer(&format!("{link} ")).is_ok() {
      Ok(format!("{} is on {}; its link is in your message box.", file.filename, host.name()))
   } else {
      copy(&link);
      Ok(format!("{} is on {}; its link is copied.", file.filename, host.name()))
   }
}

struct BigUpload;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [http],
   enabled: false,
   warning: "/bigupload sends the file you pick to Catbox or Litterbox, where anyone with the link can download it",
   description: "Big file upload: /bigupload puts a file too big for Discord on Catbox or Litterbox and gives you its link",
   version: "0.2.1",
   author: "Halo",
)]
impl Plugin for BigUpload {
   async fn init() -> Result<(), String> {
      declare()
   }

   async fn invoked(_tag: u32, invocation: Invocation, place: Place) -> Outcome {
      if BUSY.replace(true) {
         return Outcome::Reply("Still uploading the last file; try again when it's done.".to_owned());
      }
      let result = upload(invocation, place).await;
      BUSY.set(false);
      match result {
         Ok(done) => {
            toast(&done);
            Outcome::None
         },
         // A toast, since Sunbird stops waiting for a command's answer after 10 s.
         Err(reason) => {
            log(&reason);
            toast(&format!("Couldn't upload the file: {reason}"));
            Outcome::None
         },
      }
   }
}
