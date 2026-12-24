//! TestCord's MuteAlert: a beep when you talk while muted in a voice call.

mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler::Event as UiEvent;
use sunbird::plugin::{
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
   },
   http::{
      Method,
      Request,
      fetch,
   },
   json::Value,
   log::{
      Level as LogLevel,
      write,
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
      play_sound,
   },
   voice::{
      Level,
      LevelWatch,
      participants,
      state,
      watch_levels,
   },
};
use sunbird_sdk::{
   Event,
   Slot,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "useCustomAudio",
      title = "Use custom audio",
      description = "Play the WAV file from the link below in place of the beep",
      default = false
   )]
   use_custom_audio:  bool,
   #[setting(
      key = "customAudio",
      title = "Custom audio link",
      description = "An https link to a WAV file of at most 4 MiB",
      default = ""
   )]
   custom_audio:      String,
   #[setting(key = "volume", title = "Volume", description = "How loud the alert plays, 0 to 100", default = 100.0)]
   volume:            f64,
   #[setting(
      key = "delay",
      title = "Delay",
      description = "How many seconds to wait before alerting again",
      default = 120.0
   )]
   delay:             f64,
   #[setting(
      key = "alertWhileAlone",
      title = "Alert while alone",
      description = "Alert if muted while alone in a voice channel",
      default = false
   )]
   alert_while_alone: bool,
   #[setting(
      key = "pauseButton",
      title = "Pause button",
      description = "Show a button beside your mic and headphones that pauses and unpauses the alert",
      default = true
   )]
   pause_button:      bool,
}

const LEVELS: u32 = 1;
const CHECK: u32 = 2;
const PAUSE: u32 = 3;
/// Five frames a second is enough to hear speech and costs next to nothing.
const FPS: u32 = 5;

/// The original's mic icon with a bell mark.
const ICON: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none"><rect x="7" y="3" width="6" height="10" rx="3" stroke="currentColor" stroke-width="1.8"/><path d="M5 10a5 5 0 0 0 10 0M10 15v4m-3 1h6" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"/><path d="M19 6v5" stroke="currentColor" stroke-width="2.2" stroke-linecap="round"/><circle cx="19" cy="14.5" r="1.3" fill="currentColor"/></svg>"##;
/// [`ICON`] struck through, for while the alert is paused.
const ICON_PAUSED: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none"><mask id="line"><rect width="24" height="24" fill="#ffffff"/><line x1="22" y1="2" x2="2" y2="22" stroke="#000000" stroke-width="6" stroke-linecap="round"/></mask><g mask="url(#line)"><rect x="7" y="3" width="6" height="10" rx="3" stroke="currentColor" stroke-width="1.8"/><path d="M5 10a5 5 0 0 0 10 0M10 15v4m-3 1h6" stroke="currentColor" stroke-width="1.8" stroke-linecap="round"/><path d="M19 6v5" stroke="currentColor" stroke-width="2.2" stroke-linecap="round"/><circle cx="19" cy="14.5" r="1.3" fill="currentColor"/></g><line x1="22" y1="2" x2="2" y2="22" stroke="currentColor" stroke-width="2" stroke-linecap="round"/></svg>"##;

