mod logic;

use std::cell::RefCell;

use sunbird::plugin::{
   discord::get,
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::sleep,
   http::{
      Method,
      Request,
      fetch,
   },
   json::{
      Kind,
      Value,
   },
   log::{
      Level,
      write,
   },
   ui::{
      current_place,
      host_state,
      play_sound,
   },
};
use sunbird_sdk::Event;

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Quality {
   #[choice(value = "Normal", label = "Normal")]
   Normal,
   #[choice(value = "HD", label = "HD")]
   Hd,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(key = "volume", title = "Volume", description = "How loud the boom is, from 0 to 1", default = 0.5)]
   volume:         f64,
   #[setting(key = "ignoreBots", title = "Ignore bots", description = "Stay silent for bots", default = true)]
   ignore_bots:    bool,
   #[setting(key = "ignoreBlocked", title = "Ignore blocked people", description = "Stay silent for people you blocked", default = true)]
   ignore_blocked: bool,
   #[setting(key = "quality", title = "Quality", description = "Normal plays the MP3, HD the larger WAV", default = Quality::Normal)]
   quality:        Quality,
   #[setting(
      key = "triggerWhenUnfocused",
      title = "Boom while Discord is in the background",
      description = "Play the boom even when another window is in front",
      default = true
   )]
   trigger_when_unfocused: bool,
}

const MESSAGE: u32 = 100;
const REACTION: u32 = 101;
const VOICE_EFFECT: u32 = 102;
const RELATIONSHIP: u32 = 103;
const MP3: &str = "https://github.com/Equicord/Equibored/raw/main/sounds/moyai/moyai.mp3";
const WAV: &str = "https://github.com/Equicord/Equibored/raw/main/sounds/moyai/moyai.wav";
/// Discord relationship type for blocked.
const BLOCKED: u64 = 2;

struct State {
   hooks:   Vec<Subscription>,
   sound:   Option<(&'static str, Vec<u8>)>,
   blocked: Vec<u64>,
   bots:    Vec<(u64, bool)>,
}

thread_local! {
   static STATE: RefCell<State> = const { RefCell::new(State {
      hooks: Vec::new(),
      sound: None,
      blocked: Vec::new(),
      bots: Vec::new(),
   }) };
}

fn snowflake(value: &Value) -> Option<u64> {
   value.text().and_then(|text| text.parse().ok()).or_else(|| value.unsigned())
}

fn name_of(json: &Value, key: &str) -> Option<String> {
   json.get(key).and_then(|inner| inner.text())
}

fn is_blocked(id: Option<u64>) -> bool {
   let Some(id) = id else {
      return false;
   };
   STATE.with_borrow(|state| state.blocked.contains(&id))
}

/// Whether a user is a bot, read once from Discord and kept.
async fn user_is_bot(id: u64) -> bool {
   if let Some(bot) = STATE.with_borrow(|state| state.bots.iter().find(|(held, _)| *held == id).map(|(_, bot)| *bot)) {
      return bot;
   }
   let bot = match get(format!("/users/{id}")).await {
      Ok(reply) if reply.status == 200 => Value::parse(&reply.body)
         .and_then(|json| json.get("bot").and_then(|flag| flag.boolean()))
         .unwrap_or(false),
      _ => false,
   };
   STATE.with_borrow_mut(|state| {
      if state.bots.len() < 64 {
         state.bots.push((id, bot));
      }
   });
   bot
}

/// Loads the boom for `quality` on first use, keeping the last one loaded.
async fn load_sound(quality: Quality) -> Option<Vec<u8>> {
   let url = match quality {
      Quality::Normal => MP3,
      Quality::Hd => WAV,
   };
   if let Some(sound) = STATE.with_borrow(|state| state.sound.as_ref().filter(|(held, _)| *held == url).map(|(_, sound)| sound.clone())) {
      return Some(sound);
   }
   let request = Request { method: Method::Get, url: url.to_owned(), headers: Vec::new(), body: None };
   match fetch(request).await {
      Ok(reply) if (200..300).contains(&reply.status) => {
         STATE.with_borrow_mut(|state| state.sound = Some((url, reply.body.clone())));
         Some(reply.body)
      },
      Ok(reply) => {
         write(Level::Warn, &format!("hc-moyai: the boom answered HTTP {}", reply.status));
         None
      },
      Err(err) => {
         write(Level::Warn, &format!("hc-moyai: the boom could not load ({err:?})"));
         None
      },
   }
}

/// Booms `count` times, spaced as the original spaces them.
async fn boom(count: usize) {
   let options = Options::load();
   let focused = host_state(logic::FOCUS_STATE).ok().flatten();
   if logic::stays_quiet(options.trigger_when_unfocused, focused.as_deref()) {
      return;
   }
   let Some(sound) = load_sound(options.quality).await else {
      return;
   };
   let volume = options.volume.clamp(0.0, 1.0);
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped to 100")]
   let percent = (volume * 100.0).round() as u8;
   for at in 0..count {
      if at > 0 {
         sleep(logic::SPACING_MS).await;
      }
      let _ = play_sound(Some(&sound), percent);
   }
}

/// Seeds the blocked list from Discord's own relationships.
async fn seed_blocked() {
   if let Ok(reply) = get("/users/@me/relationships".to_owned()).await
      && reply.status == 200
      && let Some(list) = Value::parse(&reply.body).filter(|value| value.kind() == Kind::Array)
   {
      let blocked: Vec<u64> = list
         .items()
         .iter()
         .filter(|item| item.get("type").and_then(|kind| kind.unsigned()) == Some(BLOCKED))
         .filter_map(|item| item.get("id").as_ref().and_then(snowflake))
         .collect();
      STATE.with_borrow_mut(|state| state.blocked = blocked);
   }
}

struct Moyai;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway, http, discord_read],
   description: "Plays a moyai boom when a moyai emoji is sent, reacted with, or used as a voice effect in the channel open on screen",
   version: "0.2.1",
   min_sunbird: "2026.12.18.0700",
   author: "HaloCord (from Equicord's Moyai by Megu and Nuckyz)",
   enabled: false,
)]
impl Plugin for Moyai {
   async fn init() -> Result<(), String> {
      let mut hooks = Vec::new();
      for (tag, event) in [
         (MESSAGE, Event::MessageCreate.name()),
         (REACTION, "MESSAGE_REACTION_ADD"),
         (VOICE_EFFECT, "VOICE_CHANNEL_EFFECT_SEND"),
         (RELATIONSHIP, Event::RelationshipAdd.name()),
         (RELATIONSHIP + 1, Event::RelationshipUpdate.name()),
         (RELATIONSHIP + 2, Event::RelationshipRemove.name()),
      ] {
         hooks.push(
            subscribe(tag, event, Filter { channel: None, guild: None, author: None })
               .map_err(|err| err.name().to_owned())?,
         );
      }
      STATE.with_borrow_mut(|state| state.hooks = hooks);
      seed_blocked().await;
      Ok(())
   }

