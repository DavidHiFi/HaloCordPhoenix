mod logic;

use std::{
   cell::RefCell,
   collections::{
      HashMap,
      VecDeque,
   },
};

use exports::sunbird::plugin::{
   messages_handler::Verdict,
   ui_handler,
};
use sunbird::plugin::{
   discord_write::{
      Write,
      WriteMethod,
      send as post,
   },
   entities::Message,
   host::defer,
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
   types::{
      Icon,
      Place,
   },
   ui::{
      Action,
      Button,
      ButtonStyle,
      Choice,
      Component,
      Decorator,
      MessageAction,
      Mounted,
      Node,
      Piece,
      Rendered,
      add_message_action,
      copy,
      decorate,
      mount,
      toast,
   },
};
use sunbird_sdk::{
   Decoration,
   Slot,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(key = "receivedInput", title = "Translate others from", description = "Language code of messages you read, or auto", default = "auto")]
   received_from: String,
   #[setting(key = "receivedOutput", title = "Translate others into", description = "Language code to read messages in, like en or de", default = "en")]
   received_to:   String,
   #[setting(key = "sentInput", title = "Translate yours from", description = "Language code you write in, or auto", default = "auto")]
   sent_from:     String,
   #[setting(key = "sentOutput", title = "Translate yours into", description = "Language code your sent messages go out in", default = "en")]
   sent_to:       String,
   #[setting(
      key = "autoTranslate",
      title = "Translate what you send",
      description = "Start with your messages translated before they go out. The button flips it until restart",
      default = false
   )]
   auto:          bool,
   #[setting(key = "native", title = "Native style", description = "Lower case, with no full stops or commas, so it reads like a quick native message", default = true)]
   native:        bool,
   #[setting(key = "button", title = "Show the button", description = "Put an auto-translate toggle next to the message box", default = true)]
   button:        bool,
   #[setting(
      key = "announce",
      title = "Say when it changes",
      description = "Show a toast when the button turns translating on or off",
      default = true
   )]
   announce:      bool,
   #[setting(key = "kept", title = "Lines kept", description = "How many translated lines stay under messages, from 10 to 1000", default = 200.0)]
   kept:          f64,
}

const TRANSLATE: u32 = 1;
const DISMISS: u32 = 2;
const LINE: u32 = 3;
const BUTTON: u32 = 4;
const SEND: u32 = 5;
const LATER: u32 = 6;

const ICON: &str = concat!(
   r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" "#,
   r#"stroke-linecap="round" stroke-linejoin="round"><path d="M4 5h8M8 3v2M6 5c0 4 3 7 6 8M10 5c0 4-3 8-6 9"/>"#,
   r#"<path d="M13 21l4-9 4 9M14.5 18h5"/></svg>"#
);

struct Waiting {
   channel: u64,
   text:    String,
}

#[derive(Default)]
struct State {
   auto:     bool,
   lines:    HashMap<u64, String>,
   order:    VecDeque<u64>,
   waiting:  VecDeque<Waiting>,
   button:   Option<(Node, Mounted)>,
   line:     Option<Decorator>,
   _actions: Vec<Action>,
   _send:    Option<SendHook>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn kept(options: &Options) -> usize {
   if options.kept.is_finite() { options.kept.clamp(10.0, 1000.0) as usize } else { 200 }
}

fn look(auto: bool) -> Component {
   Component::Button(Button {
      label:    if auto { "Translating what you send".to_owned() } else { "Translate what you send".to_owned() },
      icon:     Some(Icon::Svg(ICON.to_owned())),
      style:    ButtonStyle::Icon,
      active:   auto,
      disabled: false,
   })
}

fn show_button(wanted: bool) {
   STATE.with_borrow_mut(|state| {
      if !wanted {
         state.button = None;
         return;
      }
      if state.button.is_some() {
         return;
      }
      if let Ok(node) = Node::create(BUTTON, &look(state.auto))
         && let Ok(mounted) = mount(Slot::ComposerActions.name(), &node)
      {
         state.button = Some((node, mounted));
      }
   });
}

/// The translation and the language Google found, or an error line.
async fn translate(from: &str, to: &str, text: &str, native: bool) -> Result<(String, String), String> {
   let request = Request { method: Method::Get, url: logic::google_url(from, to, text), headers: Vec::new(), body: None };
   let response = fetch(request).await.map_err(|err| format!("{err:?}"))?;
   if !(200..300).contains(&response.status) {
      return Err(format!("Google Translate said {}", response.status));
   }
   let body = String::from_utf8_lossy(&response.body).into_owned();
   let json = Value::parse(&body).ok_or("Google Translate sent something unreadable")?;
   let source = json.get("src").and_then(|src| src.text()).unwrap_or_default();
   let joined: String = json
      .get("sentences")
      .map(|sentences| sentences.items().into_iter().filter_map(|sentence| sentence.get("trans")?.text()).collect())
      .unwrap_or_default();
   if joined.is_empty() {
      return Err("Google Translate sent no text".to_owned());
   }
   Ok((if native { logic::native(&joined) } else { joined }, source))
}

fn invalidate(id: u64) {
   STATE.with_borrow(|state| {
      if let Some(line) = &state.line {
         line.invalidate(Some(id));
      }
   });
}

fn row(label: &str) -> Choice {
   Choice { label: label.to_owned(), icon: None, danger: false }
}

struct NativeTranslate;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [http, messages, discord_write],
   enabled: false,
   warning: "Sends the messages you translate, and with auto-translate everything you send, to Google Translate",
   description: "Translates messages in a relaxed native style: lower case, no full stops or commas",
   version: "0.1.0",
   author: "HaloCord (from TestCord's NativeTranslate by x2b)",
)]
impl Plugin for NativeTranslate {
   async fn init() -> Result<(), String> {
      let options = Options::load();
      let mut actions = Vec::new();
      for (tag, label, priority) in [(TRANSLATE, "Translate (native style)", 0), (DISMISS, "Hide translation", -1)] {
         let action = MessageAction { row: row(label), priority, conditional: true, children: Vec::new() };
         actions.push(add_message_action(tag, &action).map_err(|err| err.name().to_owned())?);
      }
      let line = decorate(LINE, Decoration::MessageContent.name(), 0).map_err(|err| err.name().to_owned())?;
      STATE.with_borrow_mut(|state| {
         state.auto = options.auto;
         state._actions = actions;
         state.line = Some(line);
         state._send = Some(hook_send(SEND));
      });
      show_button(options.button);
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      match key {
         OptionsKey::Button => show_button(options.button),
         OptionsKey::Auto => STATE.with_borrow_mut(|state| {
            state.auto = options.auto;
            if let Some((node, _)) = &state.button {
               let _ = node.update(&look(state.auto));
            }
         }),
         OptionsKey::Kept => {
            let most = kept(&options);
            STATE.with_borrow_mut(|state| {
               while state.order.len() > most {
                  if let Some(old) = state.order.pop_front() {
                     state.lines.remove(&old);
                  }
               }
               if let Some(line) = &state.line {
                  line.invalidate(None);
               }
            });
         },
         _ => {},
      }
   }

