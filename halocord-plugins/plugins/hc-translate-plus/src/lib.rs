mod logic;

use std::{
   cell::RefCell,
   collections::{
      HashMap,
      VecDeque,
   },
   rc::Rc,
};

use hcs_logic::json;
use logic::Script;
use sunbird::plugin::{
   entities::Message,
   host::now,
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
   ui::{
      Action,
      Choice,
      Decorator,
      MessageAction,
      Piece,
      Rendered,
      add_message_action,
      decorate,
   },
};
use sunbird_sdk::Decoration;

const TRANSLATE: u32 = 0;
const DISMISS: u32 = 1;
const LINE: u32 = 2;
const SHAVIAN_URL: &str = concat!(
   "https://raw.githubusercontent.com/ForkPrince/TranslatePlus/",
   "322199d5fdb1a9506591c9f4a2826338b5d67e38/shavian.json",
);
const SITELEN_URL: &str = concat!(
   "https://raw.githubusercontent.com/ForkPrince/TranslatePlus/",
   "5ca152b134ea11433971f21b2ef8d556d4306717/sitelen-pona.json",
);
const TOKI_URL: &str = "https://aiapi.serversmp.xyz/toki";
/// The word lists are pinned to a commit and never change, so a day is plenty.
const DICTIONARY_LIFE: u64 = 86_400_000;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "target",
      title = "Target language",
      description = "Target language",
      default = "en"
   )]
   target:  String,
   #[setting(
      key = "toki",
      title = "Enable Toki Pona",
      description = "Enable Toki Pona",
      default = true
   )]
   toki:    bool,
   #[setting(
      key = "sitelen",
      title = "Enable Sitelen Pona",
      description = "Enable Sitelen Pona",
      default = true
   )]
   sitelen: bool,
   #[setting(
      key = "shavian",
      title = "Enable Shavian",
      description = "Enable Shavian",
      default = true
   )]
   shavian: bool,
   #[setting(
      key = "kept",
      title = "Translations kept",
      description = "How many translated messages keep their translation line before the oldest \
                     goes",
      default = 200.0
   )]
   kept:    f64,
}

impl Options {
   #[expect(
      clippy::cast_possible_truncation,
      clippy::cast_sign_loss,
      reason = "clamped"
   )]
   fn kept(&self) -> usize {
      self.kept.clamp(1.0, 5000.0) as usize
   }

   fn target(&self) -> String {
      let target = self.target.trim();
      if target.is_empty() {
         "en".to_owned()
      } else {
         target.to_owned()
      }
   }
}

type Dictionary = Rc<Vec<(String, String)>>;

