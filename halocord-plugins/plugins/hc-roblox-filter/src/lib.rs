mod logic;
mod patterns;

use std::cell::RefCell;

use exports::sunbird::plugin::messages_handler::Verdict;
use sunbird::plugin::{
   log::{
      Level,
      write,
   },
   messages::{
      SendHook,
      hook_send,
   },
   regex::{
      Pattern,
      PatternFlags,
   },
   types::Place,
   ui::{
      notify,
      toast,
   },
};

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Action {
   #[choice(value = "block", label = "Block the message")]
   Block,
   #[choice(value = "censor", label = "Censor with *****")]
   Censor,
   #[choice(value = "replace", label = "Swap in safe words")]
   Replace,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "filterEnabled",
      title = "Filter messages",
      description = "Check what you send. Off lets everything through",
      default = true
   )]
   filter:   bool,
   #[setting(
      key = "actionOnViolation",
      title = "What to do",
      description = "What happens to a message that breaks Discord's rules",
      default = Action::Block
   )]
   action:   Action,
   #[setting(
      key = "strictMode",
      title = "Strict mode",
      description = "Also catch milder words. May catch more by mistake",
      default = false
   )]
   strict:   bool,
   #[setting(
      key = "warnOnAutomodPresets",
      title = "Hold back AutoMod words",
      description = "In servers, hold back a message with a word AutoMod presets often catch",
      default = false
   )]
   automod:  bool,
   #[setting(
      key = "allowOverride",
      title = "Allow an override word",
      description = "Start a message with the override word and a space to send it as is",
      default = true
   )]
   allow:    bool,
   #[setting(
      key = "overrideWord",
      title = "Override word",
      description = "The word that sends a message past the filter",
      default = "!send"
   )]
   word:     String,
   #[setting(
      key = "showWarningToast",
      title = "Short note",
      description = "Show a short note when it acts",
      default = true
   )]
   toast:    bool,
   #[setting(
      key = "showWarningNotification",
      title = "Banner",
      description = "Show a banner when it acts",
      default = true
   )]
   banner:   bool,
   #[setting(
      key = "logBlockedMessages",
      title = "Log it",
      description = "Write the categories to HaloCord's log. Never the message itself",
      default = true
   )]
   log:      bool,
}

