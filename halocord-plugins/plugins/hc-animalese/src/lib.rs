mod logic;

use std::cell::RefCell;

use sunbird::plugin::{
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::now,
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

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Quality {
   #[choice(value = "high", label = "High")]
   High,
   #[choice(value = "med", label = "Medium")]
   Medium,
   #[choice(value = "low", label = "Low")]
   Low,
   #[choice(value = "lowest", label = "Lowest")]
   Lowest,
}

impl Quality {
   /// The Equibored sound folder. The original's Lowest option sends the
   /// value "low", so it hears the Low folder; that is kept here.
   const fn folder(self) -> &'static str {
      match self {
         Self::High => "high",
         Self::Medium => "med",
         Self::Low | Self::Lowest => "low",
      }
   }
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(key = "volume", title = "Volume", description = "How loud the yap is, from 0 to 1", default = 0.5)]
   volume:              f64,
   #[setting(key = "speed", title = "Speed", description = "How fast the yap talks, from 0.5 to 1.5", default = 1.0)]
   speed:               f64,
   #[setting(key = "pitch", title = "Pitch", description = "Pitch multiplier, from 0.75 to 1.5", default = 1.0)]
   pitch:               f64,
   #[setting(
      key = "messageLengthLimit",
      title = "Longest message to yap",
      description = "Messages longer than this many letters stay silent. 0 yaps up to 100",
      default = 50.0
   )]
   message_length:      f64,
   #[setting(
      key = "processOwnMessages",
      title = "Yap my own messages",
      description = "Also yap messages you send yourself",
      default = true
   )]
   own:                 bool,
   #[setting(key = "soundQuality", title = "Sound quality", description = "Which set of letter sounds to load", default = Quality::High)]
   quality:             Quality,
}

const READ: u32 = 100;
const BASE: &str = "https://raw.githubusercontent.com/Equicord/Equibored/main/sounds/animalese";

struct State {
   hooks:  Vec<Subscription>,
   sounds: Vec<Option<Vec<f32>>>,
}

thread_local! {
   static STATE: RefCell<State> = const { RefCell::new(State { hooks: Vec::new(), sounds: Vec::new() }) };
}

fn snowflake(value: &Value) -> Option<u64> {
   value.text().and_then(|text| text.parse().ok()).or_else(|| value.unsigned())
}

fn flag(json: &Value, key: &str) -> bool {
   json.get(key).and_then(|value| value.boolean()).unwrap_or(false)
}

/// Loads the 30 letter sounds at the chosen quality, as the original does
/// at start. A sound that fails to load stays silent for its letters.
async fn load(quality: Quality) {
   let mut sounds = vec![None; logic::SOUNDS];
   for number in 1..=logic::SOUNDS {
      let url = format!("{BASE}/{}/sound{number:02}.wav", quality.folder());
      let request = Request { method: Method::Get, url, headers: Vec::new(), body: None };
      match fetch(request).await {
         Ok(reply) if (200..300).contains(&reply.status) => match logic::decode(&reply.body) {
            Some(wav) => sounds[number - 1] = Some(logic::normalize(&wav)),
            None => write(Level::Warn, &format!("hc-animalese: sound{number:02} is not a readable WAV")),
         },
         Ok(reply) => write(Level::Warn, &format!("hc-animalese: sound{number:02} answered HTTP {}", reply.status)),
         Err(err) => write(Level::Warn, &format!("hc-animalese: sound{number:02} could not load ({err:?})")),
      }
   }
   STATE.with_borrow_mut(|state| state.sounds = sounds);
}

struct Animalese;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway, http],
   description: "Plays an Animalese yap for every new message in the channel open on screen",
   version: "0.1.0",
   author: "HaloCord (from Equicord's Animalese by ryanamay and Mocha)",
   enabled: false,
)]
impl Plugin for Animalese {
   async fn init() -> Result<(), String> {
      let hook = subscribe(
         READ,
         Event::MessageCreate.name(),
         Filter { channel: None, guild: None, author: None },
      )
      .map_err(|err| err.name().to_owned())?;
      STATE.with_borrow_mut(|state| state.hooks = vec![hook]);
      load(Options::load().quality).await;
      Ok(())
   }

   async fn gateway_event(_tag: u32, payload: &Payload) {
      let json = payload.json();
      let nested = json.get("message");
      let message = nested.as_ref().unwrap_or(&json);
      let Some(content) = message.get("content").and_then(|value| value.text()) else {
         return;
      };
      let Some(author) = message.get("author") else {
         return;
      };
      let options = Options::load();
      if flag(&author, "bot") || logic::has_url(&content) || !logic::speakable(&content, options.message_length) {
         return;
      }
      let channel = json
         .get("channel_id")
         .as_ref().and_then(snowflake)
         .or_else(|| message.get("channel_id").as_ref().and_then(snowflake));
      if channel != current_place().channel {
         return;
      }
      let mine = author.get("id").as_ref().and_then(snowflake) == sunbird::plugin::host::current_user();
      if mine && !options.own {
         return;
      }
      let seed = now().wrapping_add(u64::try_from(content.len()).unwrap_or(0));
      let wav = STATE.with_borrow(|state| {
         logic::render(&content, &state.sounds, options.speed, options.pitch, seed).map(|samples| logic::encode(&samples))
      });
      if let Some(wav) = wav {
         let _ = play_sound(Some(&wav), logic::volume_percent(options.volume));
      }
   }
}
