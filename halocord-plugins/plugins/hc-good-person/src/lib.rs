mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::{
   messages_handler::Verdict as Send,
   rewrite_handler::Verdict as Seen,
};
use logic::{
   Dice,
   Pool,
   Rules,
};
use sunbird::plugin::{
   gateway::{
      Filter,
      Payload,
      Subscription,
   },
   host,
   messages::{
      SendHook,
      hook_send,
   },
   rewrite::{
      intercept,
      set_content,
   },
   types::Place,
   ui::toast,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(key = "outgoing", title = "Clean my messages", description = "Swap blocked words in what you send", default = true)]
   outgoing:  bool,
   #[setting(
      key = "incoming",
      title = "Clean other people's messages",
      description = "Swap blocked words in messages you see, before Discord shows them",
      default = true
   )]
   incoming:  bool,
   #[setting(key = "blockSlurs", title = "Slurs", description = "Block targeted slurs", default = true)]
   slurs:     bool,
   #[setting(key = "blockSexual", title = "Sexual words", description = "Block sexual words", default = true)]
   sexual:    bool,
   #[setting(key = "blockInsults", title = "Insults", description = "Block more general insults", default = true)]
   insults:   bool,
   #[setting(
      key = "blockBrainrot",
      title = "Brainrot",
      description = "Block things commonly said by Gen Alpha children",
      default = true
   )]
   brainrot:  bool,
   #[setting(key = "blockOthers", title = "Annoyances", description = "Block the preset list of disliked words", default = true)]
   others:    bool,
   #[setting(
      key = "extraWords",
      title = "Your own words",
      description = "More words or phrases to block, split with commas or new lines",
      default = "",
      multiline
   )]
   extra:     String,
   #[setting(key = "nouns", title = "Replacement nouns", description = "What blocked nouns become, picked at random", default = "pasta, kebab, cake, potato, waffle, computer, keyboard, woman, monster truck, umbrella, mosque, queen, storm, physics, bathroom, airport, owner, mom, good, java, hamburger, plant, dragon, wizard, noodle, penguin, robot", multiline)]
   nouns:     String,
   #[setting(key = "verbs", title = "Replacement verbs", description = "What blocked verbs become, picked at random", default = "love, hug, teach, marry, dance, explode, melt, brush, date, freeze, tickle, free, feed, water, high five, respect, admire, thank, comfort, welcome", multiline)]
   verbs:     String,
   #[setting(
      key = "note",
      title = "Mark cleaned messages",
      description = "Add a small line under other people's messages that were changed",
      default = true
   )]
   note:      bool,
   #[setting(key = "noteText", title = "Mark text", description = "The line added under changed messages", default = "GoodPerson made this message good")]
   note_text: String,
   #[setting(key = "toasts", title = "Say when mine changed", description = "Show a toast when your own message was cleaned", default = false)]
   toasts:    bool,
}

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {
   Send,
   Incoming,
}

struct State {
   rules:  Rules,
   nouns:  Vec<String>,
   verbs:  Vec<String>,
   dice:   Dice,
   #[expect(dead_code, reason = "held so the send hook stays registered")]
   send:   Option<SendHook>,
   #[expect(dead_code, reason = "held so the feeds stay open")]
   seen:   Vec<Subscription>,
}

thread_local! {
   static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn rules(options: &Options) -> Rules {
   let mut rules = Rules::default();
   if options.slurs {
      rules.add(logic::SLURS, Pool::Noun);
      rules.slur_pattern();
   }
   if options.sexual {
      rules.add(logic::SEXUAL_NOUNS, Pool::Noun);
      rules.add(logic::SEXUAL_VERBS, Pool::Verb);
   }
   if options.insults {
      rules.add(logic::INSULT_NOUNS, Pool::Noun);
      rules.add(logic::INSULT_VERBS, Pool::Verb);
   }
   if options.brainrot {
      rules.add(logic::BRAINROT, Pool::Noun);
   }
   if options.others {
      rules.add(logic::OTHERS, Pool::Noun);
   }
   let extra = logic::list(&options.extra);
   rules.add(&extra.iter().map(String::as_str).collect::<Vec<_>>(), Pool::Noun);
   rules
}

fn pool(text: &str, fallback: &str) -> Vec<String> {
   let words = logic::list(text);
   if words.is_empty() { logic::list(fallback) } else { words }
}

fn rebuild(options: &Options) {
   let mut seen = Vec::new();
   if options.incoming {
      for event in ["MESSAGE_CREATE", "MESSAGE_UPDATE"] {
         let all = Filter { channel: None, guild: None, author: None };
         match intercept(Hook::Incoming.into(), event, all) {
            Ok(subscription) => seen.push(subscription),
            Err(err) => toast(&format!("GoodPerson: couldn't watch {event} ({err:?})")),
         }
      }
   }
   STATE.set(Some(State {
      rules: rules(options),
      nouns: pool(&options.nouns, logic::NOUNS),
      verbs: pool(&options.verbs, logic::VERBS),
      dice: Dice::new(host::now()),
      send: options.outgoing.then(|| hook_send(Hook::Send.into())),
      seen,
   }));
}

fn clean(text: &str) -> String {
   STATE.with_borrow_mut(|state| {
      let Some(state) = state else {
         return text.to_owned();
      };
      let State { rules, nouns, verbs, dice, .. } = state;
      logic::clean(rules, text, |pool| {
         let words = if pool == Pool::Verb { &*verbs } else { &*nouns };
         words.get(dice.roll(words.len())).cloned().unwrap_or_default()
      })
   })
}

struct GoodPerson;

#[sunbird_sdk::plugin(
   tags: Hook,
   settings: Options,
   grants: [messages, rewrite],
   description: "Swaps slurs, insults and other words you choose for harmless ones, in what you send and what you see",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for GoodPerson {
   async fn init() -> Result<(), String> {
      rebuild(&Options::load());
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, settings: Options) {
      STATE.set(None);
      rebuild(&settings);
   }

   fn send(_tag: Hook, text: String, _place: Place) -> Send {
      let cleaned = clean(&text);
      if cleaned == text {
         return Send::Keep;
      }
      if Options::load().toasts {
         toast("GoodPerson cleaned your message");
      }
      Send::Replace(cleaned)
   }

   fn rewrite(_tag: Hook, payload: &Payload) -> Seen {
      let Some(text) = payload.content() else {
         return Seen::Keep;
      };
      let options = Options::load();
      let note = format!("\n-# {}", options.note_text.trim());
      if options.note && text.ends_with(&note) {
         return Seen::Keep;
      }
      let cleaned = clean(&text);
      if cleaned != text {
         let marked = if options.note && !options.note_text.trim().is_empty() { cleaned + &note } else { cleaned };
         let _ = set_content(payload, &marked);
      }
      Seen::Keep
   }
}
