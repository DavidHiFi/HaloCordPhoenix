mod logic;

use std::cell::RefCell;

use sunbird::plugin::{
   host::local_offset,
   ui::{
      Decorator,
      Piece,
      Rendered,
      decorate,
   },
};
use sunbird_sdk::Decoration;

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Clock {
   #[choice(value = "HH:mm:ss", label = "15:34:21 (24 hour)")]
   TwentyFour,
   #[choice(value = "h:mm:ss A", label = "3:34:21 PM (12 hour)")]
   Twelve,
   #[choice(value = "discord", label = "Discord's own, with the date on hover")]
   Discord,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "format",
      title = "Time format",
      description = "How the time with seconds is written. Discord's own follows your language and clock settings",
      default = Clock::TwentyFour
   )]
   clock: Clock,
   #[setting(
      key = "label",
      title = "Label",
      description = "Text before the time. Leave empty for none",
      default = "Sent"
   )]
   label: String,
   #[setting(
      key = "color",
      title = "Text colour",
      description = "Hex colour of the line, like #949BA4. Leave empty for Discord's own",
      default = ""
   )]
   color: String,
}

const LINE: u32 = 0;

thread_local! {
   static DECORATOR: RefCell<Option<Decorator>> = const { RefCell::new(None) };
}

fn color(hex: &str) -> Option<u32> {
   let hex = hex.trim().trim_start_matches('#');
   (hex.len() == 6)
      .then(|| u32::from_str_radix(hex, 16).ok())
      .flatten()
      .map(|rgb| 0xFF00_0000 | rgb)
}

/// Draws the line where the chosen format needs it: Discord markup or plain text.
fn place(clock: Clock) {
   let wanted = match clock {
      Clock::Discord => Decoration::MessageContentMarkup,
      _ => Decoration::MessageContent,
   };
   DECORATOR.set(None);
   match decorate(LINE, wanted.name(), -10) {
      Ok(decorator) => DECORATOR.set(Some(decorator)),
      Err(err) => sunbird::plugin::ui::toast(&format!("Realtime Timestamps: {}", err.name())),
   }
}

struct RealtimeTimestamps;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [],
   description: "Shows the exact second each message was sent, under the message",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for RealtimeTimestamps {
   async fn init() -> Result<(), String> {
      place(Options::load().clock);
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      if key == OptionsKey::Clock {
         place(options.clock);
      } else {
         DECORATOR.with_borrow(|decorator| {
            if let Some(decorator) = decorator {
               decorator.invalidate(None);
            }
         });
      }
   }

   fn render(_tag: u32, id: u64) -> Option<Rendered> {
      let options = Options::load();
      let ms = logic::sent_ms(id);
      let time = match options.clock {
         Clock::Discord => logic::markup(ms, 'T'),
         clock => {
            let offset = local_offset(ms).unwrap_or(0) / 60;
            logic::clock(ms, offset, clock == Clock::Twelve)
         },
      };
      Some(Rendered {
         pieces: vec![Piece {
            text:  logic::line(&options.label, &time),
            color: color(&options.color),
            icons: Vec::new(),
         }],
         tint:   None,
      })
   }
}