#[derive(Default)]
struct State {
   hooks:   Vec<Subscription>,
   watch:   Option<LevelWatch>,
   channel: Option<u64>,
   paused:  bool,
   heard:   logic::Heard,
   last:    u64,
   busy:    bool,
   /// The custom sound and the link it came from.
   sound:   Option<(String, Vec<u8>)>,
   button:  Option<(Node, Mounted)>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

fn snowflake(value: &Value) -> Option<u64> {
   value.unsigned().or_else(|| value.text()?.parse().ok())
}

fn field(json: &Value, key: &str) -> Option<u64> {
   json.get(key).and_then(|value| snowflake(&value))
}

/// Watches your mic only while you sit muted in a call, so the rest of the
/// time the plugin does nothing.
fn sync_watch(channel: Option<u64>, muted: bool) {
   STATE.with_borrow_mut(|state| {
      state.channel = channel;
      if channel.is_some() && muted {
         if state.watch.is_none() {
            match watch_levels(LEVELS, FPS, false) {
               Ok(watch) => state.watch = Some(watch),
               Err(err) => write(LogLevel::Info, &format!("hc-mute-alert: no level watch: {}", err.name())),
            }
         }
      } else {
         state.watch = None;
         state.heard = logic::Heard::default();
      }
   });
}

fn look(paused: bool) -> Component {
   Component::Button(Button {
      label:    if paused { "Unpause Mute Alert" } else { "Pause Mute Alert" }.to_owned(),
      icon:     Some(Icon::Svg(if paused { ICON_PAUSED } else { ICON }.to_owned())),
      style:    if paused { ButtonStyle::Danger } else { ButtonStyle::Icon },
      active:   paused,
      disabled: false,
   })
}

fn place_button(show: bool) {
   STATE.with_borrow_mut(|state| state.button = None);
   if !show {
      return;
   }
   let paused = STATE.with_borrow(|state| state.paused);
   let placed = Node::create(PAUSE, &look(paused))
      .and_then(|node| mount(Slot::AccountActions.name(), &node).map(|mounted| (node, mounted)));
   match placed {
      Ok(button) => STATE.with_borrow_mut(|state| state.button = Some(button)),
      Err(err) => write(LogLevel::Info, &format!("hc-mute-alert: no pause button: {}", err.name())),
   }
}

async fn custom_sound(url: &str) -> Option<Vec<u8>> {
   if let Some(bytes) = STATE.with_borrow(|state| {
      state.sound.as_ref().filter(|(from, _)| from == url).map(|(_, bytes)| bytes.clone())
   }) {
      return Some(bytes);
   }
   let request = Request { method: Method::Get, url: url.to_owned(), headers: Vec::new(), body: None };
   match fetch(request).await {
      Ok(reply) if reply.status == 200 && logic::is_wav(&reply.body) => {
         STATE.with_borrow_mut(|state| state.sound = Some((url.to_owned(), reply.body.clone())));
         Some(reply.body)
      },
      Ok(reply) => {
         write(LogLevel::Warn, &format!("hc-mute-alert: the custom sound is not a WAV file (status {})", reply.status));
         None
      },
      Err(err) => {
         write(LogLevel::Warn, &format!("hc-mute-alert: could not fetch the custom sound: {err:?}"));
         None
      },
   }
}

async fn alert() {
   let options = Options::load();
   let channel = STATE.with_borrow(|state| state.channel);
   let Some(channel) = channel else {
      return;
   };
   if !options.alert_while_alone && participants(Some(channel)).await.is_ok_and(|people| people.len() <= 1) {
      return;
   }
   let link = options.custom_audio.trim();
   let custom = if options.use_custom_audio && link.starts_with("https://") { custom_sound(link).await } else { None };
   let wav = custom.unwrap_or_else(logic::beep);
   if let Err(err) = play_sound(Some(&wav), logic::volume(options.volume)) {
      write(LogLevel::Warn, &format!("hc-mute-alert: could not play the alert: {}", err.name()));
   }
}

struct MuteAlert;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [voice, gateway, http],
   description: "Alert if you're talking while muted",
   version: "0.1.0",
   author: "HaloCord (from TestCord's MuteAlert by FawazT)",
   enabled: false,
)]
impl Plugin for MuteAlert {
   async fn init() -> Result<(), String> {
      let mut hooks = Vec::new();
      for event in [Event::VoiceStateUpdate.name(), Event::VoiceStateUpdateBatch.name()] {
         let all = Filter { channel: None, guild: None, author: None };
         if let Ok(hook) = subscribe(0, event, all) {
            hooks.push(hook);
         }
      }
      if hooks.is_empty() {
         return Err("voice events cannot be watched in this build".to_owned());
      }
      STATE.with_borrow_mut(|state| state.hooks = hooks);
      place_button(Options::load().pause_button);
      defer(CHECK, 0);
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      if key == OptionsKey::PauseButton {
         place_button(options.pause_button);
      }
   }

   async fn deferred(_tag: u32, _id: u64) {
      if let Ok(now) = state().await {
         let channel = now.channel.filter(|_| now.connected);
         sync_watch(channel, (now.self_mute || now.muted) && !now.self_deaf);
      }
   }

   async fn gateway_event(_tag: u32, payload: &Payload) {
      let Some(me) = current_user() else {
         return;
      };
      let json = payload.json();
      let states = match json.get("voice_states") {
         Some(list) => list.items(),
         None => vec![json],
      };
      for json in states {
         if field(&json, "user_id") != Some(me) {
            continue;
         }
         let flag = |key: &str| json.get(key).and_then(|value| value.boolean()).unwrap_or(false);
         let muted = (flag("self_mute") || flag("mute")) && !flag("self_deaf") && !flag("deaf");
         sync_watch(field(&json, "channel_id"), muted);
      }
   }

   async fn voice_levels(_tag: u32, levels: Vec<Level>) {
      if levels.is_empty() {
         sync_watch(None, false);
         return;
      }
      let Some(mine) = levels.iter().find(|level| level.mine && !level.from_stream) else {
         return;
      };
      let at = now();
      let delay = logic::delay_ms(Options::load().delay);
      let fire = STATE.with_borrow_mut(|state| {
         let talking = state.heard.frame(mine.speaking || mine.db > logic::TALKING_DB);
         if !talking || state.paused || state.busy || !logic::rested(state.last, at, delay) {
            return false;
         }
         state.last = at;
         state.busy = true;
         true
      });
      if fire {
         alert().await;
         STATE.with_borrow_mut(|state| state.busy = false);
      }
   }

   async fn ui_event(tag: u32, event: UiEvent, _place: Place) {
      if tag != PAUSE || !matches!(event, UiEvent::Press) {
         return;
      }
      STATE.with_borrow_mut(|state| {
         state.paused = !state.paused;
         state.last = 0;
         if let Some((node, _)) = &state.button {
            let _ = node.update(&look(state.paused));
         }
      });
   }
}
