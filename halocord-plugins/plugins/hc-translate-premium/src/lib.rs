mod logic;

use std::cell::RefCell;

use sunbird::plugin::{
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::current_user,
   http::{
      Method,
      Request,
      fetch,
   },
   json::Value as Json,
   storage,
   ui::{
      Action,
      Choice,
      Decorator,
      MenuAction,
      MenuTarget,
      Piece,
      Rendered,
      add_menu_action,
      decorate,
      toast,
   },
};
use sunbird_sdk::{
   Decoration,
   Event,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "targetLanguage",
      title = "Translate into",
      description = "Language code to translate into, like en, de or pt-BR",
      default = "en"
   )]
   target:  String,
   #[setting(
      key = "skipLanguage",
      title = "Leave alone",
      description = "Messages already in this language are not translated",
      default = "en"
   )]
   skip:    String,
   #[setting(
      key = "trackedUsers",
      title = "Also translate these people",
      description = "User IDs separated by commas, added to the people picked from the menu",
      default = ""
   )]
   tracked: String,
   #[setting(
      key = "toast",
      title = "Say when the list changes",
      description = "Show a short note when someone is added or taken off",
      default = true
   )]
   toast:   bool,
}

const MAX_NOTES: usize = 512;
const TRACKED_KEY: &str = "tracked";

#[derive(Default)]
struct State {
   _row:      Option<Action>,
   _events:   Vec<Subscription>,
   decorator: Option<Decorator>,
   notes:     Vec<(u64, String)>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

/// The people added from the menu, kept as one JSON string of comma-separated IDs.
fn menu_list() -> String {
   storage::get(TRACKED_KEY)
      .and_then(|json| Json::parse(&json))
      .and_then(|value| value.text())
      .unwrap_or_default()
}

fn is_tracked(id: u64, options: &Options) -> bool {
   logic::tracked(&menu_list()).contains(&id) || logic::tracked(&options.tracked).contains(&id)
}

fn show_under(id: u64, text: String) {
   STATE.with_borrow_mut(|state| {
      state.notes.retain(|(key, _)| *key != id);
      state.notes.push((id, text));
      if state.notes.len() > MAX_NOTES {
         state.notes.remove(0);
      }
      if let Some(decorator) = &state.decorator {
         decorator.invalidate(Some(id));
      }
   });
}

/// The translation and the language Google detected.
async fn google(text: &str, target: &str) -> Result<(String, String), String> {
   let request = Request {
      method:  Method::Get,
      url:     logic::google_url(target, text),
      headers: Vec::new(),
      body:    None,
   };
   let response = fetch(request).await.map_err(|err| format!("{err:?}"))?;
   if response.status != 200 {
      return Err(format!("Google answered {}", response.status));
   }
   let json = Json::parse(&String::from_utf8_lossy(&response.body)).ok_or("no JSON answer")?;
   let parts = json.items();
   let translated: String = parts
      .first()
      .map(Json::items)
      .unwrap_or_default()
      .iter()
      .filter_map(|piece| piece.items().first()?.text())
      .collect();
   let from = parts.get(2).and_then(Json::text).unwrap_or_default();
   Ok((translated, from))
}

async fn translate(id: u64, content: &str) {
   let options = Options::load();
   let target = logic::target_or_default(&options.target);
   match google(content.trim(), &target).await {
      Ok((text, from)) if logic::worth_showing(content, &text, &from, &options.skip, &target) => {
         show_under(id, format!("{text} ({from})"));
      },
      Ok(_) => {},
      Err(err) => show_under(id, format!("Translation failed: {err}")),
   }
}

struct TranslatePremium;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway, http],
   description: "Translates every message from the people you pick, shown under the message",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for TranslatePremium {
   async fn init() -> Result<(), String> {
      let filter = || Filter { channel: None, guild: None, author: None };
      let events = vec![
         subscribe(0, Event::MessageCreate.name(), filter())?,
         subscribe(1, Event::MessageUpdate.name(), filter())?,
      ];
      let decorator = decorate(0, Decoration::MessageContent.name(), 0)?;
      let row = MenuAction {
         row:         Choice { label: "Auto-translate".to_owned(), icon: None, danger: false },
         priority:    0,
         conditional: true,
         children:    Vec::new(),
      };
      let row = add_menu_action(0, MenuTarget::User, &row).map_err(|err| err.name().to_owned())?;
      STATE.with_borrow_mut(|state| {
         state._row = Some(row);
         state._events = events;
         state.decorator = Some(decorator);
      });
      Ok(())
   }

   async fn gateway_event(_tag: u32, payload: &Payload) {
      let Some(message) = payload.message() else {
         return;
      };
      let (Some(id), Some(author)) = (message.id(), message.author().and_then(|user| user.id()))
      else {
         return;
      };
      if !is_tracked(author, &Options::load()) {
         return;
      }
      let content = message.content().unwrap_or_default();
      if !content.trim().is_empty() {
         translate(id, &content).await;
      }
   }

   fn render(_tag: u32, id: u64) -> Option<Rendered> {
      STATE.with_borrow(|state| {
         state.notes.iter().find(|(key, _)| *key == id).map(|(_, text)| Rendered {
            pieces: vec![Piece { text: text.clone(), color: None, icons: vec![] }],
            tint:   None,
         })
      })
   }

   fn menu_action_visible(_tag: u32, _target: MenuTarget, id: u64) -> bool {
      current_user() != Some(id)
   }

   fn menu_children(_tag: u32, _target: MenuTarget, id: u64) -> Vec<Choice> {
      let options = Options::load();
      let label = if is_tracked(id, &options) {
         "Stop auto-translating".to_owned()
      } else {
         format!("Auto-translate to {}", logic::target_or_default(&options.target))
      };
      vec![Choice { label, icon: None, danger: false }]
   }

   async fn menu_action(_tag: u32, _child: Option<u32>, _target: MenuTarget, id: u64) {
      let options = Options::load();
      if logic::tracked(&options.tracked).contains(&id) {
         toast("They are in the settings list. Take them out there to stop");
         return;
      }
      let (list, now_in) = logic::toggle(&menu_list(), id);
      if let Err(err) = storage::set(TRACKED_KEY, &format!("\"{list}\"")) {
         toast(&format!("Couldn't save the list: {}", err.name()));
         return;
      }
      if options.toast {
         toast(if now_in { "Now auto-translating them" } else { "Stopped translating them" });
      }
   }
}
