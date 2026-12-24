mod logic;

use std::cell::RefCell;

use sunbird::plugin::{
   entities::Message,
   types::Icon,
   ui::{
      Action,
      Choice,
      MessageAction,
      add_message_action,
      open_url,
      toast,
   },
};

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Engine {
   #[choice(value = "off", label = "Off: show every engine")]
   Off,
   #[choice(value = "custom", label = "My own engine")]
   Custom,
   #[choice(value = "Google", label = "Google")]
   Google,
   #[choice(value = "DuckDuckGo", label = "DuckDuckGo")]
   DuckDuckGo,
   #[choice(value = "Brave", label = "Brave")]
   Brave,
   #[choice(value = "Bing", label = "Bing")]
   Bing,
   #[choice(value = "Yahoo", label = "Yahoo")]
   Yahoo,
   #[choice(value = "Yandex", label = "Yandex")]
   Yandex,
   #[choice(value = "GitHub", label = "GitHub")]
   GitHub,
   #[choice(value = "Reddit", label = "Reddit")]
   Reddit,
   #[choice(value = "Wikipedia", label = "Wikipedia")]
   Wikipedia,
   #[choice(value = "Startpage", label = "Startpage")]
   Startpage,
   #[choice(value = "Kagi", label = "Kagi")]
   Kagi,
}

impl Engine {
   const fn name(self) -> &'static str {
      match self {
         Self::Off => "off",
         Self::Custom => "custom",
         Self::Google => "Google",
         Self::DuckDuckGo => "DuckDuckGo",
         Self::Brave => "Brave",
         Self::Bing => "Bing",
         Self::Yahoo => "Yahoo",
         Self::Yandex => "Yandex",
         Self::GitHub => "GitHub",
         Self::Reddit => "Reddit",
         Self::Wikipedia => "Wikipedia",
         Self::Startpage => "Startpage",
         Self::Kagi => "Kagi",
      }
   }
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "replacementEngine",
      title = "Only one engine",
      description = "Show a single row that searches with this engine instead of a list of all of them",
      default = Engine::Off
   )]
   engine:      Engine,
   #[setting(key = "customEngineName", title = "Your engine's name", description = "Adds your own engine to the list, for example Ecosia", default = "")]
   custom_name: String,
   #[setting(
      key = "customEngineURL",
      title = "Your engine's link",
      description = "The search link the text goes after, for example https://www.ecosia.org/search?q=",
      default = ""
   )]
   custom_url:  String,
   #[setting(
      key = "cleanText",
      title = "Tidy the text first",
      description = "Leave out mentions and formatting marks and use custom emoji names, so the search is just the words",
      default = true
   )]
   clean:       bool,
   #[setting(key = "label", title = "Menu row name", description = "What the row on the message menu says when it lists every engine", default = "Search Text")]
   label:       String,
}

/// A magnifying glass.
const GLASS: &str = "M9.5,3A6.5,6.5 0 0,1 16,9.5C16,11.11 15.41,12.59 14.44,13.73L14.71,14H15.5L20.5,19L19,20.5L14,15.5V14.71L13.73,14.44C12.59,15.41 11.11,16 9.5,16A6.5,6.5 0 0,1 3,9.5A6.5,6.5 0 0,1 9.5,3M9.5,5C7,5 5,7 5,9.5C5,12 7,14 9.5,14C12,14 14,12 14,9.5C14,7 12,5 9.5,5Z";

#[derive(Default)]
struct State {
   action:  Option<Action>,
   /// The engines in the order the row shows them.
   engines: Vec<(String, String)>,
   /// The one engine to use when the row has no list.
   single:  Option<usize>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn icon() -> Option<Icon> {
   Some(Icon::Svg(format!(r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="#000" d="{GLASS}"/></svg>"##)))
}

fn add_row() -> Result<(), String> {
   let options = Options::load();
   let engines = logic::engines(&options.custom_name, &options.custom_url);
   let single = logic::replacement(options.engine.name(), &options.custom_name, &engines);
   STATE.with_borrow_mut(|state| state.action = None);
   let (label, children) = match single {
      Some(index) => (format!("Search with {}", engines[index].0), Vec::new()),
      None => {
         let label = options.label.trim();
         let children = engines.iter().map(|(name, _)| Choice { label: name.clone(), icon: None, danger: false }).collect();
         (if label.is_empty() { "Search Text".to_owned() } else { label.to_owned() }, children)
      },
   };
   let action = add_message_action(0, &MessageAction {
      row: Choice { label, icon: icon(), danger: false },
      priority: 0,
      conditional: true,
      children,
   })
   .map_err(|err| err.name().to_owned())?;
   STATE.set(State { action: Some(action), engines, single });
   Ok(())
}

struct ReplaceGoogleSearch;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [],
   description: "A message menu row that searches the message's text with the engine you pick",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for ReplaceGoogleSearch {
   async fn init() -> Result<(), String> {
      add_row()
   }

   async fn setting_changed(key: OptionsKey, _settings: Options) {
      if !matches!(key, OptionsKey::Clean)
         && let Err(err) = add_row()
      {
         toast(&format!("Replace Google Search: {err}"));
      }
   }

   fn action_visible(_tag: u32, message: &Message) -> bool {
      message.content().is_some_and(|content| !content.trim().is_empty())
   }

   async fn message_action(_tag: u32, child: Option<u32>, message: &Message) {
      let Some(content) = message.content() else {
         return;
      };
      let text = if Options::load().clean { logic::clean(&content) } else { content.trim().to_owned() };
      if text.is_empty() {
         toast("Replace Google Search: this message has no words to search");
         return;
      }
      let engine = STATE.with_borrow(|state| {
         let index = child.map(|child| child as usize).or(state.single)?;
         state.engines.get(index).map(|(_, url)| url.clone())
      });
      let Some(engine) = engine else {
         toast("Replace Google Search: pick an engine from the list");
         return;
      };
      if let Err(err) = open_url(&logic::link(&engine, &text)) {
         toast(&format!("Replace Google Search: could not open the browser ({})", err.name()));
      }
   }
}
