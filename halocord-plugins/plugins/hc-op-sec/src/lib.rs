mod logic;
mod tables;

use std::cell::RefCell;

use exports::sunbird::plugin::messages_handler::Verdict;
use sunbird::plugin::{
   messages::{
      SendHook,
      hook_send,
   },
   regex::{
      Pattern,
      PatternFlags,
   },
   types::Place,
   ui::toast,
};
use tables::Rule;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(key = "enable", title = "Autocorrect", description = "Enable autocorrect", default = true)]
   enable:         bool,
   #[setting(key = "enableEnglish", title = "English", description = "Fix English messages", default = true)]
   english:        bool,
   #[setting(
      key = "fixContractions",
      title = "Contractions and spelling",
      description = "dont to don't, teh to the, and about 400 other common slips",
      default = true
   )]
   contractions:   bool,
   #[setting(
      key = "mergedWords",
      title = "Split joined words",
      description = "gonnado to gonna do, and about 150 more",
      default = true
   )]
   merged:         bool,
   #[setting(
      key = "skipSlang",
      title = "Leave slang alone",
      description = "No spelling fixes when a message is mostly slang like lol and idk",
      default = true
   )]
   skip_slang:     bool,
   #[setting(
      key = "fixPunctuation",
      title = "Punctuation",
      description = "!!! to !, ?? to ?, no space before a comma or full stop. Ellipses stay",
      default = true
   )]
   punctuation:    bool,
   #[setting(key = "fixSpaces", title = "Spaces", description = "Double spaces to one, none at line ends", default = true)]
   spaces:         bool,
   #[setting(
      key = "fixCapitalization",
      title = "Capitals",
      description = "Capital letter at the start of each sentence, and shouting calmed to normal case",
      default = true
   )]
   capitals:       bool,
   #[setting(
      key = "addPeriod",
      title = "Full stop",
      description = "Add a full stop when a message ends without one",
      default = true
   )]
   period:         bool,
   #[setting(
      key = "fixQuotes",
      title = "Curly quotes",
      description = "Straight quotes and apostrophes to curly ones",
      default = true
   )]
   quotes:         bool,
   #[setting(
      key = "enableItalian",
      title = "Italian",
      description = "Fix Italian messages too (supporto per la lingua italiana)",
      default = false
   )]
   italian:        bool,
   #[setting(
      key = "fixItalianAccents",
      title = "Italian accents",
      description = "perche to perché, cioe to cioè",
      default = true
   )]
   italian_accents: bool,
   #[setting(
      key = "customReplacements",
      title = "Your own swaps",
      description = "One word=replacement per line, whole words, any case",
      default = "",
      multiline
   )]
   custom:         String,
}

/// One table, parsed by the host once.
struct Compiled(Vec<(Pattern, String)>);

impl Compiled {
   fn new<'a>(rules: impl IntoIterator<Item = (&'a str, &'a str, &'a str)>) -> (Self, usize) {
      let mut broken = 0;
      let parsed = rules
         .into_iter()
         .filter_map(|(source, letters, swap)| {
            Pattern::parse(source, flags(letters))
               .inspect_err(|_| broken += 1)
               .ok()
               .map(|pattern| (pattern, swap.to_owned()))
         })
         .collect();
      (Self(parsed), broken)
   }

   fn table(rules: &[Rule]) -> Self {
      Self::new(rules.iter().copied()).0
   }

   fn apply(&self, text: String) -> String {
      self.0.iter().fold(text, |out, (pattern, swap)| pattern.replace(&out, swap))
   }
}

fn flags(letters: &str) -> PatternFlags {
   letters.chars().fold(PatternFlags::empty(), |flags, letter| {
      flags
         | match letter {
            'g' => PatternFlags::GLOBAL,
            'i' => PatternFlags::IGNORE_CASE,
            'm' => PatternFlags::MULTILINE,
            _ => PatternFlags::empty(),
         }
   })
}

