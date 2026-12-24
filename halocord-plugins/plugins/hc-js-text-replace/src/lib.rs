//! TestCord's JSTextReplace. Phoenix runs no page JavaScript, so a rule's replacement is text with
//! `$1` and `$&`, not a function; the rest of a rule works as it did.

mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::messages_handler;
use logic::Rule;
use sunbird::plugin::{
   json::{
      Kind,
      Value,
   },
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
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "rules",
      title = "Rules",
      description = "A JSON list like [{\"find\": \"teh\", \"replace\": \"the\", \"onlyIfIncludes\": \"\", \"enabled\": true}]. Find accepts plain text or /regex/flags. A rule only runs on messages that also contain the \"only if includes\" text, when that field is set.",
      default = "[]",
      multiline
   )]
   rules: String,
}

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {
   Send,
}

thread_local! {
   static HOOK: RefCell<Option<SendHook>> = const { RefCell::new(None) };
}

fn field(rule: &Value, key: &str) -> String {
   rule.get(key).and_then(|value| value.text()).unwrap_or_default()
}

fn rules(text: &str) -> Option<Vec<Rule>> {
   let list = Value::parse(text).filter(|list| list.kind() == Kind::Array)?;
   Some(
      list
         .items()
         .iter()
         .map(|rule| Rule {
            find:    field(rule, "find"),
            replace: field(rule, "replace"),
            only:    field(rule, "onlyIfIncludes"),
            on:      rule.get("enabled").and_then(|on| on.boolean()).unwrap_or(true),
         })
         .collect(),
   )
}

fn flags(letters: &str) -> Option<PatternFlags> {
   let mut flags = PatternFlags::GLOBAL;
   for letter in letters.chars() {
      flags |= match letter {
         'g' => PatternFlags::GLOBAL,
         'i' => PatternFlags::IGNORE_CASE,
         'm' => PatternFlags::MULTILINE,
         's' => PatternFlags::DOT_ALL,
         'u' => PatternFlags::UNICODE,
         _ => return None,
      };
   }
   Some(flags)
}

/// `text` after `rule`, or none when the rule's pattern is broken.
fn run(rule: &Rule, text: &str) -> Option<String> {
   let (source, letters) = logic::pattern(&rule.find);
   Some(Pattern::parse(&source, flags(&letters)?).ok()?.replace(text, &rule.replace))
}

struct JsTextReplace;

#[sunbird_sdk::plugin(
   platform: "desktop",
   tags: Hook,
   settings: Options,
   grants: [messages],
   description: "Rewrite your outgoing messages with find and replace rules",
   version: "0.1.0",
   author: "HaloCord (from TestCord's JSTextReplace by x2b)",
   enabled: false,
)]
impl Plugin for JsTextReplace {
   async fn init() -> Result<(), String> {
      HOOK.set(Some(hook_send(Hook::Send.into())));
      Ok(())
   }

   fn send(_tag: Hook, text: String, _place: Place) -> messages_handler::Verdict {
      let Some(rules) = rules(&Options::load().rules) else {
         write(Level::Warn, "hc-js-text-replace: the rules are not a JSON list");
         return messages_handler::Verdict::Keep;
      };
      let mut result = text.clone();
      for rule in &rules {
         if !rule.applies(&result) {
            continue;
         }
         if let Some(next) = run(rule, &result) {
            result = next;
         } else {
            write(Level::Warn, "hc-js-text-replace: skipped a rule with a broken pattern");
         }
      }
      if result == text {
         messages_handler::Verdict::Keep
      } else {
         messages_handler::Verdict::Replace(result)
      }
   }
}
