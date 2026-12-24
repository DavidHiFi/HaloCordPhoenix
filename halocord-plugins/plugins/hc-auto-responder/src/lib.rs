mod logic;

use std::{
   cell::RefCell,
   collections::HashMap,
};

use exports::sunbird::plugin::ui_handler;
use logic::Gate;
use sunbird::plugin::{
   discord::get,
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::{
      current_user,
      defer,
      now,
      sleep,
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
use sunbird_sdk::{
   Event,
   Slot,
};

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Location {
   #[choice(value = "chatbar", label = "Beside the message box")]
   ChatBar,
   #[choice(value = "headerbar", label = "In the title bar")]
   HeaderBar,
   #[choice(value = "channeltoolbar", label = "In the channel header")]
   ChannelToolbar,
   #[choice(value = "disabled", label = "Nowhere")]
   Disabled,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Provider {
   #[choice(value = "groq", label = "Groq (your own key)")]
   Groq,
   #[choice(value = "custom", label = "Another OpenAI-style service")]
   Custom,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "location",
      title = "Where the button goes",
      description = "Beside the message box, in the title bar, in the channel header, or nowhere",
      default = Location::ChatBar
   )]
   location:         Location,
   #[setting(
      key = "isActive",
      title = "Answer for me",
      description = "Let the AI answer your DMs in your style. The button turns this off and on",
      default = false
   )]
   is_active:        bool,
   #[setting(
      key = "talkInServers",
      title = "Answer in servers too",
      description = "Also answer in server chats when someone pings you, replies to you, or keeps a chat the AI is already in",
      default = false
   )]
   talk_in_servers:  bool,
   #[setting(
      key = "provider",
      title = "Service",
      description = "Who writes the answers. Groq has a free tier; get a key at console.groq.com/keys",
      default = Provider::Groq
   )]
   provider:         Provider,
   #[setting(
      key = "groqApiKey",
      title = "Groq key",
      description = "Your own Groq key. Nothing is sent to the AI until you add one",
      default = "",
      secret
   )]
   groq_key:         String,
   #[setting(
      key = "groqModel",
      title = "Groq model",
      description = "The Groq model to use. Empty uses llama-3.3-70b-versatile",
      default = ""
   )]
   groq_model:       String,
   #[setting(
      key = "customBaseUrl",
      title = "Other service address",
      description = "The address before /chat/completions, like https://example.com/v1. Only for the other service",
      default = ""
   )]
   custom_base:      String,
   #[setting(
      key = "customApiKey",
      title = "Other service key",
      description = "The key for the other service. Leave it empty if it needs none",
      default = "",
      secret
   )]
   custom_key:       String,
   #[setting(
      key = "customModel",
      title = "Other service model",
      description = "The model name the other service expects",
      default = ""
   )]
   custom_model:     String,
   #[setting(
      key = "personalInfo",
      title = "About you",
      description = "Name, age, place and anything else the AI may use when it fits the chat",
      default = "",
      multiline
   )]
   personal_info:    String,
   #[setting(
      key = "writingStyle",
      title = "Your writing style",
      description = "How you write, like casual, no capitals, or your own spellings",
      default = "",
      multiline
   )]
   writing_style:    String,
   #[setting(
      key = "customInstructions",
      title = "Custom instructions",
      description = "What the AI should say, or never say",
      default = "",
      multiline
   )]
   instructions:     String,
   #[setting(
      key = "blacklistedWords",
      title = "Off-topic words",
      description = "Words or topics, split by commas, that the AI is told to avoid",
      default = ""
   )]
   blacklisted_words: String,
   #[setting(
      key = "blacklistedUsers",
      title = "Never answer these people",
      description = "User IDs, split by commas. Their messages are left alone",
      default = ""
   )]
   blacklisted_users: String,
   #[setting(
      key = "delayMin",
      title = "Wait at least (seconds)",
      description = "Shortest wait before an answer goes out, so it does not look instant",
      default = 5.0
   )]
   delay_min:        f64,
   #[setting(
      key = "delayMax",
      title = "Wait at most (seconds)",
      description = "Longest wait before an answer goes out",
      default = 12.0
   )]
   delay_max:        f64,
   #[setting(
      key = "realcontext",
      title = "Gather a burst first (seconds)",
      description = "Wait this long after their last message and answer the whole burst at once. 0 answers each message",
      default = 0.0
   )]
   realcontext:      f64,
}

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {
   Button,
   Messages,
   Burst,
   Send,
}

