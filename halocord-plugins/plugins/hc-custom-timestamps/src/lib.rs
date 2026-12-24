mod logic;

use std::cell::RefCell;

use sunbird::plugin::{
   host::{
      local_offset,
      now,
   },
   ui::{
      Decorator,
      Piece,
      Rendered,
      decorate,
   },
};
use sunbird_sdk::Decoration;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "format",
      title = "Message time format",
      description = "How the time under each message is written, in moment format like HH:mm:ss or [Today at] HH:mm:ss. [calendar] picks a format by the day, [relative] writes things like 4 hours ago. HaloCord shows this under the message, so hover times stay Discord's own",
      default = "[calendar]"
   )]
   format:      String,
   #[setting(
      key = "sameDayFormat",
      title = "Today's format",
      description = "The [calendar] format for today",
      default = "[Today at] HH:mm:ss"
   )]
   same_day:    String,
   #[setting(
      key = "lastDayFormat",
      title = "Yesterday's format",
      description = "The [calendar] format for yesterday",
      default = "[Yesterday at] HH:mm:ss"
   )]
   last_day:    String,
   #[setting(
      key = "lastWeekFormat",
      title = "This week's format",
      description = "The [calendar] format for within the last week",
      default = "ddd DD.MM.YYYY HH:mm:ss"
   )]
   last_week:   String,
   #[setting(
      key = "sameElseFormat",
      title = "Older format",
      description = "The [calendar] format for anything older",
      default = "ddd DD.MM.YYYY HH:mm:ss"
   )]
   same_else:   String,
}

const LINE: u32 = 0;

thread_local! {
   static DECORATOR: RefCell<Option<Decorator>> = const { RefCell::new(None) };
}

struct CustomTimestamps;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [],
   description: "Writes the time on messages in a format you choose, under each one",
   version: "0.1.2",
   author: "DavidHiFi (from Equicord's CustomTimestamps)",
   enabled: false,
)]
impl Plugin for CustomTimestamps {
   async fn init() -> Result<(), String> {
      match decorate(LINE, Decoration::MessageContent.name(), -10) {
         Ok(decorator) => DECORATOR.set(Some(decorator)),
         Err(err) => sunbird::plugin::ui::toast(&format!("Custom Timestamps: {}", err.name())),
      }
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, _options: Options) {
      DECORATOR.with_borrow(|decorator| {
         if let Some(decorator) = decorator {
            decorator.invalidate(None);
         }
      });
   }

   fn render(_tag: u32, id: u64) -> Option<Rendered> {
      let options = Options::load();
      let ms = logic::sent_ms(id);
      let offset = local_offset(ms).unwrap_or(0) / 60;
      let cal = logic::Calendar {
         same_day:  &options.same_day,
         last_day:  &options.last_day,
         last_week: &options.last_week,
         same_else: &options.same_else,
      };
      let text = logic::render(ms, now(), offset, &options.format, &cal);
      (!text.trim().is_empty()).then(|| Rendered {
         pieces: vec![Piece { text, color: None, icons: Vec::new() }],
         tint:   None,
      })
   }
}
