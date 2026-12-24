mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::messages_handler::Verdict;
use sunbird::plugin::{
   http::{
      Method,
      Request,
      fetch,
   },
   json::Value,
   messages::{
      SendHook,
      hook_send,
   },
   types::Place,
   ui::toast,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "autoCapitalization",
      title = "Auto capitalization",
      description = "Capital letter at the start and after each full stop, question or exclamation mark",
      default = false
   )]
   auto_capitalization:   bool,
   #[setting(
      key = "autoPunctuation",
      title = "Auto punctuation",
      description = "Add a full stop at the end of a message that ends in a letter or digit",
      default = false
   )]
   auto_punctuation:      bool,
   #[setting(
      key = "autoWordReplacement",
      title = "Auto word replacement",
      description = "Swap misspelt words using your word list and the dictionary link",
      default = false
   )]
   auto_word_replacement: bool,
   #[setting(
      key = "words",
      title = "Your word list",
      description = "Swaps written wrong=right, split with commas, like teh=the, recieve=receive",
      default = ""
   )]
   words:                 String,
   #[setting(
      key = "dictionaryUrl",
      title = "Dictionary link",
      description = "A JSON file of wrong to right words, fetched once at start. Leave empty to use your own list",
      default = ""
   )]
   dictionary_url:        String,
}

thread_local! {
   static HOOK: RefCell<Option<SendHook>> = const { RefCell::new(None) };
   static DICTIONARY: RefCell<Vec<(String, String)>> = const { RefCell::new(Vec::new()) };
   static SWAPS: RefCell<logic::Swaps> = RefCell::new(logic::Swaps::default());
}

/// Fetches the dictionary link, keeping at most this many words.
const MAX_WORDS: usize = 50_000;

async fn load_dictionary(url: &str) {
   DICTIONARY.take();
   if url.trim().is_empty() {
      return;
   }
   let response = fetch(Request {
      method:  Method::Get,
      url:     url.trim().to_owned(),
      headers: Vec::new(),
      body:    None,
   })
   .await;
   let body = match response {
      Ok(response) if response.status == 200 => response.body,
      Ok(response) => {
         toast(&format!("Grammar Fix: dictionary HTTP {}", response.status));
         return;
      },
      Err(err) => {
         toast(&format!("Grammar Fix: dictionary {err:?}"));
         return;
      },
   };
   let Some(json) = Value::parse(&String::from_utf8_lossy(&body)) else {
      toast("Grammar Fix: the dictionary is not JSON");
      return;
   };
   let pairs: Vec<(String, String)> = json
      .entries()
      .into_iter()
      .filter_map(|(wrong, right)| Some((wrong, right.text()?)))
      .take(MAX_WORDS)
      .collect();
   DICTIONARY.set(pairs);
}

fn rebuild(words: &str) {
   let mut pairs = logic::Swaps::parse(words);
   DICTIONARY.with_borrow(|dictionary| pairs.extend(dictionary.iter().cloned()));
   SWAPS.set(logic::Swaps::new(pairs));
}

struct GrammarFix;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [messages, http],
   description: "Automatic punctuation, capitalization and word replacement",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for GrammarFix {
   async fn init() -> Result<(), String> {
      HOOK.set(Some(hook_send(0)));
      let options = Options::load();
      load_dictionary(&options.dictionary_url).await;
      rebuild(&options.words);
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      match key {
         OptionsKey::DictionaryUrl => {
            load_dictionary(&settings.dictionary_url).await;
            rebuild(&settings.words);
         },
         OptionsKey::Words => rebuild(&settings.words),
         _ => {},
      }
   }

   fn send(_tag: u32, text: String, _place: Place) -> Verdict {
      let options = Options::load();
      let out = SWAPS.with_borrow(|swaps| {
         let none = logic::Swaps::default();
         logic::fix(&text, &logic::Passes {
            swaps:       if options.auto_word_replacement { swaps } else { &none },
            punctuation: options.auto_punctuation,
            capitals:    options.auto_capitalization,
         })
      });
      if out == text { Verdict::Keep } else { Verdict::Replace(out) }
   }
}