const ICON: &str = concat!(
   r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">"#,
   r#"<rect x="2" y="4" width="20" height="16" rx="2" ry="2"/><line x1="6" y1="8" x2="6" y2="8"/><line x1="10" y1="8" x2="10" y2="8"/><line x1="14" y1="8" x2="14" y2="8"/><line x1="18" y1="8" x2="18" y2="8"/><line x1="6" y1="12" x2="6" y2="12"/><line x1="10" y1="12" x2="10" y2="12"/><line x1="14" y1="12" x2="14" y2="12"/><line x1="18" y1="12" x2="18" y2="12"/><line x1="7" y1="16" x2="7" y2="16"/><line x1="11" y1="16" x2="13" y2="16"/><line x1="17" y1="16" x2="17" y2="16"/></svg>"#
);

#[derive(Clone)]
struct Incoming {
   message: u64,
   author:  u64,
   channel: u64,
   guild:   Option<u64>,
   content: String,
}

struct Outgoing {
   channel:  u64,
   guild:    Option<u64>,
   reply_to: u64,
   author:   u64,
   is_dm:    bool,
   text:     String,
   delay_ms: u64,
}

#[derive(Default)]
struct State {
   _events:       Option<Subscription>,
   button:        Option<(Node, Mounted)>,
   last_message:  u64,
   threads:       HashMap<u64, (u64, u64)>,
   buffers:       HashMap<(u64, u64), (Vec<Incoming>, u64)>,
   bursts:        HashMap<u64, ((u64, u64), u64, u64, Gate)>,
   outgoing:      HashMap<u64, Outgoing>,
   channel_kinds: HashMap<u64, u64>,
   next_id:       u64,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn look(on: bool) -> Component {
   Component::Button(Button {
      label: if on { "AutoResponder (on)".to_owned() } else { "AutoResponder (off)".to_owned() },
      icon: Some(if matches!(Options::load().location, Location::HeaderBar | Location::ChannelToolbar) {
         // The header bar draws only Discord's own icons.
         Icon::Mana("Robot".to_owned())
      } else {
         Icon::Svg(ICON.to_owned())
      }),
      style: ButtonStyle::Icon,
      active: on,
      disabled: false,
   })
}

/// The title bar is where HaloCord put header buttons. A Sunbird without that row has the channel
/// header.
fn attach(slot: Slot, title_bar: bool, node: &Node) -> Result<Mounted, sunbird::plugin::ui::UiError> {
   if title_bar && let Ok(mounted) = mount("title-bar", node) {
      return Ok(mounted);
   }
   mount(slot.name(), node)
}

fn sync_button(location: Location, on: bool) {
   STATE.with_borrow_mut(|state| {
      state.button = None;
      let slot = match location {
         Location::ChatBar => Slot::ComposerActions,
         Location::HeaderBar | Location::ChannelToolbar => Slot::HeaderActions,
         Location::Disabled => return,
      };
      let made = Node::create(Hook::Button.into(), &look(on))
         .map_err(|err| err.name().to_owned())
         .and_then(|node| attach(slot, matches!(location, Location::HeaderBar), &node).map(|mounted| (node, mounted)).map_err(|err| err.name().to_owned()));
      match made {
         Ok(button) => state.button = Some(button),
         Err(err) => write(Level::Info, &format!("hc-auto-responder: no button: {err}")),
      }
   });
}

fn refresh_button(on: bool) {
   STATE.with_borrow(|state| {
      if let Some((node, _)) = &state.button {
         let _ = node.update(&look(on));
      }
   });
}

/// The address, key and model for the chosen service, or why it cannot be asked yet.
fn service(options: &Options) -> Result<(String, String, String), String> {
   match options.provider {
      Provider::Groq => {
         if options.groq_key.trim().is_empty() {
            return Err("Add your Groq key in AutoResponder's settings first.".to_owned());
         }
         let model = options.groq_model.trim();
         Ok((
            logic::endpoint("https://api.groq.com/openai/v1"),
            options.groq_key.trim().to_owned(),
            if model.is_empty() { "llama-3.3-70b-versatile".to_owned() } else { model.to_owned() },
         ))
      },
      Provider::Custom => {
         let base = options.custom_base.trim();
         if !base.starts_with("https://") && !base.starts_with("http://") {
            return Err("Add the other service's address in AutoResponder's settings first.".to_owned());
         }
         if options.custom_model.trim().is_empty() {
            return Err("Add the other service's model in AutoResponder's settings first.".to_owned());
         }
         Ok((
            logic::endpoint(base),
            options.custom_key.trim().to_owned(),
            options.custom_model.trim().to_owned(),
         ))
      },
   }
}

async fn channel_kind(channel: u64) -> Option<u64> {
   if let Some(kind) = STATE.with_borrow(|state| state.channel_kinds.get(&channel).copied()) {
      return Some(kind);
   }
   let response = get(format!("/channels/{channel}")).await.ok()?;
   if response.status != 200 {
      return None;
   }
   let kind = Json::parse(&response.body)?.get("type")?.unsigned()?;
   STATE.with_borrow_mut(|state| {
      state.channel_kinds.insert(channel, kind);
   });
   Some(kind)
}

/// The last 15 messages in the channel as prompt lines, oldest first.
async fn history(channel: u64, me: u64, friend: u64) -> String {
   let Ok(response) = get(format!("/channels/{channel}/messages?limit=15")).await else {
      return String::new();
   };
   if response.status != 200 {
      return String::new();
   }
   let Some(page) = Json::parse(&response.body) else {
      return String::new();
   };
   let mut lines: Vec<(String, String)> = Vec::new();
   for message in page.items().into_iter().rev() {
      let author = message.get("author");
      let author_id = author
         .as_ref()
         .and_then(|user| user.get("id"))
         .and_then(|id| id.text().and_then(|text| text.parse().ok()).or_else(|| id.unsigned()))
         .unwrap_or_default();
      let who = if author_id == me {
         "ME".to_owned()
      } else if author_id == friend {
         "FRIEND".to_owned()
      } else {
         author
            .and_then(|user| user.get("username"))
            .and_then(|name| name.text())
            .unwrap_or_else(|| "OTHER".to_owned())
      };
      let content = message.get("content").and_then(|text| text.text()).unwrap_or_default();
      lines.push((who, content));
   }
   logic::format_history(&lines)
}

async fn chat(prompt: &str, options: &Options) -> Result<String, String> {
   let (url, key, model) = service(options)?;
   let mut headers = vec![
      ("Accept".to_owned(), "application/json".to_owned()),
      ("Content-Type".to_owned(), "application/json".to_owned()),
   ];
   if !key.is_empty() {
      headers.push(("Authorization".to_owned(), format!("Bearer {key}")));
   }
   let request = Request {
      method: Method::Post,
      url,
      headers,
      body: Some(logic::chat_body(&model, prompt, 0.7, 500).into_bytes()),
   };
   let reply = fetch(request)
      .await
      .map_err(|err| format!("the service could not be reached ({err:?})"))?;
   let text = String::from_utf8_lossy(&reply.body);
   let json = Json::parse(&text);
   if !(200..300).contains(&reply.status) {
      let why = json
         .as_ref()
         .and_then(|json| json.get("error"))
         .and_then(|error| error.get("message").and_then(|message| message.text()))
         .unwrap_or_default();
      return Err(match reply.status {
         401 | 403 => "the service turned the key down. Check AutoResponder's settings".to_owned(),
         429 => "the service says too many questions; wait a moment".to_owned(),
         status if why.is_empty() => format!("the service answered {status}"),
         status => format!("the service answered {status}: {why}"),
      });
   }
   let answer = json
      .as_ref()
      .and_then(|json| json.get("choices"))
      .and_then(|choices| choices.items().into_iter().next())
      .and_then(|choice| choice.get("message"))
      .and_then(|message| message.get("content"))
      .and_then(|content| content.text())
      .filter(|answer| logic::usable_reply(answer))
      .ok_or_else(|| "the service sent no usable answer".to_owned())?;
   Ok(answer)
}

async fn respond(latest: Incoming, burst: Vec<String>, gate: Gate) {
   let options = Options::load();
   if let Err(why) = service(&options) {
      toast(&why);
      return;
   }
   let Some(me) = current_user() else {
      return;
   };
   let latest_text = if burst.is_empty() {
      latest.content.clone()
   } else {
      burst.join("\n")
   };
   let history_text = history(latest.channel, me, latest.author).await;
   let prompt = logic::prompt(
      &options.personal_info,
      &options.writing_style,
      &options.instructions,
      &options.blacklisted_words,
      &history_text,
      &latest_text,
      gate,
   );
   let answer = match chat(&prompt, &options).await {
      Ok(answer) => answer,
      Err(why) => {
         write(Level::Warn, &format!("hc-auto-responder: {why}"));
         return;
      },
   };
   let typing = Write {
      method: WriteMethod::Post,
      path: format!("/channels/{}/typing", latest.channel),
      body: None,
   };
   let _ = send(typing).await;
   let delay = logic::send_delay_ms(options.delay_min, options.delay_max, now() ^ latest.channel, answer.len());
   let id = STATE.with_borrow_mut(|state| {
      state.next_id += 1;
      state.next_id
   });
   STATE.with_borrow_mut(|state| {
      state.outgoing.insert(
         id,
         Outgoing {
            channel: latest.channel,
            guild: latest.guild,
            reply_to: latest.message,
            author: latest.author,
            is_dm: matches!(gate, Gate::Direct),
            text: answer,
            delay_ms: delay,
         },
      );
   });
   defer(Hook::Send.into(), id);
}

async fn deliver(id: u64) {
   let Some(outgoing) = STATE.with_borrow(|state| state.outgoing.get(&id).map(|out| out.delay_ms)) else {
      return;
   };
   sleep(outgoing.min(3_600_000) as u32).await;
   let Some(outgoing) = STATE.with_borrow_mut(|state| state.outgoing.remove(&id)) else {
      return;
   };
   if !Options::load().is_active {
      return;
   }
   let body = if outgoing.is_dm {
      logic::plain_body(&outgoing.text)
   } else {
      logic::reply_body(&outgoing.text, outgoing.reply_to, outgoing.channel, outgoing.guild)
   };
   let request = Write {
      method: WriteMethod::Post,
      path: format!("/channels/{}/messages", outgoing.channel),
      body: Some(body),
   };
   match send(request).await {
      Ok(response) if (200..300).contains(&response.status) => {
         if !outgoing.is_dm {
            STATE.with_borrow_mut(|state| {
               state.threads.insert(outgoing.channel, (outgoing.author, now()));
            });
         }
      },
      Ok(response) => write(Level::Warn, &format!("hc-auto-responder: Discord refused an answer ({})", response.status)),
      Err(err) => write(Level::Warn, &format!("hc-auto-responder: answer failed: {}", err.name())),
   }
}

struct AutoResponder;

#[sunbird_sdk::plugin(
   tags: Hook,
   settings: Options,
   grants: [gateway, discord_read, discord_write, http],
   description: "Answers your DMs and server pings for you, in your style, using an AI service",
   version: "0.1.2",
   author: "HaloCord (from TestCord's AutoResponder)",
   enabled: false,
)]
impl Plugin for AutoResponder {
   async fn init() -> Result<(), String> {
      let options = Options::load();
      let events = subscribe(
         Hook::Messages.into(),
         Event::MessageCreate.name(),
         Filter { channel: None, guild: None, author: None },
      )
      .map_err(|err| err.name().to_owned())?;
      STATE.with_borrow_mut(|state| state._events = Some(events));
      sync_button(options.location, options.is_active);
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      match key {
         OptionsKey::Location => sync_button(options.location, options.is_active),
         OptionsKey::IsActive => refresh_button(options.is_active),
         _ => {},
      }
   }

