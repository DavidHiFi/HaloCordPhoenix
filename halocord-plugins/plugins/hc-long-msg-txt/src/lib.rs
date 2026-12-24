mod logic;

use std::{
   cell::RefCell,
   collections::VecDeque,
};

use exports::sunbird::plugin::messages_handler;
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
   discord_write::{
      Upload,
      Write,
      WriteMethod,
      send_multipart,
   },
   host::{
      defer,
      sleep,
   },
   log::{
      Level,
      write,
   },
   messages::{
      SendHook,
      hook_send,
   },
   types::Place,
   ui::{
      copy,
      insert_composer,
      toast,
   },
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(key = "fileName", title = "File name", description = "The name the text file gets, without .txt", default = "message")]
   file_name: String,
   #[setting(key = "caption", title = "Caption", description = "Text sent with the file. Empty sends the file alone", default = "")]
   caption:   String,
   #[setting(key = "nitro", title = "I have Nitro", description = "Only turn messages over 4000 characters into a file, not over 2000", default = false)]
   nitro:     bool,
   #[setting(key = "command", title = "Add /sendastxt", description = "Send any text as a file by command, even short text", default = true)]
   command:   bool,
}

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {
   Send,
   Command,
}

/// At most this many files wait to upload at once.
const MAX_JOBS: usize = 8;

struct Job {
   channel: u64,
   text:    String,
}

struct State {
   jobs:    VecDeque<Job>,
   busy:    bool,
   command: Option<Command>,
   send:    Option<SendHook>,
}

thread_local! {
   static STATE: RefCell<State> = const { RefCell::new(State {
      jobs:    VecDeque::new(),
      busy:    false,
      command: None,
      send:    None,
   }) };
}

fn offer_command(wanted: bool) {
   STATE.with_borrow_mut(|state| {
      if !wanted {
         state.command = None;
         return;
      }
      if state.command.is_some() {
         return;
      }
      let declared = declare(Hook::Command.into(), "sendastxt", "Send text as a .txt file", None, &[Parameter {
         name:        "text".to_owned(),
         description: "The text to put in the file".to_owned(),
         kind:        ParameterKind::Text,
         required:    true,
      }]);
      match declared {
         Ok(command) => state.command = Some(command),
         Err(err) => write(Level::Info, &format!("hc-long-msg-txt: no /sendastxt: {err:?}")),
      }
   });
}

fn queue(channel: u64, text: String) -> bool {
   STATE.with_borrow_mut(|state| {
      if state.jobs.len() >= MAX_JOBS {
         return false;
      }
      state.jobs.push_back(Job { channel, text });
      true
   })
}

/// Puts text that did not go out back where the user can send it again.
fn restore(text: &str) {
   if insert_composer(text).is_err() {
      copy(text);
      toast("The message that did not send is copied");
   }
}

async fn upload(job: &Job) -> Result<(), String> {
   let options = Options::load();
   let name = logic::file_name(&options.file_name);
   let request = Write {
      method: WriteMethod::Post,
      path:   format!("/channels/{}/messages", job.channel),
      body:   Some(logic::payload(&options.caption, &name)),
   };
   let file = Upload { filename: name, content_type: "text/plain; charset=utf-8".to_owned(), bytes: job.text.as_bytes().to_vec() };
   for _ in 0..3 {
      match send_multipart(request.clone(), vec![file.clone()]).await {
         Ok(response) if (200..300).contains(&response.status) => return Ok(()),
         Ok(response) if response.status == 429 => {
            let wait = logic::retry_after(&response.body).unwrap_or(1.0);
            if wait > 10.0 {
               return Err("this channel's slowmode is too long".to_owned());
            }
            #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "at most 10 seconds")]
            let ms = (wait * 1000.0 + 250.0) as u32;
            sleep(ms).await;
         },
         Ok(response) => return Err(format!("Discord said {}", response.status)),
         Err(err) => return Err(err.name().to_owned()),
      }
   }
   Err("Discord kept saying slow down".to_owned())
}

/// Uploads every waiting file, one at a time.
async fn drain() {
   if STATE.with_borrow_mut(|state| std::mem::replace(&mut state.busy, true)) {
      return;
   }
   while let Some(job) = STATE.with_borrow_mut(|state| state.jobs.pop_front()) {
      if let Err(err) = upload(&job).await {
         write(Level::Warn, &format!("hc-long-msg-txt: file not sent: {err}"));
         restore(&job.text);
         toast(&format!("Could not send the message as a file: {err}"));
      }
   }
   STATE.with_borrow_mut(|state| state.busy = false);
}

struct LongMsgTxt;

#[sunbird_sdk::plugin(
   tags: Hook,
   settings: Options,
   grants: [messages, discord_write],
   description: "Sends a message over Discord's length limit as a .txt file",
   version: "0.1.0",
   author: "HaloCord (from TestCord's LongMsgTxt by x2b)",
   enabled: false,
)]
impl Plugin for LongMsgTxt {
   async fn init() -> Result<(), String> {
      STATE.with_borrow_mut(|state| state.send = Some(hook_send(Hook::Send.into())));
      offer_command(Options::load().command);
      Ok(())
   }

   fn send(_tag: Hook, text: String, place: Place) -> messages_handler::Verdict {
      if logic::length(&text) <= logic::limit(Options::load().nitro) {
         return messages_handler::Verdict::Keep;
      }
      let Some(channel) = place.channel else {
         return messages_handler::Verdict::Keep;
      };
      if !queue(channel, text) {
         toast("Still sending earlier files. Try again in a moment");
         return messages_handler::Verdict::Keep;
      }
      defer(Hook::Send.into(), channel);
      messages_handler::Verdict::Drop
   }

   async fn deferred(_tag: Hook, _id: u64) {
      drain().await;
   }

   async fn command_with(_tag: Hook, arguments: Vec<Argument>, place: Place) -> Outcome {
      let text = arguments.into_iter().find_map(|argument| match argument.value {
         Value::Text(text) => Some(text),
         _ => None,
      });
      let (Some(text), Some(channel)) = (text.filter(|text| !text.trim().is_empty()), place.channel) else {
         return Outcome::Reply("Nothing to send here".to_owned());
      };
      if !queue(channel, text) {
         return Outcome::Reply("Still sending earlier files. Try again in a moment".to_owned());
      }
      drain().await;
      Outcome::None
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      if let OptionsKey::Command = key {
         offer_command(options.command);
      }
   }
}