   async fn gateway_event(tag: u32, payload: &Payload) {
      let json = payload.json();
      let options = Options::load();
      match tag {
         x if (RELATIONSHIP..=RELATIONSHIP + 2).contains(&x) => {
            let Some(user) = json.get("id").as_ref().and_then(snowflake) else {
               return;
            };
            let blocked = json.get("type").and_then(|kind| kind.unsigned()) == Some(BLOCKED);
            STATE.with_borrow_mut(|state| {
               if blocked && !state.blocked.contains(&user) {
                  state.blocked.push(user);
               }
               if !blocked {
                  state.blocked.retain(|held| *held != user);
               }
            });
         },
         MESSAGE => {
            if json.get("channel_id").as_ref().and_then(snowflake) != current_place().channel {
               return;
            }
            let Some(author) = json.get("author") else {
               return;
            };
            if options.ignore_bots && author.get("bot").and_then(|flag| flag.boolean()) == Some(true) {
               return;
            }
            if options.ignore_blocked && is_blocked(author.get("id").as_ref().and_then(snowflake)) {
               return;
            }
            let Some(content) = json.get("content").and_then(|value| value.text()) else {
               return;
            };
            let count = logic::count_moyai(&content);
            if count > 0 {
               boom(count).await;
            }
         },
         REACTION => {
            if json.get("channel_id").as_ref().and_then(snowflake) != current_place().channel {
               return;
            }
            let emoji = json.get("emoji").and_then(|emoji| name_of(&emoji, "name")).unwrap_or_default();
            if !logic::is_moyai_name(&emoji) {
               return;
            }
            if options.ignore_bots
               && let Some(user) = json.get("user_id").as_ref().and_then(snowflake)
               && user_is_bot(user).await
            {
               return;
            }
            if options.ignore_blocked && is_blocked(json.get("message_author_id").as_ref().and_then(snowflake)) {
               return;
            }
            boom(1).await;
         },
         VOICE_EFFECT => {
            let emoji = json.get("emoji").and_then(|emoji| name_of(&emoji, "name")).unwrap_or_default();
            if logic::is_moyai_name(&emoji) {
               boom(1).await;
            }
         },
         _ => {},
      }
   }
}