   async fn ui_event(tag: Hook, event: ui_handler::Event, _place: Place) {
      if !matches!((tag, event), (Hook::Button, ui_handler::Event::Press)) {
         return;
      }
      let options = Options::load();
      let on = !options.is_active;
      if on && let Err(why) = service(&options) {
         toast(&why);
         return;
      }
      if settings::set("isActive", &SettingValue::Switch(on)) {
         refresh_button(on);
         toast(if on {
            "AutoResponder on. New DMs get an AI answer in your style"
         } else {
            "AutoResponder off"
         });
      }
   }

   async fn gateway_event(_tag: Hook, payload: &Payload) {
      let options = Options::load();
      if !options.is_active {
         return;
      }
      let Some(message) = payload.message() else {
         return;
      };
      let (Some(message_id), Some(channel), Some(author_user)) = (message.id(), message.channel(), message.author()) else {
         return;
      };
      let Some(author) = author_user.id() else {
         return;
      };
      let Some(me) = current_user() else {
         return;
      };
      if author == me {
         return;
      }
      if logic::id_list(&options.blacklisted_users).contains(&author) {
         return;
      }
      if STATE.with_borrow(|state| state.last_message) == message_id {
         return;
      }
      let guild = message.guild();
      let is_dm = match guild {
         Some(_) => false,
         None => channel_kind(channel).await == Some(1),
      };
      let content = message.content().unwrap_or_default();
      let mention = content.contains(&format!("<@{me}>"))
         || content.contains(&format!("<@!{me}>"))
         || message
            .json()
            .get("mentions")
            .map(|list| list.items())
            .unwrap_or_default()
            .iter()
            .any(|user| {
               user.get("id")
                  .and_then(|id| id.text().and_then(|text| text.parse().ok()).or_else(|| id.unsigned()))
                  == Some(me)
            });
      let replied_to_me = message
         .referenced()
         .and_then(|referenced| referenced.author())
         .and_then(|user| user.id())
         == Some(me);
      let followup_fresh = STATE.with_borrow(|state| {
         state
            .threads
            .get(&channel)
            .is_some_and(|(user, at)| *user == author && now().saturating_sub(*at) < 600_000)
      });
      let gate = logic::gate(is_dm, options.talk_in_servers, mention, replied_to_me, followup_fresh);
      if matches!(gate, Gate::Skip) {
         return;
      }
      STATE.with_borrow_mut(|state| state.last_message = message_id);
      let incoming = Incoming {
         message: message_id,
         author,
         channel,
         guild,
         content,
      };
      let wait_secs = options.realcontext.max(0.0);
      if wait_secs <= 0.0 {
         respond(incoming, Vec::new(), gate).await;
         return;
      }
      let key = (channel, author);
      let (generation, burst_id) = STATE.with_borrow_mut(|state| {
         let slot = state.buffers.entry(key).or_insert_with(|| (Vec::new(), 0));
         slot.0.push(incoming.clone());
         slot.1 += 1;
         let generation = slot.1;
         state.next_id += 1;
         let burst = state.next_id;
         state.bursts.insert(burst, (key, generation, (wait_secs * 1000.0) as u64, gate));
         (generation, burst)
      });
      let _ = generation;
      defer(Hook::Burst.into(), burst_id);
   }

   async fn deferred(tag: Hook, id: u64) {
      match tag {
         Hook::Burst => {
            let Some((key, generation, wait_ms, gate)) = STATE.with_borrow(|state| state.bursts.get(&id).copied()) else {
               return;
            };
            sleep(wait_ms.min(3_600_000) as u32).await;
            let taken = STATE.with_borrow_mut(|state| {
               state.bursts.remove(&id);
               match state.buffers.remove(&key) {
                  Some((messages, current)) if current == generation => Some(messages),
                  other => {
                     if let Some(entry) = other {
                        state.buffers.insert(key, entry);
                     }
                     None
                  },
               }
            });
            let Some(messages) = taken else {
               return;
            };
            let Some(latest) = messages.last().cloned() else {
               return;
            };
            let gate = if latest.guild.is_none() { Gate::Direct } else { gate };
            let burst: Vec<String> = messages.iter().map(|incoming| incoming.content.clone()).collect();
            if Options::load().is_active {
               respond(latest, burst, gate).await;
            }
         },
         Hook::Send => deliver(id).await,
         _ => {},
      }
   }
}
