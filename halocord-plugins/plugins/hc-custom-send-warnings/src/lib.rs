//! Custom Send Warnings (TestCord's CustomSendWarnings): your own rules that stop a message and
//! ask before it goes out.
//!
//! A message that matches a rule is held back and a dialog shows the rule's warning with the
//! message. Send anyway posts it as plain text, so a reply link or files on it are left off.
//! Cancel keeps it unsent and copies its text so nothing typed is lost.
//!
//! The original's other two switches turn off Discord's @everyone and API token warnings. This
//! client has neither warning (its strings hold no such prompt), so there is nothing to turn off.

mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::{
   messages_handler::Verdict,
   ui_handler,
};
use hcs_logic::json::string as quote;
use logic::Match;
use sunbird::plugin::{
   discord_write::{
      Write,
      WriteMethod,
      send as post,
   },
   host::defer,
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
      Align,
      Button,
      ButtonStyle,
      Component,
      Dialog,
      DialogSize,
      Mounted,
      Node,
      Space,
      Stack,
      Text,
      TextStyle,
      UiError,
      copy,
      open_dialog,
      toast,
   },
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "warningRules",
      title = "Warning rules",
      description = "One per line: text or /regex/flags, then => and the warning. Lines starting with # are notes",
      default = "",
      multiline
   )]
   rules: String,
}

const DIALOG: u32 = 1;
const SEND: u32 = 2;
const CANCEL: u32 = 3;
const SHOW: u32 = 4;
const LATER: u32 = 5;

/// The longest part of a held message shown in the dialog.
const PREVIEW: usize = 400;

struct Compiled {
   plain:   Option<String>,
   pattern: Option<Pattern>,
   warning: String,
}

struct Held {
   text:    String,
   channel: u64,
   warning: String,
   _dialog: Option<Mounted>,
}