/// A rule, ready to run.
struct Compiled {
   test:     Pattern,
   all:      Pattern,
   category: &'static str,
   words:    Vec<(Pattern, &'static str)>,
   strict:   bool,
}

thread_local! {
   static HOOK: RefCell<Option<SendHook>> = const { RefCell::new(None) };
   static RULES: RefCell<Vec<Compiled>> = const { RefCell::new(Vec::new()) };
   static PRESETS: RefCell<Option<Pattern>> = const { RefCell::new(None) };
}

fn flags(text: &str) -> PatternFlags {
   let mut flags = PatternFlags::empty();
   for letter in text.chars() {
      flags |= match letter {
         'i' => PatternFlags::IGNORE_CASE,
         'm' => PatternFlags::MULTILINE,
         's' => PatternFlags::DOT_ALL,
         'u' => PatternFlags::UNICODE,
         _ => PatternFlags::empty(),
      };
   }
   flags
}

fn compile(rule: &patterns::Rule, strict: bool) -> Result<Compiled, String> {
   let base = flags(rule.flags);
   let words = rule
      .words
      .iter()
      .map(|&(source, word_flags, safe)| {
         Ok((Pattern::parse(source, flags(word_flags) | PatternFlags::GLOBAL)?, safe))
      })
      .collect::<Result<_, String>>()?;
   Ok(Compiled {
      test: Pattern::parse(rule.source, base)?,
      all: Pattern::parse(rule.source, base | PatternFlags::GLOBAL)?,
      category: rule.category,
      words,
      strict,
   })
}

fn spans(pattern: &Pattern, text: &str) -> Vec<(usize, usize)> {
   pattern
      .find(text)
      .iter()
      .map(|found| (found.whole.start as usize, found.whole.end as usize))
      .collect()
}

/// The text after the censor or replace action.
fn rewrite(text: &str, hits: &[&Compiled], action: Action) -> String {
   let mut out = text.to_owned();
   for rule in hits {
      if rule.words.is_empty() {
         out = match action {
            Action::Censor => logic::asterisk(&out, &spans(&rule.all, &out)),
            _ => rule.all.replace(&out, "[content removed by RobloxFilter]"),
         };
         continue;
      }
      for (word, safe) in &rule.words {
         out = match action {
            Action::Censor => logic::asterisk(&out, &spans(word, &out)),
            _ => word.replace(&out, &safe.replace('$', "$$")),
         };
      }
   }
   out
}

fn tell(options: &Options, title: &str, categories: &str) {
   if options.toast {
      toast(&format!("{title}: {categories}"));
   }
   if options.banner {
      notify(&format!("Roblox Filter: {title}"), Some(&format!("For: {categories}")), false);
   }
   if options.log {
      write(Level::Warn, &format!("{title}: {categories}"));
   }
}

fn filter(text: &str, options: &Options) -> Verdict {
   let verdict = RULES.with_borrow(|rules| {
      let hits: Vec<&Compiled> = rules
         .iter()
         .filter(|rule| (options.strict || !rule.strict) && !rule.test.find(text).is_empty())
         .collect();
      if hits.is_empty() {
         return None;
      }
      let categories = logic::unique(&hits.iter().map(|rule| rule.category).collect::<Vec<_>>());
      let categories = categories.join(", ");
      if options.action == Action::Block {
         tell(options, "Message blocked", &categories);
         return Some(Verdict::Drop);
      }
      let changed = rewrite(text, &hits, options.action);
      if changed == text {
         return None;
      }
      let title =
         if options.action == Action::Censor { "Message censored" } else { "Message changed" };
      tell(options, title, &categories);
      Some(Verdict::Replace(changed))
   });
   verdict.unwrap_or(Verdict::Keep)
}

fn preset_term(text: &str) -> Option<String> {
   PRESETS.with_borrow(|pattern| {
      let found = pattern.as_ref()?.find(text);
      let whole = &found.first()?.whole;
      text.get(whole.start as usize..whole.end as usize).map(str::to_owned)
   })
}

struct RobloxFilter;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [messages],
   description: "Stops messages that break Discord's rules from going out, or censors them",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for RobloxFilter {
   async fn init() -> Result<(), String> {
      let mut rules = Vec::new();
      for rule in patterns::MAIN {
         rules.push(compile(rule, false)?);
      }
      for rule in patterns::STRICT {
         rules.push(compile(rule, true)?);
      }
      RULES.set(rules);
      let terms: Vec<String> =
         patterns::PRESETS.iter().map(|term| logic::escape(term)).collect();
      PRESETS.set(Some(Pattern::parse(&terms.join("|"), PatternFlags::IGNORE_CASE)?));
      HOOK.set(Some(hook_send(0)));
      Ok(())
   }

   fn send(_tag: u32, text: String, place: Place) -> Verdict {
      let options = Options::load();
      if !options.filter || text.trim().is_empty() {
         return Verdict::Keep;
      }
      if options.allow
         && let Some(rest) = logic::strip_override(&text, &options.word)
      {
         return Verdict::Replace(rest.to_owned());
      }
      let verdict = filter(&text, &options);
      if !matches!(verdict, Verdict::Keep) || !options.automod || place.guild.is_none() {
         return verdict;
      }
      match preset_term(&text) {
         Some(term) => {
            toast(&format!(
               "Held back: \"{term}\" is a word AutoMod presets often catch. Start the \
                message with {} to send it anyway",
               options.word.trim()
            ));
            Verdict::Drop
         },
         None => Verdict::Keep,
      }
   }
}
