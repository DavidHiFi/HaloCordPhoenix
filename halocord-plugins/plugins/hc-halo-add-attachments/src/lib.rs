mod logic;

use std::cell::RefCell;

use logic::{
   Picked,
   Sent,
   Uploaded,
};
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
      pick_files,
   },
   discord::get,
   entities::Message,
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   host::current_user,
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
   types::Place,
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

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "askFirst",
      title = "Ask before adding",
      description = "Show a yes or no box naming the message and the files before they are added",
      default = true
   )]
   ask_first: bool,
   #[setting(
      key = "messageAction",
      title = "Add Attachments on your messages",
      description = "An Add Attachments row on your own messages' right-click menu that opens a \
                     file picker, as the original's message button did",
      default = true
   )]
   message_action: bool,
}

/// The message menu row's tag.
const ROW: u32 = 1;

thread_local! {
   static COMMAND: RefCell<Option<Command>> = const { RefCell::new(None) };
   static BUSY: RefCell<bool> = const { RefCell::new(false) };
   static MENU: RefCell<Option<Action>> = const { RefCell::new(None) };
}

fn log(text: &str) {
   write(Level::Warn, &format!("add-attachments: {text}"));
}

fn declare() -> Result<(), String> {
   // One file per run: Sunbird's desktop opens a picker for every file option, required or not,
   // and cancelling one cancels the command.
   let options = vec![
      CommandOption {
         name: "file".to_owned(),
         description: "The file to add to your message".to_owned(),
         kind: OptionKind::Attachment,
         required: true,
         ..Default::default()
      },
      CommandOption {
         name: "message".to_owned(),
         description: "A link to your message, or its ID. Left out: your last message here"
            .to_owned(),
         kind: OptionKind::Text,
         required: false,
         ..Default::default()
      },
   ];
   let command = declare_command(
      0,
      "addfiles",
      "Add a file to a message you already sent; run it again for more",
      None,
      &CommandShape::Options(options),
   )
   .map_err(|err| format!("/addfiles: {err:?}"))?;
   COMMAND.set(Some(command));
   Ok(())
}

fn place_row(on: bool) {
   MENU.set(None);
   if !on {
      return;
   }
   let row = MessageAction {
      row:         Choice { label: logic::ROW_LABEL.to_owned(), icon: None, danger: false },
      priority:    0,
      conditional: true,
      children:    Vec::new(),
   };
   match add_message_action(ROW, &row) {
      Ok(action) => MENU.set(Some(action)),
      Err(err) => log(&format!("no message menu row: {}", err.name())),
   }
}

fn sent_from(json: &Value) -> Option<Sent> {
   let id = json.get("id")?.unsigned()?;
   let author = json.get("author")?.get("id")?.unsigned()?;
   let content = json.get("content").and_then(|content| content.text()).unwrap_or_default();
   let attachments = json
      .get("attachments")
      .map(|list| list.items())
      .unwrap_or_default()
      .iter()
      .filter_map(|file| file.get("id").and_then(|id| id.unsigned()))
      .collect();
   Some(Sent {
      id,
      author,
      content,
      attachments,
   })
}

async fn read_list(path: String) -> Result<Vec<Sent>, String> {
   let response = get(path).await.map_err(|err| err.name().to_owned())?;
   if response.status != 200 {
      return Err(format!("Discord answered {} reading the messages", response.status));
   }
   let list = Value::parse(&response.body).ok_or("Discord's answer wasn't JSON")?;
   Ok(list.items().iter().filter_map(sent_from).collect())
}

/// The message to add to: the one named, or this account's newest in the open channel.
async fn find(channel: u64, wanted: Option<u64>, me: u64) -> Result<Sent, String> {
   match wanted {
      Some(id) => {
         let list = read_list(format!("/channels/{channel}/messages?around={id}&limit=5")).await?;
         list.into_iter().find(|message| message.id == id).ok_or_else(|| {
            "that message isn't in this channel, or Discord didn't return it".to_owned()
         })
      },
      None => {
         let list = read_list(format!("/channels/{channel}/messages?limit=50")).await?;
         logic::last_own(&list, me)
            .cloned()
            .ok_or_else(|| "none of the last 50 messages here is yours".to_owned())
      },
   }
}