fn custom(text: &str) -> (Compiled, usize) {
   let rules = logic::custom_rules(text);
   Compiled::new(rules.iter().map(|(source, swap)| (source.as_str(), "gi", swap.as_str())))
}

struct State {
   options:         Options,
   punctuation:     Compiled,
   en_contractions: Compiled,
   en_misspellings: Compiled,
   en_merged:       Compiled,
   it_accents:      Compiled,
   it_contractions: Compiled,
   it_misspellings: Compiled,
   custom:          Compiled,
   _send:           SendHook,
}

impl State {
   fn correct(&self, text: &str) -> Option<String> {
      let options = &self.options;
      if !options.enable || text.starts_with('/') || text.trim().is_empty() {
         return None;
      }
      let italian = options.italian && logic::is_italian(text);
      let english = options.english && logic::is_english(text);
      if !italian && !english && self.custom.0.is_empty() {
         return None;
      }
      let (masked, saved) = logic::protect(text)?;
      let slang = options.skip_slang && logic::is_slang(&masked);
      let mut out = if options.capitals && logic::is_all_caps(&masked) { logic::calm_caps(&masked) } else { masked };
      if (english || italian) && options.punctuation {
         out = self.punctuation.apply(out);
      }
      if english && options.contractions && !slang {
         out = self.en_contractions.apply(out);
         out = self.en_misspellings.apply(out);
      }
      if english && options.merged && !slang {
         out = self.en_merged.apply(out);
      }
      if italian && !slang {
         if options.italian_accents {
            out = self.it_accents.apply(out);
         }
         out = self.it_contractions.apply(out);
         out = self.it_misspellings.apply(out);
      }
      out = self.custom.apply(out);
      if options.spaces {
         out = logic::fix_spaces(&out);
      }
      if options.quotes {
         out = logic::curly_quotes(&out);
      }
      if (english || italian) && options.capitals {
         out = logic::capitalise(&out);
      }
      if (english || italian) && options.period {
         out = logic::add_period(&out);
      }
      let out = logic::restore(&out, &saved);
      (out != text && !out.trim().is_empty()).then_some(out)
   }
}

thread_local! {
   static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

struct OpSec;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [messages],
   description: "Autocorrects the messages you send in English and Italian: contractions, common misspellings, punctuation, spaces, capitals and a closing full stop. Code, links, mentions and emoji are left alone",
   version: "0.3.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for OpSec {
   async fn init() -> Result<(), String> {
      let options = Options::load();
      let (custom, _) = custom(&options.custom);
      STATE.set(Some(State {
         punctuation: Compiled::table(tables::PUNCTUATION),
         en_contractions: Compiled::table(tables::EN_CONTRACTIONS),
         en_misspellings: Compiled::table(tables::EN_MISSPELLINGS),
         en_merged: Compiled::table(tables::EN_MERGED),
         it_accents: Compiled::table(logic::IT_ACCENTS),
         it_contractions: Compiled::table(tables::IT_CONTRACTIONS),
         it_misspellings: Compiled::table(tables::IT_MISSPELLINGS),
         custom,
         options,
         _send: hook_send(0),
      }));
      Ok(())
   }

   fn send(_tag: u32, text: String, _place: Place) -> Verdict {
      STATE.with_borrow(|state| state.as_ref()?.correct(&text)).map_or(Verdict::Keep, Verdict::Replace)
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      let fresh = matches!(key, OptionsKey::Custom).then(|| custom(&options.custom));
      let broken = fresh.as_ref().map_or(0, |(_, broken)| *broken);
      STATE.with_borrow_mut(|state| {
         if let Some(state) = state {
            if let Some((custom, _)) = fresh {
               state.custom = custom;
            }
            state.options = options;
         }
      });
      if broken > 0 {
         toast(&format!("{broken} of your swaps could not be read"));
      }
   }
}
