mod logic;

use std::cell::RefCell;
use std::collections::HashMap;

use logic::Trigger;
use sunbird::plugin::{
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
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
      current_place,
      play_sound,
   },
};
use sunbird_sdk::Event;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "triggers",
      title = "Sound triggers",
      description = "A JSON list. Each entry has patterns (words), sound (a link to a wav file), volume (0 to 1) and caseSensitive. Example: [{\"patterns\":[\"hello\"],\"sound\":\"https://example.com/h.wav\",\"volume\":0.5,\"caseSensitive\":false}]",
      default = "[]"
   )]
   triggers:       String,
   #[setting(
      key = "onlyInOpenChat",
      title = "Only the open chat",
      description = "Only play sounds for messages in the chat you are reading, like the original",
      default = true
   )]
   only_open:      bool,
   #[setting(
      key = "ownMessages",
      title = "Your own messages too",
      description = "Play sounds for words in messages you sent yourself",
      default = true
   )]
   own:            bool,
}

struct State {
   hook:  Option<Subscription>,
   cache: HashMap<String, Vec<u8>>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State { hook: None, cache: HashMap::new() });
}

fn triggers(text: &str) -> Vec<Trigger> {
   let Some(list) = Value::parse(text).filter(|value| value.kind() == sunbird::plugin::json::Kind::Array) else {
      return Vec::new();
   };
   list.items()
      .iter()
      .filter_map(|one| {
         let sound = one.get("sound").and_then(|value| value.text())?;
         if sound.trim().is_empty() {
            return None;
         }
         Some(Trigger {
            patterns: one
               .get("patterns")
               .map(|value| value.items().iter().filter_map(|pattern| pattern.text()).collect())
               .unwrap_or_default(),
            sound,
            volume: one.get("volume").and_then(|value| value.number()).unwrap_or(0.5),
            case_sensitive: one.get("caseSensitive").and_then(|value| value.boolean()).unwrap_or(false),
         })
      })
      .collect()
}

async fn sound_bytes(url: &str) -> Option<Vec<u8>> {
   if let Some(bytes) = STATE.with_borrow(|state| state.cache.get(url).cloned()) {
      return Some(bytes);
   }
   match fetch(Request {
      method:  Method::Get,
      url:     url.to_owned(),
      headers: Vec::new(),
      body:    None,
   })
   .await
   {
      Ok(reply) if reply.status == 200 && !reply.body.is_empty() => {
         STATE.with_borrow_mut(|state| {
            state.cache.insert(url.to_owned(), reply.body.clone());
         });
         Some(reply.body)
      },
      Ok(reply) => {
         write(Level::Info, &format!("hc-sound-triggers: {url} said {}", reply.status));
         None
      },
      Err(err) => {
         write(Level::Info, &format!("hc-sound-triggers: {url} failed: {err:?}"));
         None
      },
   }
}

struct SoundTriggers;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway, http],
   description: "Chaotic plugin for mapping words and emoji to sounds",
   version: "0.1.0",
   author: "x2b",
)]
impl Plugin for SoundTriggers {
   async fn init() -> Result<(), String> {
      let hook = subscribe(
         0,
         Event::MessageCreate.name(),
         Filter { channel: None, guild: None, author: None },
      )
      .map_err(|err| format!("message watch: {}", err.name()))?;
      STATE.with_borrow_mut(|state| state.hook = Some(hook));
      Ok(())
   }

   async fn gateway_event(_tag: u32, payload: &Payload) {
      let options = Options::load();
      let json = payload.json();
      let content = json.get("content").and_then(|value| value.text()).unwrap_or_default();
      if content.trim().is_empty() {
         return;
      }
      if options.only_open {
         let channel = payload.channel();
         if channel.is_none() || current_place().channel != channel {
            return;
         }
      }
      let me = sunbird::plugin::host::current_user();
      let author = json.get("author").and_then(|one| one.get("id")).and_then(|one| one.unsigned().or_else(|| one.text()?.parse().ok()));
      if !options.own && author.is_some() && author == me {
         return;
      }
      let list = triggers(&options.triggers);
      for hit in logic::hits(&list, &content) {
         if let Some(bytes) = sound_bytes(&hit.sound).await
            && play_sound(Some(&bytes), logic::percent(hit.volume)).is_err()
         {
            write(Level::Info, &format!("hc-sound-triggers: could not play {}", hit.sound));
         }
      }
   }
}
