mod logic;

use std::cell::RefCell;

use logic::Target;
use sunbird::plugin::{
   entities::Message,
   ui::{
      Action,
      Choice as Row,
      Decorator,
      Icon,
      MessageAction,
      Piece,
      Rendered,
      add_message_action,
      decorate,
      toast,
   },
};
use sunbird_sdk::Decoration;

#[derive(Clone, Copy, sunbird_sdk::Choice)]
enum Units {
   #[choice(value = "imperial", label = "Imperial")]
   Imperial,
   #[choice(value = "metric", label = "Metric")]
   Metric,
}

#[derive(Clone, Copy, sunbird_sdk::Choice)]
enum Shown {
   #[choice(value = "message", label = "The whole message, converted")]
   Message,
   #[choice(value = "list", label = "Just the conversions")]
   List,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "myUnits",
      title = "My units",
      description = "The units you use, and want other amounts converted into",
      default = Units::Imperial
   )]
   units:    Units,
   #[setting(
      key = "shown",
      title = "Show",
      description = "What appears under the message",
      default = Shown::Message
   )]
   shown:    Shown,
   #[setting(
      key = "decimals",
      title = "Decimal places",
      description = "Digits after the point, from 0 to 6",
      default = 2.0
   )]
   decimals: f64,
   #[setting(
      key = "onlyWithUnits",
      title = "Hide when nothing converts",
      description = "Only show the menu item on messages with amounts it can convert",
      default = true
   )]
   only:     bool,
   #[setting(
      key = "color",
      title = "Text colour",
      description = "Hex colour of the converted text, like #949BA4. Leave empty for Discord's own",
      default = ""
   )]
   color:    String,
}

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {
   Convert,
   Line,
}

const ICON: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 98 98"><path d="m50 16.668v-7.4609c0-1.875-2.25-2.7891-3.543-1.457l-11.664 11.625c-0.83594 0.83203-0.83594 2.125 0 2.957l11.625 11.625c1.332 1.293 3.582 0.375 3.582-1.5v-7.457c13.793 0 25 11.207 25 25 0 3.293-0.625 6.5-1.832 9.375-0.625 1.5-0.16797 3.207 0.95703 4.332 2.125 2.125 5.707 1.375 6.832-1.4141 1.543-3.793 2.375-7.9609 2.375-12.293 0-18.418-14.914-33.332-33.332-33.332zm0 58.332c-13.793 0-25-11.207-25-25 0-3.293 0.625-6.5 1.832-9.375 0.625-1.5 0.16797-3.207-0.95703-4.332-2.125-2.125-5.707-1.375-6.832 1.4141-1.543 3.793-2.375 7.9609-2.375 12.293 0 18.418 14.914 33.332 33.332 33.332v7.4609c0 1.875 2.25 2.7891 3.543 1.457l11.625-11.625c0.83203-0.83203 0.83203-2.125 0-2.957l-11.625-11.625c-1.293-1.293-3.543-0.375-3.543 1.5z"/></svg>"#;

/// Conversions shown at once; the oldest goes first.
const MAX_SHOWN: usize = 256;

thread_local! {
   static SHOWN: RefCell<Vec<(u64, String)>> = const { RefCell::new(Vec::new()) };
   static LINE: RefCell<Option<Decorator>> = const { RefCell::new(None) };
   static ACTION: RefCell<Option<Action>> = const { RefCell::new(None) };
}

fn target(options: &Options) -> Target {
   match options.units {
      Units::Imperial => Target::Imperial,
      Units::Metric => Target::Metric,
   }
}

fn decimals(options: &Options) -> usize {
   options.decimals.clamp(0.0, 6.0).round() as usize
}

fn color(hex: &str) -> Option<u32> {
   let hex = hex.trim().trim_start_matches('#');
   (hex.len() == 6)
      .then(|| u32::from_str_radix(hex, 16).ok())
      .flatten()
      .map(|rgb| 0xFF00_0000 | rgb)
}

fn redraw(id: Option<u64>) {
   LINE.with_borrow(|line| {
      if let Some(line) = line {
         line.invalidate(id);
      }
   });
}

struct UnitConverter;

#[sunbird_sdk::plugin(
   settings: Options,
   tags: Hook,
   grants: [],
   description: "Converts metric amounts to imperial or back from the message menu",
   version: "0.1.0",
   author: "HaloCord (from Equicord's UnitConverter by sadan)",
   enabled: false,
)]
impl Plugin for UnitConverter {
   async fn init() -> Result<(), String> {
      let line = decorate(Hook::Line.into(), Decoration::MessageContent.name(), 0)
         .map_err(|err| err.name().to_owned())?;
      let action = add_message_action(Hook::Convert.into(), &MessageAction {
         row:         Row {
            label:  "Convert Units".to_owned(),
            icon:   Some(Icon::Svg(ICON.to_owned())),
            danger: false,
         },
         priority:    0,
         conditional: true,
         children:    vec![],
      })
      .map_err(|err| err.name().to_owned())?;
      LINE.set(Some(line));
      ACTION.set(Some(action));
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, _options: Options) {
      SHOWN.with_borrow_mut(Vec::clear);
      redraw(None);
   }

   fn action_visible(_tag: Hook, message: &Message) -> bool {
      let Some(content) = message.content().filter(|text| !text.trim().is_empty()) else {
         return false;
      };
      if let Some(id) = message.id()
         && SHOWN.with_borrow(|shown| shown.iter().any(|(key, _)| *key == id))
      {
         return true;
      }
      let options = Options::load();
      !options.only || !logic::find(&content, target(&options), decimals(&options)).is_empty()
   }

   async fn message_action(_tag: Hook, _child: Option<u32>, message: &Message) {
      let Some(id) = message.id() else {
         return;
      };
      // A second press takes the conversion down again.
      let was_shown = SHOWN.with_borrow_mut(|shown| {
         let before = shown.len();
         shown.retain(|(key, _)| *key != id);
         shown.len() != before
      });
      if was_shown {
         redraw(Some(id));
         return;
      }
      let content = message.content().unwrap_or_default();
      let options = Options::load();
      let found = logic::find(&content, target(&options), decimals(&options));
      if found.is_empty() {
         toast("Nothing to convert in this message");
         return;
      }
      let text = match options.shown {
         Shown::Message => logic::replaced(&content, &found),
         Shown::List => logic::listed(&found),
      };
      SHOWN.with_borrow_mut(|shown| {
         shown.push((id, text));
         if shown.len() > MAX_SHOWN {
            shown.remove(0);
         }
      });
      redraw(Some(id));
   }

   fn render(_tag: Hook, id: u64) -> Option<Rendered> {
      let text = SHOWN.with_borrow(|shown| {
         shown.iter().find(|(key, _)| *key == id).map(|(_, text)| text.clone())
      })?;
      Some(Rendered {
         pieces: vec![Piece {
            text,
            color: color(&Options::load().color),
            icons: Vec::new(),
         }],
         tint:   None,
      })
   }
}
