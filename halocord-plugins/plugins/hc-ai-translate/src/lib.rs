mod logic;

use std::{
   cell::RefCell,
   collections::HashMap,
};

use exports::sunbird::plugin::{
   messages_handler::Verdict,
   ui_handler,
};
use sunbird::plugin::{
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   host::{
      defer,
      now,
   },
   http::{
      Method,
      Request,
      fetch,
   },
   json::Value as Json,
   log::{
      Level,
      write,
   },
   messages::{
      SendHook,
      hook_send,
   },
   settings::{
      self,
      Value as SettingValue,
   },
   types::{
      Icon,
      Place,
   },
   ui::{
      Button,
      ButtonStyle,
      Component,
      Mounted,
      Node,
      mount,
      toast,
   },
};
use sunbird_sdk::Slot;

const DEFAULT_PROMPT: &str = "You rewrite outgoing Discord messages in {{target_language}} so they sound like something a real person would send. Keep the meaning, tone, energy, slang, emojis, mentions, URLs, code, and line breaks. If the message is casual, keep it casual. If it is blunt, keep it blunt. Use natural phrasing for that language, not textbook wording. Output only the rewritten message.";

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "model",
      title = "OpenCode Zen model",
      description = "A free OpenCode Zen model name, like big-pickle. Anything that is not a free model falls back to big-pickle. Messages you send are given to OpenCode Zen for translation",
      default = "big-pickle"
   )]
   model:           String,
   #[setting(
      key = "autoTranslate",
      title = "Translate before sending",
      description = "Send your message content to OpenCode Zen and translate it before Discord sends it. The button beside the message box turns this off and on",
      default = false
   )]
   auto_translate:  bool,
   #[setting(
      key = "targetLanguage",
      title = "Translate into",
      description = "The language your messages are rewritten in, like French, Japanese or Chinese (Simplified)",
      default = "Chinese (Simplified)"
   )]
   target_language: String,
   #[setting(
      key = "systemPrompt",
      title = "Instructions for the model",
      description = "Use {{target_language}} where the target language should appear",
      default = DEFAULT_PROMPT,
      multiline
   )]
   system_prompt:   String,
}

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {
   Button,
   Send,
   Translate,
}

const ICON: &str = concat!(
   r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor">"#,
   r#"<path d="M4 4h7v2H8.8c.4 1.5 1.1 2.8 2.1 4 .4-.6.8-1.2 1.1-2h2.1c-.5 1.4-1.1 2.6-2 3.7l1.9 1.9-1.4 1.4-1.8-1.8c-1.2 1.1-2.7 2-4.5 2.8l-.8-1.8c1.5-.7 2.8-1.5 3.8-2.5-1.2-1.4-2-3.3-2.5-5.7H4V4Zm12.5 5h2L22 20h-2.1l-.7-2.2h-3.5L15 20h-2l3.5-11Zm-.2 7h2.3l-1.1-3.7h-.1L16.3 16Z"/></svg>"#
);

struct Pending {
   text:    String,
   place:   Place,
   model:   String,
   target:  String,
   prompt:  String,
   key:     String,
}