#[derive(Default)]
struct State {
   hook:   Option<SendHook>,
   rules:  Vec<Compiled>,
   held:   Option<Held>,
   /// Messages that matched while a warning was already open; copied, not sent.
   later:  Vec<String>,
   /// Text this plugin is posting itself, let through once.
   bypass: Option<String>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

fn flags(text: &str) -> PatternFlags {
   text.chars().fold(PatternFlags::empty(), |flags, letter| {
      flags
         | match letter {
            'i' => PatternFlags::IGNORE_CASE,
            'm' => PatternFlags::MULTILINE,
            's' => PatternFlags::DOT_ALL,
            'u' => PatternFlags::UNICODE,
            _ => PatternFlags::empty(),
         }
   })
}

fn compile(text: &str) -> Vec<Compiled> {
   logic::parse(text)
      .into_iter()
      .filter_map(|rule| match rule.found {
         Match::Text(plain) => Some(Compiled { plain: Some(plain), pattern: None, warning: rule.warning }),
         Match::Pattern { source, flags: letters } => Pattern::parse(&source, flags(&letters))
            .inspect_err(|err| write(Level::Info, &format!("hc-custom-send-warnings: skipped /{source}/: {err}")))
            .ok()
            .map(|pattern| Compiled { plain: None, pattern: Some(pattern), warning: rule.warning }),
      })
      .collect()
}

fn load(options: &Options) {
   let rules = compile(&options.rules);
   STATE.with_borrow_mut(|state| {
      state.hook = if rules.is_empty() { None } else { state.hook.take().or_else(|| Some(hook_send(0))) };
      state.rules = rules;
   });
}

/// The warning of the first rule `text` matches.
fn warning(text: &str) -> Option<String> {
   STATE.with_borrow(|state| {
      state
         .rules
         .iter()
         .find(|rule| match (&rule.plain, &rule.pattern) {
            (Some(plain), _) => logic::contains(text, plain),
            (None, Some(pattern)) => !pattern.find(text).is_empty(),
            (None, None) => false,
         })
         .map(|rule| rule.warning.clone())
   })
}

fn button(tag: u32, label: &str, style: ButtonStyle) -> Result<Node, UiError> {
   Node::create(tag, &Component::Button(Button { label: label.to_owned(), icon: None, style, active: false, disabled: false }))
}

fn text(value: &str, style: TextStyle) -> Result<Node, UiError> {
   Node::create(DIALOG, &Component::Text(Text { value: value.to_owned(), style, color: None }))
}

fn show() {
   let Some((message, warning)) = STATE.with_borrow(|state| state.held.as_ref().map(|held| (held.text.clone(), held.warning.clone()))) else {
      return;
   };
   let built = (|| -> Result<(Node, Node), UiError> {
      let root = Node::create(DIALOG, &Component::Column(Stack { gap: Space::Sm, align: Align::Start, wrap: false }))?;
      root.insert(&text(&warning, TextStyle::Label)?, None);
      root.insert(&text(&logic::preview(&message, PREVIEW), TextStyle::Body)?, None);
      let footer = Node::create(DIALOG, &Component::Row(Stack { gap: Space::Sm, align: Align::End, wrap: false }))?;
      footer.insert(&button(CANCEL, "Cancel", ButtonStyle::Secondary)?, None);
      footer.insert(&button(SEND, "Send anyway", ButtonStyle::Danger)?, None);
      Ok((root, footer))
   })();
   let dialog = Dialog {
      title:    "Send this message?".to_owned(),
      subtitle: Some("Send anyway posts it as plain text".to_owned()),
      size:     DialogSize::Small,
   };
   match built.and_then(|(root, footer)| open_dialog(&dialog, &root, Some(&footer))) {
      Ok(mounted) => STATE.with_borrow_mut(|state| {
         if let Some(held) = &mut state.held {
            held._dialog = Some(mounted);
         }
      }),
      Err(err) => {
         STATE.with_borrow_mut(|state| state.held = None);
         copy(&message);
         toast(&format!("{warning} Not sent; the text is copied. ({})", err.name()));
      },
   }
}

async fn send_anyway() {
   let Some(held) = STATE.with_borrow_mut(|state| state.held.take()) else {
      return;
   };
   STATE.with_borrow_mut(|state| state.bypass = Some(held.text.clone()));
   let request = Write {
      method: WriteMethod::Post,
      path:   format!("/channels/{}/messages", held.channel),
      body:   Some(format!("{{\"content\":{}}}", quote(&held.text))),
   };
   let sent = post(request).await;
   STATE.with_borrow_mut(|state| state.bypass = None);
   match sent {
      Ok(response) if (200..300).contains(&response.status) => {},
      Ok(response) => {
         copy(&held.text);
         toast(&format!("Discord did not take it ({}). The text is copied.", response.status));
      },
      Err(err) => {
         copy(&held.text);
         toast(&format!("Could not send ({}). The text is copied.", err.name()));
      },
   }
}

fn cancel() {
   if let Some(held) = STATE.with_borrow_mut(|state| state.held.take()) {
      copy(&held.text);
      toast("Not sent. The text is copied.");
   }
}

struct CustomSendWarnings;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [messages, discord_write],
   description: "Ask before sending messages that match your own text or regex rules",
   version: "0.1.0",
   author: "HaloCord (from TestCord's CustomSendWarnings by RoScripter999)",
)]
impl Plugin for CustomSendWarnings {
   async fn init() -> Result<(), String> {
      load(&Options::load());
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, options: Options) {
      load(&options);
   }

   fn send(_tag: u32, text: String, place: Place) -> Verdict {
      if STATE.with_borrow(|state| state.bypass.as_deref() == Some(text.as_str())) {
         return Verdict::Keep;
      }
      let Some(channel) = place.channel else {
         return Verdict::Keep;
      };
      let Some(warning) = warning(&text) else {
         return Verdict::Keep;
      };
      let already = STATE.with_borrow_mut(|state| {
         if state.held.is_some() {
            state.later.push(text);
            return true;
         }
         state.held = Some(Held { text, channel, warning, _dialog: None });
         false
      });
      defer(if already { LATER } else { SHOW }, 0);
      Verdict::Drop
   }

   async fn deferred(tag: u32, _run: u64) {
      if tag == SHOW {
         show();
         return;
      }
      for text in STATE.with_borrow_mut(|state| std::mem::take(&mut state.later)) {
         copy(&text);
         toast("A warning is already open, so that message was not sent. Its text is copied.");
      }
   }

   async fn ui_event(tag: u32, event: ui_handler::Event, _place: Place) {
      match (tag, event) {
         (SEND, ui_handler::Event::Press) => send_anyway().await,
         (CANCEL, ui_handler::Event::Press) | (DIALOG, ui_handler::Event::Dismissed) => cancel(),
         _ => {},
      }
   }
}