#[derive(Default)]
struct State {
   actions:      Vec<Action>,
   line:         Option<Decorator>,
   /// Message id to its translation line, oldest first.
   lines:        HashMap<u64, String>,
   order:        VecDeque<u64>,
   dictionaries: HashMap<&'static str, (Dictionary, u64)>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

async fn fetch_text(request: Request) -> Result<String, String> {
   let response = fetch(request).await.map_err(|err| format!("{err:?}"))?;
   if !(200..300).contains(&response.status) {
      return Err(format!("Request failed with status {}", response.status));
   }
   Ok(String::from_utf8_lossy(&response.body).into_owned())
}

fn get(url: String) -> Request {
   Request {
      method: Method::Get,
      url,
      headers: Vec::new(),
      body: None,
   }
}

async fn dictionary(url: &'static str) -> Result<Dictionary, String> {
   let held = STATE.with_borrow(|state| state.dictionaries.get(url).cloned());
   if let Some((dictionary, until)) = held
      && now() < until
   {
      return Ok(dictionary);
   }
   let body = fetch_text(get(url.to_owned())).await?;
   let parsed = Value::parse(&body).ok_or("the word list was unreadable")?;
   let dictionary: Dictionary = Rc::new(
      parsed
         .entries()
         .into_iter()
         .filter_map(|(key, value)| Some((key, value.text()?)))
         .collect(),
   );
   STATE.with_borrow_mut(|state| {
      state
         .dictionaries
         .insert(url, (dictionary.clone(), now() + DICTIONARY_LIFE));
   });
   Ok(dictionary)
}

/// Google's free web translator, as the original calls it, with its error line
/// on failure.
async fn google(target: &str, text: &str) -> (String, String) {
   if text.is_empty() {
      return (String::new(), String::new());
   }
   let answer = async {
      let body = fetch_text(get(logic::google_url(target, text))).await?;
      let json = Value::parse(&body).ok_or("Google sent something unreadable")?;
      let source = json
         .get("src")
         .and_then(|src| src.text())
         .unwrap_or_default();
      let text = json
         .get("sentences")
         .map(|sentences| {
            sentences
               .items()
               .into_iter()
               .filter_map(|sentence| sentence.get("trans")?.text())
               .filter(|line| !line.is_empty())
               .collect::<Vec<_>>()
               .join("\n")
         })
         .unwrap_or_default();
      Ok::<_, String>((source, text))
   };
   match answer.await {
      Ok(found) => found,
      Err(err) => {
         write(
            Level::Warn,
            &format!("Google Translate request failed: {err}"),
         );
         ("en".to_owned(), logic::FAILED.to_owned())
      },
   }
}

async fn toki(text: String) -> Result<String, String> {
   let body = json::object([
      ("text", json::string(&text)),
      ("src", json::string("tl")),
      ("target", json::string("en")),
   ]);
   let answer = fetch_text(Request {
      method:  Method::Post,
      url:     TOKI_URL.to_owned(),
      headers: vec![
         ("Accept".to_owned(), "application/json".to_owned()),
         ("Content-Type".to_owned(), "application/json".to_owned()),
      ],
      body:    Some(body.into_bytes()),
   })
   .await?;
   Value::parse(&answer)
      .and_then(|json| json.get("translation")?.items().into_iter().next()?.text())
      .ok_or_else(|| "the Toki Pona translator gave no translation".to_owned())
}

/// Turns English from the word-for-word scripts into the target language when
/// that is not English.
async fn onward(target: &str, english: String) -> String {
   if target == "en" {
      english
   } else {
      google(target, &english).await.1
   }
}

async fn translate(text: String, options: &Options) -> (String, String) {
   let target = options.target();
   match logic::script(&text, options.toki, options.sitelen, options.shavian) {
      Script::Toki => {
         let mut text = text;
         if logic::is_sitelen(&text) && options.sitelen {
            match dictionary(SITELEN_URL).await {
               Ok(words) => text = logic::sitelen(&text, &words),
               Err(err) => write(Level::Warn, &format!("sitelen pona words: {err}")),
            }
         }
         match toki(text).await {
            Ok(english) => ("tp".to_owned(), onward(&target, english).await),
            Err(err) => {
               write(Level::Warn, &format!("toki pona: {err}"));
               ("tp".to_owned(), logic::FAILED.to_owned())
            },
         }
      },
      Script::Shavian => {
         let english = match dictionary(SHAVIAN_URL).await {
            Ok(words) => {
               logic::shavian(&text, |word| {
                  words
                     .iter()
                     .find(|(key, _)| key == word)
                     .map(|(_, value)| value.as_str())
               })
            },
            Err(err) => {
               write(Level::Warn, &format!("shavian words: {err}"));
               text
            },
         };
         ("sh".to_owned(), onward(&target, english).await)
      },
      Script::Other => google(&target, &text).await,
   }
}

fn invalidate(id: u64) {
   STATE.with_borrow(|state| {
      if let Some(line) = &state.line {
         line.invalidate(Some(id));
      }
   });
}

fn row(label: &str) -> Choice {
   Choice {
      label:  label.to_owned(),
      icon:   None,
      danger: false,
   }
}

struct TranslatePlus;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [http],
   enabled: false,
   warning: "Sends the messages you translate to Google Translate, and Toki Pona to \
             aiapi.serversmp.xyz",
   description: "Translate messages, with support for artistic languages.",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for TranslatePlus {
   async fn init() -> Result<(), String> {
      let mut actions = Vec::new();
      for (tag, label, priority) in [
         (TRANSLATE, "Translate", 0),
         (DISMISS, "Dismiss translation", -1),
      ] {
         let action = MessageAction {
            row: row(label),
            priority,
            conditional: true,
            children: Vec::new(),
         };
         actions.push(add_message_action(tag, &action).map_err(|err| err.name().to_owned())?);
      }
      let line = decorate(LINE, Decoration::MessageContentMarkup.name(), 0)
         .or_else(|_| decorate(LINE, Decoration::MessageContent.name(), 0))
         .map_err(|err| err.name().to_owned())?;
      STATE.with_borrow_mut(|state| {
         state.actions = actions;
         state.line = Some(line);
      });
      Ok(())
   }

   fn action_visible(tag: u32, message: &Message) -> bool {
      let Some(id) = message.id() else {
         return false;
      };
      match tag {
         TRANSLATE => message.content().is_some_and(|content| !content.is_empty()),
         DISMISS => STATE.with_borrow(|state| state.lines.contains_key(&id)),
         _ => false,
      }
   }

   async fn message_action(tag: u32, _child: Option<u32>, message: &Message) {
      let Some(id) = message.id() else {
         return;
      };
      if tag == DISMISS {
         STATE.with_borrow_mut(|state| {
            state.lines.remove(&id);
            state.order.retain(|kept| *kept != id);
         });
         invalidate(id);
         return;
      }
      let Some(content) = message.content().filter(|content| !content.is_empty()) else {
         return;
      };
      let options = Options::load();
      let (source, text) = translate(content, &options).await;
      let kept = options.kept();
      STATE.with_borrow_mut(|state| {
         state.order.retain(|old| *old != id);
         state.order.push_back(id);
         state.lines.insert(id, logic::line(&text, &source));
         while state.order.len() > kept {
            if let Some(old) = state.order.pop_front() {
               state.lines.remove(&old);
            }
         }
      });
      invalidate(id);
   }

   fn render(_tag: u32, id: u64) -> Option<Rendered> {
      let text = STATE.with_borrow(|state| state.lines.get(&id).cloned())?;
      Some(Rendered {
         pieces: vec![Piece {
            text,
            color: None,
            icons: Vec::new(),
         }],
         tint:   None,
      })
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      if matches!(key, OptionsKey::Kept) {
         let kept = settings.kept();
         STATE.with_borrow_mut(|state| {
            while state.order.len() > kept {
               if let Some(old) = state.order.pop_front() {
                  state.lines.remove(&old);
               }
            }
            if let Some(line) = &state.line {
               line.invalidate(None);
            }
         });
      }
   }
}