#[derive(Default)]
struct State {
   _send:          Option<SendHook>,
   button:         Option<(Node, Mounted)>,
   pending:        HashMap<u64, Pending>,
   queue:          Vec<u64>,
   busy:           bool,
   cache:          HashMap<String, String>,
   rate_limited:   HashMap<String, u64>,
   generation:     u64,
   next_id:        u64,
   active_count:   usize,
   last_toast_ms:  u64,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn look(on: bool, translating: bool) -> Component {
   Component::Button(Button {
      label: if translating {
         "Translating message".to_owned()
      } else if on {
         "Turn off AI outgoing translate".to_owned()
      } else {
         "Turn on AI outgoing translate".to_owned()
      },
      icon: Some(Icon::Svg(ICON.to_owned())),
      style: ButtonStyle::Icon,
      active: on,
      disabled: false,
   })
}

fn refresh_button() {
   let (on, translating) = STATE.with_borrow(|state| (Options::load().auto_translate, state.active_count > 0));
   STATE.with_borrow(|state| {
      if let Some((node, _)) = &state.button {
         let _ = node.update(&look(on, translating));
      }
   });
}

fn sync_button() {
   let options = Options::load();
   STATE.with_borrow_mut(|state| {
      state.button = None;
      let made = Node::create(Hook::Button.into(), &look(options.auto_translate, false))
         .map_err(|err| err.name().to_owned())
         .and_then(|node| mount(Slot::ComposerActions.name(), &node).map(|mounted| (node, mounted)).map_err(|err| err.name().to_owned()));
      match made {
         Ok(button) => state.button = Some(button),
         Err(err) => write(Level::Info, &format!("hc-ai-translate: no button: {err}")),
      }
   });
}

fn rate_limited_ms(model: &str) -> u64 {
   STATE.with_borrow(|state| {
      state
         .rate_limited
         .get(model)
         .map_or(0, |until| until.saturating_sub(now()))
   })
}

fn toast_rate_limited(ms: u64) {
   let at = now();
   let recent = STATE.with_borrow(|state| at.saturating_sub(state.last_toast_ms) < 5000);
   if recent {
      return;
   }
   STATE.with_borrow_mut(|state| state.last_toast_ms = at);
   toast(&logic::rate_limit_line(ms));
}

async fn call_model(pending: &Pending, with_controls: bool) -> Result<String, String> {
   let body = logic::chat_body(&pending.text, &pending.target, &pending.model, &pending.prompt, with_controls);
   let request = Request {
      method: Method::Post,
      url: logic::ENDPOINT.to_owned(),
      headers: vec![
         ("Content-Type".to_owned(), "application/json".to_owned()),
         ("Accept".to_owned(), "application/json".to_owned()),
      ],
      body: Some(body.into_bytes()),
   };
   let reply = fetch(request).await.map_err(|err| format!("the service could not be reached ({err:?})"))?;
   let text = String::from_utf8_lossy(&reply.body).into_owned();
   if reply.status == 429 {
      STATE.with_borrow_mut(|state| {
         state.rate_limited.insert(pending.model.clone(), now() + logic::RATE_LIMIT_MS);
      });
   }
   if !(200..300).contains(&reply.status) {
      return Err(text);
   }
   let json = Json::parse(&text).ok_or_else(|| "no JSON answer".to_owned())?;
   let answer = json
      .get("choices")
      .and_then(|choices| choices.items().into_iter().next())
      .and_then(|choice| choice.get("message"))
      .and_then(|message| message.get("content"))
      .and_then(|content| content.text())
      .ok_or_else(|| "no translated text".to_owned())?;
   let cleaned = logic::strip_reasoning(&answer);
   if cleaned.is_empty() {
      Err("no translated text".to_owned())
   } else {
      Ok(cleaned)
   }
}

async fn translate_one(id: u64) {
   let pending = STATE.with_borrow_mut(|state| state.pending.remove(&id));
   let Some(pending) = pending else {
      return;
   };
   let generation = STATE.with_borrow(|state| state.generation);
   let cache_hit = STATE.with_borrow(|state| state.cache.get(&pending.key).cloned());
   let was_cached = cache_hit.is_some();
   let translated = match cache_hit {
      Some(text) => Some(text),
      None => {
         if let Some(wait) = (rate_limited_ms(&pending.model) > 0).then(|| rate_limited_ms(&pending.model)) {
            toast_rate_limited(wait);
            None
         } else {
            match call_model(&pending, true).await {
               Ok(text) => Some(text),
               Err(err_body) => {
                  if logic::retry_without_controls(&err_body) {
                     match call_model(&pending, false).await {
                        Ok(text) => Some(text),
                        Err(_) => {
                           toast_rate_limited(rate_limited_ms(&pending.model));
                           None
                        },
                     }
                  } else {
                     if rate_limited_ms(&pending.model) > 0 {
                        toast_rate_limited(rate_limited_ms(&pending.model));
                     } else {
                        toast("Translation failed, so the message was not sent.");
                     }
                     None
                  }
               },
            }
         }
      },
   };
   let still_current = STATE.with_borrow(|state| state.generation == generation);
   let Some(text) = translated.filter(|_| still_current) else {
      return;
   };
   if !was_cached {
      STATE.with_borrow_mut(|state| {
         state.cache.insert(pending.key.clone(), text.clone());
      });
   }
   let Some(channel) = pending.place.channel else {
      return;
   };
   let request = Write {
      method: WriteMethod::Post,
      path: format!("/channels/{channel}/messages"),
      body: Some(logic::body(&text)),
   };
   match send(request).await {
      Ok(response) if (200..300).contains(&response.status) => toast("Translated message sent."),
      Ok(response) => write(Level::Warn, &format!("hc-ai-translate: Discord refused the translation ({})", response.status)),
      Err(err) => write(Level::Warn, &format!("hc-ai-translate: posting failed: {}", err.name())),
   }
}

async fn drain() {
   loop {
      let next = STATE.with_borrow_mut(|state| {
         if state.busy {
            return None;
         }
         let id = state.queue.first().copied()?;
         state.queue.remove(0);
         state.busy = true;
         state.active_count += 1;
         Some(id)
      });
      let Some(id) = next else {
         return;
      };
      refresh_button();
      translate_one(id).await;
      STATE.with_borrow_mut(|state| {
         state.busy = false;
         state.active_count = state.active_count.saturating_sub(1);
      });
      refresh_button();
   }
}

struct AiTranslate;

#[sunbird_sdk::plugin(
   tags: Hook,
   settings: Options,
   grants: [messages, discord_write, http],
   description: "Rewrites your outgoing messages in another language with free OpenCode Zen models",
   version: "0.1.2",
   author: "HaloCord (from TestCord's AITranslate)",
   enabled: false,
)]
impl Plugin for AiTranslate {
   async fn init() -> Result<(), String> {
      STATE.with_borrow_mut(|state| state._send = Some(hook_send(Hook::Send.into())));
      sync_button();
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, _options: Options) {
      if matches!(key, OptionsKey::AutoTranslate) {
         refresh_button();
      }
   }

