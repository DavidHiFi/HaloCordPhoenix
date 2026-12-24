//! TestCord's Jumpscare: a rare picture and sound when you open a channel.

mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler::Event as UiEvent;
use sunbird::plugin::{
   host::{
      defer,
      now,
      sleep,
   },
   http::{
      Method,
      Request,
      fetch,
   },
   log::{
      Level,
      write,
   },
   types::Place,
   ui::{
      Align,
      Component,
      Dialog,
      DialogSize,
      Image,
      Mounted,
      Node,
      Space,
      Stack,
      UiError,
      open_dialog,
      play_sound,
   },
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "imageSource",
      title = "Image source",
      description = "Sets the image url of the jumpscare",
      default = "https://github.com/Equicord/Equibored/blob/main/icons/jumpscare/troll.gif?raw=true"
   )]
   image_source: String,
   #[setting(
      key = "audioSource",
      title = "Audio source",
      description = "Sets the audio url of the jumpscare. Must be a WAV file of at most 4 MiB",
      default = "https://github.com/Equicord/Equibored/raw/main/sounds/jumpscare/trollolol.mp3?raw=true"
   )]
   audio_source: String,
   #[setting(
      key = "chance",
      title = "Chance",
      description = "The chance of a jumpscare happening (1 in X so: 100 = 1/100 or 1%, 50 = 1/50 or 2%, etc.)",
      default = 1000.0
   )]
   chance:       f64,
}

const ROOT: u32 = 1;
const CLOSE: u32 = 2;
/// How big the picture shows.
const SIZE: u32 = 640;

#[derive(Default)]
struct State {
   channel: Option<u64>,
   shown:   Option<Mounted>,
   /// The sound and the link it came from, fetched once.
   sound:   Option<(String, Option<Vec<u8>>)>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

async fn sound(url: &str) -> Option<Vec<u8>> {
   if let Some(cached) = STATE.with_borrow(|state| state.sound.as_ref().filter(|(from, _)| from == url).map(|(_, bytes)| bytes.clone())) {
      return cached;
   }
   let request = Request { method: Method::Get, url: url.to_owned(), headers: Vec::new(), body: None };
   let bytes = match fetch(request).await {
      Ok(reply) if reply.status == 200 && logic::is_wav(&reply.body) => Some(reply.body),
      Ok(_) => {
         write(Level::Info, "hc-jumpscare: the audio source is not a WAV file, so the jumpscare plays silent");
         None
      },
      Err(err) => {
         write(Level::Info, &format!("hc-jumpscare: no audio: {err:?}"));
         None
      },
   };
   STATE.with_borrow_mut(|state| state.sound = Some((url.to_owned(), bytes.clone())));
   bytes
}

fn picture(url: &str) -> Result<Mounted, UiError> {
   let root = Node::create(ROOT, &Component::Column(Stack { gap: Space::Sm, align: Align::Center, wrap: false }))?;
   root.insert(&Node::create(ROOT, &Component::Image(Image { url: url.to_owned(), width: SIZE, height: SIZE }))?, None);
   open_dialog(&Dialog { title: String::new(), subtitle: None, size: DialogSize::Large }, &root, None)
}

async fn scare() {
   let options = Options::load();
   let audio = options.audio_source.trim();
   let wav = if audio.starts_with("https://") { sound(audio).await } else { None };
   match picture(options.image_source.trim()) {
      Ok(mounted) => STATE.with_borrow_mut(|state| state.shown = Some(mounted)),
      Err(err) => write(Level::Info, &format!("hc-jumpscare: no picture: {}", err.name())),
   }
   let length = wav.as_deref().map_or(logic::SILENT_MS, logic::length_ms);
   if let Some(wav) = wav {
      let _ = play_sound(Some(&wav), 100);
   }
   // The original stays up until its sound ends.
   sleep(length).await;
   STATE.with_borrow_mut(|state| state.shown = None);
}

struct Jumpscare;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [http],
   description: "Adds a configurable chance of jumpscaring you whenever you open a channel. Inspired by Geometry Dash Mega Hack",
   version: "0.1.0",
   author: "HaloCord (from TestCord's Jumpscare by surgedevs)",
   enabled: false,
)]
impl Plugin for Jumpscare {
   async fn init() -> Result<(), String> {
      Ok(())
   }

   async fn place_changed(place: Place) {
      let fire = STATE.with_borrow_mut(|state| {
         let moved = place.channel.is_some() && place.channel != state.channel;
         state.channel = place.channel;
         moved && state.shown.is_none() && logic::roll(now(), Options::load().chance)
      });
      if fire {
         defer(CLOSE, 0);
      }
   }

   async fn deferred(_tag: u32, _id: u64) {
      scare().await;
   }

   async fn ui_event(_tag: u32, event: UiEvent, _place: Place) {
      if matches!(event, UiEvent::Dismissed) {
         STATE.with_borrow_mut(|state| state.shown = None);
      }
   }
}