async fn discard(uploaded: &[Uploaded]) {
   for file in uploaded {
      let path = logic::discard_path(&file.uploaded_filename);
      let request = Write {
         method: WriteMethod::Delete,
         path,
         body: None,
      };
      if let Err(err) = send(request).await {
         log(&format!("couldn't throw away an unused upload: {}", err.name()));
      }
   }
}

/// Uploads `files` as a send would, and gives back what Discord stored them as.
async fn upload(channel: u64, files: &[(Picked, Vec<u8>)]) -> Result<Vec<Uploaded>, String> {
   let picked: Vec<Picked> = files.iter().map(|(picked, _)| picked.clone()).collect();
   let request = Write {
      method: WriteMethod::Post,
      path:   format!("/channels/{channel}/attachments"),
      body:   Some(logic::upload_request(&picked)),
   };
   let response = send(request).await.map_err(|err| err.name().to_owned())?;
   let answer = Value::parse(&response.body);
   if !(200..300).contains(&response.status) {
      let reason = answer
         .as_ref()
         .and_then(|json| json.get("message"))
         .and_then(|message| message.text())
         .unwrap_or_default();
      return Err(format!("Discord refused the upload ({} {reason})", response.status));
   }
   let targets = answer
      .and_then(|json| json.get("attachments"))
      .map(|list| list.items())
      .unwrap_or_default();
   if targets.len() != files.len() {
      return Err("Discord's upload answer didn't match the files".to_owned());
   }
   let mut uploaded = Vec::new();
   for ((picked, bytes), target) in files.iter().zip(targets) {
      let (Some(url), Some(stored)) = (
         target.get("upload_url").and_then(|url| url.text()),
         target.get("upload_filename").and_then(|name| name.text()),
      ) else {
         discard(&uploaded).await;
         return Err("Discord's upload answer had no address".to_owned());
      };
      // The upload address is signed, so it takes no login.
      let put = Request {
         method:  Method::Put,
         url,
         headers: Vec::new(),
         body:    Some(bytes.clone()),
      };
      let stored_ok = matches!(fetch(put).await, Ok(response) if (200..300).contains(&response.status));
      uploaded.push(Uploaded {
         filename:          picked.filename.clone(),
         uploaded_filename: stored,
      });
      if !stored_ok {
         discard(&uploaded).await;
         return Err(format!("{} didn't upload", picked.filename));
      }
   }
   Ok(uploaded)
}

async fn confirm(message: &Sent, files: &[Picked]) -> bool {
   if !Options::load().ask_first {
      return true;
   }
   let options = vec![
      Choice {
         label:  "Add files".to_owned(),
         icon:   None,
         danger: false,
      },
      Choice {
         label:  "Cancel".to_owned(),
         icon:   None,
         danger: false,
      },
   ];
   let body = logic::summary(message, files);
   choose(Some("Add files to your message?".to_owned()), Some(body), options).await == Some(0)
}

async fn add(invocation: Invocation, place: Place) -> Result<String, String> {
   let me = current_user().ok_or("not signed in yet")?;
   let mut files: Vec<(Picked, Vec<u8>)> = Vec::new();
   let mut wanted = None;
   for argument in invocation.arguments {
      match argument.value {
         OptionValue::Attachment(file) => files.push((
            Picked {
               filename: file.filename,
               size:     file.bytes.len(),
            },
            file.bytes,
         )),
         OptionValue::Text(text) if argument.name == "message" && !text.trim().is_empty() => {
            wanted = Some(logic::target(&text).ok_or("that isn't a message link or ID")?);
         },
         _ => {},
      }
   }
   let channel = wanted
      .and_then(|target| target.channel)
      .or(place.channel)
      .ok_or("open the channel the message is in")?;
   add_to(channel, wanted.map(|target| target.message), files, me).await
}

