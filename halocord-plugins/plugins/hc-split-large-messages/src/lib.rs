mod logic;

use std::{
   cell::RefCell,
   collections::VecDeque,
};

use exports::sunbird::plugin::messages_handler;
use logic::Mode;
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
      Write,
      WriteMethod,
      send as send_request,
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

#[derive(Clone, Copy, sunbird_sdk::Choice)]
enum SplitMode {
   #[choice(value = "newlines", label = "Newlines")]
   Newlines,
   #[choice(value = "spaces", label = "Spaces")]
   Spaces,
   #[choice(value = "characters", label = "Strict character limit")]
   Characters,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "sendDelay",
      title = "Gap between parts",
      description = "Seconds to wait between each part, from 0.5 to 10",
      default = 1.0
   )]
   send_delay:        f64,
   #[setting(
      key = "splitMode",
      title = "Cut at",
      description = "Where a long message is cut",
      default = SplitMode::Newlines
   )]
   split_mode:        SplitMode,
   #[setting(
      key = "splitInSlowmode",
      title = "Split in slowmode",
      description = "Keep sending parts in a slowmode channel, waiting out its timer",
      default = false
   )]
   split_in_slowmode: bool,
   #[setting(
      key = "slowmodeMax",
      title = "Longest slowmode",
      description = "Seconds of slowmode to wait out between parts, from 1 to 30",
      default = 5.0
   )]
   slowmode_max:      f64,
   #[setting(
      key = "nitro",
      title = "I have Nitro",
      description = "Cut at 4000 characters instead of 2000",
      default = false
   )]
   nitro:             bool,
   #[setting(
      key = "command",
      title = "Add /split",
      description = "A command that sends any long text in parts, for when the message box refuses it",
      default = true
   )]
   command:           bool,
}

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {
   Send,
   Command,
}

/// A long message waiting to go out in parts.
struct Job {
   channel: u64,
   chunks:  Vec<String>,
}

/// At most this many long messages wait at once.
const MAX_JOBS: usize = 8;
const SLOWMODE_BUFFER_MS: f64 = 250.0;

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

fn limit(options: &Options) -> usize {
   if options.nitro { 4000 } else { 2000 }
}

fn mode(options: &Options) -> Mode {
   match options.split_mode {
      SplitMode::Newlines => Mode::Newlines,
      SplitMode::Spaces => Mode::Spaces,
      SplitMode::Characters => Mode::Characters,
   }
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
      let declared = declare(
         Hook::Command.into(),
         "split",
         "Send long text in parts that fit Discord's limit",
         None,
         &[Parameter {
            name:        "text".to_owned(),
            description: "The text to send".to_owned(),
            kind:        ParameterKind::Text,
            required:    true,
         }],
      );
      match declared {
         Ok(command) => state.command = Some(command),
         Err(err) => write(Level::Info, &format!("no /split: {err:?}")),
      }
   });
}

/// Queues `text` for `channel`. False when too many messages are already waiting.
fn queue(channel: u64, text: &str) -> bool {
   let options = Options::load();
   let chunks = logic::split(text, limit(&options), mode(&options));
   STATE.with_borrow_mut(|state| {
      if state.jobs.len() >= MAX_JOBS {
         return false;
      }
      state.jobs.push_back(Job { channel, chunks });
      true
   })
}

/// Puts the parts that did not go out back where the user can send them again.
fn restore(unsent: &[String]) {
   let text = unsent.concat();
   if text.is_empty() {
      return;
   }
   if insert_composer(&text).is_err() {
      copy(&text);
      toast("The parts that did not send are copied");
   }
}

/// Sends one part, waiting out a short rate limit. False when it could not go out.
async fn send_part(channel: u64, chunk: &str, options: &Options) -> bool {
   let request = Write {
      method: WriteMethod::Post,
      path:   format!("/channels/{channel}/messages"),
      body:   Some(logic::message_body(chunk)),
   };
   for _ in 0..3 {
      match send_request(request.clone()).await {
         Ok(response) if (200..300).contains(&response.status) => return true,
         Ok(response) if response.status == 429 => {
            let wait = logic::retry_after(&response.body).unwrap_or(1.0);
            let allowed = if options.split_in_slowmode {
               options.slowmode_max.clamp(1.0, 30.0)
            } else {
               2.0
            };
            if wait > allowed {
               toast("Stopped splitting: this channel's slowmode is too long");
               return false;
            }
            sleep((wait * 1000.0 + SLOWMODE_BUFFER_MS) as u32).await;
         },
         Ok(response) => {
            write(Level::Warn, &format!("part refused: {}", response.status));
            return false;
         },
         Err(err) => {
            write(Level::Warn, &format!("part not sent: {}", err.name()));
            return false;
         },
      }
   }
   false
}

/// Sends every waiting message, one at a time.
async fn drain() {
   if STATE.with_borrow_mut(|state| std::mem::replace(&mut state.busy, true)) {
      return;
   }
   while let Some(job) = STATE.with_borrow_mut(|state| state.jobs.pop_front()) {
      let options = Options::load();
      let gap = (options.send_delay.clamp(0.5, 10.0) * 1000.0) as u32;
      let total = job.chunks.len();
      let mut sent = 0;
      for (index, chunk) in job.chunks.iter().enumerate() {
         if !send_part(job.channel, chunk, &options).await {
            break;
         }
         sent += 1;
         if index + 1 < total {
            sleep(gap).await;
         }
      }
      if sent < total {
         restore(&job.chunks[sent..]);
         toast(&format!("Only {sent} of {total} message parts were sent"));
      }
   }
   STATE.with_borrow_mut(|state| state.busy = false);
}

struct SplitLargeMessages;

#[sunbird_sdk::plugin(
   tags: Hook,
   settings: Options,
   grants: [messages, discord_write],
   description: "Sends messages over Discord's length limit as several messages",
   version: "0.1.1",
   author: "HaloCord (from Equicord's SplitLargeMessages by Reycko and justjxke)",
   enabled: false,
)]
impl Plugin for SplitLargeMessages {
   async fn init() -> Result<(), String> {
      STATE.with_borrow_mut(|state| state.send = Some(hook_send(Hook::Send.into())));
      offer_command(Options::load().command);
      Ok(())
   }

   fn send(_tag: Hook, text: String, place: Place) -> messages_handler::Verdict {
      let options = Options::load();
      if logic::length(&text) <= limit(&options) {
         return messages_handler::Verdict::Keep;
      }
      let Some(channel) = place.channel else {
         return messages_handler::Verdict::Keep;
      };
      if !queue(channel, &text) {
         toast("Still sending earlier long messages. Try again in a moment");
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
      let (Some(text), Some(channel)) = (text, place.channel) else {
         return Outcome::Reply("Nothing to send here".to_owned());
      };
      if !queue(channel, &text) {
         return Outcome::Reply("Still sending earlier long messages. Try again in a moment".to_owned());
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
