mod logic;

use std::{
   cell::RefCell,
   collections::{
      HashMap,
      VecDeque,
   },
};

use logic::Latency;
use sunbird::plugin::{
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::current_user,
   ui::{
      Decorator,
      Glyph,
      GlyphArt,
      Piece,
      Rendered,
      decorate,
   },
};
use sunbird_sdk::{
   Decoration,
   Event,
};

#[derive(sunbird_sdk::Settings)]
#[expect(clippy::struct_excessive_bools, reason = "each switch setting is a bool field")]
struct Options {
   #[setting(
      key = "threshold",
      title = "Latency",
      description = "Threshold in seconds for latency indicator",
      default = 2.0
   )]
   threshold: f64,
   #[setting(
      key = "detectDiscordKotlin",
      title = "Detect Discord Kotlin",
      description = "Detect old Discord Android clients",
      default = true
   )]
   detect_kotlin: bool,
   #[setting(
      key = "showMillis",
      title = "Show millis",
      description = "Show milliseconds",
      default = false
   )]
   show_millis: bool,
   #[setting(
      key = "ignoreSelf",
      title = "Ignore self",
      description = "Don't add indicator to your own messages",
      default = false
   )]
   ignore_self: bool,
   #[setting(
      key = "showBots",
      title = "Mark bots",
      description = "Also mark messages sent by bots",
      default = false
   )]
   show_bots: bool,
}

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {
   Created,
   /// Three signal bars colored by the delay.
   Icon,
   /// What the bars mean, in words.
   Words,
}

const DISCORD_EPOCH: u64 = 1_420_070_400_000;
/// Messages whose delay is kept, the oldest dropped first.
const KEPT: usize = 4096;

#[derive(Default)]
struct State {
   delays:  HashMap<u64, Latency>,
   order:   VecDeque<u64>,
   created: Option<Subscription>,
   header:  Vec<Decorator>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn sent_at(snowflake: u64) -> u64 {
   (snowflake >> 22) + DISCORD_EPOCH
}

fn digits(text: &str) -> bool {
   text.len() >= 17 && text.len() <= 20 && text.chars().all(|c| c.is_ascii_digit())
}

/// What `payload`'s message says about how it was sent, when worth a mark.
fn measured(payload: &Payload) -> Option<(u64, Latency)> {
   let options = Options::load();
   let message = payload.message()?;
   let author = message.author();
   if !options.show_bots && author.as_ref().is_some_and(|author| author.bot()) {
      return None;
   }
   if options.ignore_self && author.is_some_and(|author| Some(author.id()) == current_user()) {
      return None;
   }
   let id = message.id()?;
   let nonce = message.nonce().filter(|nonce| digits(nonce))?.parse().ok()?;
   let delta = sent_at(id).cast_signed() - sent_at(nonce).cast_signed();
   logic::latency(
      delta,
      options.threshold,
      options.detect_kotlin,
      options.show_millis,
   )
   .map(|latency| (id, latency))
}

struct MessageLatency;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [gateway],
   description: "Displays an indicator for messages that took at least a set time to send",
   version: "0.4.0",
   author: "amaanq",
   tags: Hook,
)]
impl Plugin for MessageLatency {
   async fn init() -> Result<(), String> {
      let created = subscribe(Hook::Created.into(), Event::MessageCreate.name(), Filter {
         channel: None,
         guild:   None,
         author:  None,
      })?;
      let header = [Hook::Icon, Hook::Words]
         .into_iter()
         .zip(0..)
         .map(|(hook, priority)| decorate(hook.into(), Decoration::MessageHeader.name(), priority))
         .collect::<Result<Vec<_>, _>>()?;
      STATE.with_borrow_mut(|state| {
         state.created = Some(created);
         state.header = header;
      });
      Ok(())
   }

   async fn gateway_event(_tag: Hook, payload: &Payload) {
      let Some((id, latency)) = measured(payload) else {
         return;
      };
      STATE.with_borrow_mut(|state| {
         if state.delays.insert(id, latency).is_none() {
            state.order.push_back(id);
         }
         while state.order.len() > KEPT {
            if let Some(old) = state.order.pop_front() {
               state.delays.remove(&old);
            }
         }
         for decorator in &state.header {
            decorator.invalidate(Some(id));
         }
      });
   }

   fn render(tag: Hook, id: u64) -> Option<Rendered> {
      let latency = STATE.with_borrow(|state| state.delays.get(&id).cloned())?;
      let piece = match tag {
         Hook::Icon => Piece {
            text:  String::new(),
            color: None,
            icons: vec![Glyph {
               art:   GlyphArt::Svg(latency.level.bars()),
               color: Some(latency.level.color()),
               uri:   None,
            }],
         },
         Hook::Words => Piece {
            text:  latency.words,
            color: Some(latency.level.color()),
            icons: Vec::new(),
         },
         Hook::Created => return None,
      };
      Some(Rendered {
         pieces: vec![piece],
         tint:   None,
      })
   }
}