/// Adds `files` to message `wanted` in `channel` (else this account's newest there).
async fn add_to(channel: u64, wanted: Option<u64>, files: Vec<(Picked, Vec<u8>)>, me: u64) -> Result<String, String> {
   let message = find(channel, wanted, me).await?;
   if let Some(reason) = logic::refusal(&message, me, files.len()) {
      return Err(reason);
   }
   let picked: Vec<Picked> = files.iter().map(|(picked, _)| picked.clone()).collect();
   if !confirm(&message, &picked).await {
      return Ok("Nothing was added.".to_owned());
   }
   toast("Uploading, this can take a while...");
   let uploaded = upload(channel, &files).await?;
   // Read the message again, so files added meanwhile from another device are kept too.
   let now = match find(channel, Some(message.id), me).await {
      Ok(now) => now,
      Err(reason) => {
         discard(&uploaded).await;
         return Err(reason);
      },
   };
   if let Some(reason) = logic::refusal(&now, me, uploaded.len()) {
      discard(&uploaded).await;
      return Err(reason);
   }
   let edit = Write {
      method: WriteMethod::Patch,
      path:   format!("/channels/{channel}/messages/{}", now.id),
      body:   Some(logic::edit_body(&now.attachments, &uploaded)),
   };
   match send(edit).await {
      Ok(response) if (200..300).contains(&response.status) => {
         let count = uploaded.len();
         Ok(format!("{} added successfully!", if count == 1 { "Attachment" } else { "Attachments" }))
      },
      Ok(response) => {
         discard(&uploaded).await;
         Err(format!("Discord refused the edit ({})", response.status))
      },
      Err(err) => {
         discard(&uploaded).await;
         Err(err.name().to_owned())
      },
   }
}

/// What to tell the user about a finished or failed run.
fn say(result: Result<String, String>) -> String {
   match result {
      Ok(done) => done,
      Err(reason) => {
         log(&reason);
         // A full sentence (the original's words) shows as it is.
         if reason.ends_with('.') { reason } else { format!("Couldn't add the files: {reason}") }
      },
   }
}

/// The message menu row: pick files in a file picker, then add them to message `id`.
async fn add_picked(channel: Option<u64>, id: u64) -> Result<String, String> {
   let me = current_user().ok_or("not signed in yet")?;
   let channel = channel.or(current_place().channel).ok_or("open the channel the message is in")?;
   // Older loaders open no picker on Windows and answer none, as a cancel does.
   let Some(picked) = pick_files().await.filter(|files| !files.is_empty()) else {
      return Ok(logic::NOTHING_PICKED.to_owned());
   };
   let files = picked
      .into_iter()
      .map(|file| (Picked { filename: file.filename, size: file.bytes.len() }, file.bytes))
      .collect();
   add_to(channel, Some(id), files, me).await
}

struct AddAttachments;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [discord_write, http],
   enabled: false,
   warning: "Edits your own messages to add files, after asking",
   description: "Add files to a message you already sent, from its right-click menu or /addfiles, keeping the ones on it",
   version: "0.2.0",
   author: "Halo",
)]
impl Plugin for AddAttachments {
   async fn init() -> Result<(), String> {
      place_row(Options::load().message_action);
      declare()
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      if matches!(key, OptionsKey::MessageAction) {
         place_row(settings.message_action);
      }
   }

   fn action_visible(tag: u32, message: &Message) -> bool {
      // A message with no known author keeps the row, and a press on someone else's message
      // says why it can't.
      tag == ROW
         && Options::load().message_action
         && logic::row_shows(message.author().and_then(|author| author.id()), current_user())
   }

   async fn message_action(tag: u32, _child: Option<u32>, message: &Message) {
      let Some(id) = message.id() else {
         return;
      };
      if tag != ROW {
         return;
      }
      if BUSY.replace(true) {
         toast("Still adding the last files; try again in a moment.");
         return;
      }
      let said = say(add_picked(message.channel(), id).await);
      BUSY.set(false);
      toast(&said);
   }

   async fn invoked(_tag: u32, invocation: Invocation, place: Place) -> Outcome {
      if BUSY.replace(true) {
         return Outcome::Reply("Still adding the last files; try again in a moment.".to_owned());
      }
      let result = add(invocation, place).await;
      BUSY.set(false);
      Outcome::Reply(say(result))
   }
}