   async fn ui_event(_tag: u32, event: ui_handler::Event, _place: Place) {
      if !matches!(event, ui_handler::Event::Press) {
         return;
      }
      let auto = STATE.with_borrow_mut(|state| {
         state.auto = !state.auto;
         if let Some((node, _)) = &state.button {
            let _ = node.update(&look(state.auto));
         }
         state.auto
      });
      if Options::load().announce {
         toast(if auto { "Native Translate: translating what you send" } else { "Native Translate: sending as written" });
      }
   }

   fn send(_tag: u32, text: String, place: Place) -> Verdict {
      let Some(channel) = place.channel else {
         return Verdict::Keep;
      };
      if !STATE.with_borrow(|state| state.auto) || !logic::worth_sending(&text) {
         return Verdict::Keep;
      }
      STATE.with_borrow_mut(|state| state.waiting.push_back(Waiting { channel, text }));
      defer(LATER, channel);
      Verdict::Drop
   }

   async fn deferred(_tag: u32, _channel: u64) {
      while let Some(waiting) = STATE.with_borrow_mut(|state| state.waiting.pop_front()) {
         let options = Options::load();
         let translated = translate(&options.sent_from, &options.sent_to, &waiting.text, options.native).await;
         let text = match translated {
            Ok((text, _)) => text,
            Err(err) => {
               copy(&waiting.text);
               toast(&format!("Not sent: {err}. Your message is copied, so you can paste it back"));
               continue;
            },
         };
         let write = Write {
            method: WriteMethod::Post,
            path:   format!("/channels/{}/messages", waiting.channel),
            body:   Some(format!("{{\"content\":{}}}", logic::json_string(&text))),
         };
         match post(write).await {
            Ok(response) if (200..300).contains(&response.status) => {},
            outcome => {
               copy(&waiting.text);
               let why = match outcome {
                  Ok(response) => format!("Discord said {}", response.status),
                  Err(err) => format!("{err:?}"),
               };
               toast(&format!("Not sent ({why}). Your message is copied, so you can paste it back"));
            },
         }
      }
   }

   fn action_visible(tag: u32, message: &Message) -> bool {
      let Some(id) = message.id() else {
         return false;
      };
      match tag {
         TRANSLATE => message.content().is_some_and(|content| !content.trim().is_empty()),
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
      let Some(content) = message.content().filter(|content| !content.trim().is_empty()) else {
         return;
      };
      let options = Options::load();
      let shown = match translate(&options.received_from, &options.received_to, &content, options.native).await {
         Ok((text, source)) => logic::line(&text, &source),
         Err(err) => {
            toast(&format!("Could not translate: {err}"));
            return;
         },
      };
      let most = kept(&options);
      STATE.with_borrow_mut(|state| {
         state.order.retain(|old| *old != id);
         state.order.push_back(id);
         state.lines.insert(id, shown);
         while state.order.len() > most {
            if let Some(old) = state.order.pop_front() {
               state.lines.remove(&old);
            }
         }
      });
      invalidate(id);
   }

   fn render(_tag: u32, id: u64) -> Option<Rendered> {
      let text = STATE.with_borrow(|state| state.lines.get(&id).cloned())?;
      Some(Rendered { pieces: vec![Piece { text, color: None, icons: Vec::new() }], tint: None })
   }
}