   async fn ui_event(tag: Hook, event: ui_handler::Event, _place: Place) {
      if !matches!((tag, event), (Hook::Button, ui_handler::Event::Press)) {
         return;
      }
      let on = !Options::load().auto_translate;
      if settings::set("autoTranslate", &SettingValue::Switch(on)) {
         refresh_button();
         toast(logic::toggle_label(on));
      }
   }

   fn send(_tag: Hook, text: String, place: Place) -> Verdict {
      let options = Options::load();
      if !logic::should_translate(&text, &options.target_language, options.auto_translate) {
         return Verdict::Keep;
      }
      if place.channel.is_none() {
         return Verdict::Keep;
      }
      let model = logic::configured_model(&options.model);
      if model.is_empty() || options.target_language.trim().is_empty() {
         return Verdict::Keep;
      }
      let wait = rate_limited_ms(&model);
      if wait > 0 {
         toast_rate_limited(wait);
         return Verdict::Drop;
      }
      let key = logic::cache_key(&text, &model, &options.target_language, &options.system_prompt);
      let id = STATE.with_borrow_mut(|state| {
         state.next_id += 1;
         let id = state.next_id;
         state.pending.insert(
            id,
            Pending {
               text: text.clone(),
               place,
               model,
               target: options.target_language.clone(),
               prompt: options.system_prompt.clone(),
               key,
            },
         );
         state.queue.push(id);
         id
      });
      defer(Hook::Translate.into(), id);
      Verdict::Drop
   }

   async fn deferred(tag: Hook, _id: u64) {
      if matches!(tag, Hook::Translate) {
         drain().await;
      }
   }
}
