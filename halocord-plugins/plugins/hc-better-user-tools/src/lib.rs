mod logic;

use std::cell::{
   Cell,
   RefCell,
};

use exports::sunbird::plugin::ui_handler::Event;
use logic::Saved;
use sunbird::plugin::{
   discord::get,
   discord_write::{
      Write,
      WriteMethod,
      command,
      send,
   },
   json::Value,
   log::{
      Level,
      write,
   },
   storage,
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

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "micLoopbackButton",
      title = "Mic test button",
      description = "A button in the account row that plays your mic back to you, without opening \
                     settings",
      default = true
   )]
   mic_button:   bool,
   #[setting(
      key = "deafenWhileTesting",
      title = "Deafen during a call",
      description = "While testing in a call, deafen so you only hear yourself, and undeafen after",
      default = true
   )]
   deafen:       bool,
   #[setting(
      key = "offTheRadarButton",
      title = "Off the radar button",
      description = "A button in the account row that sets you away and hides your game, then \
                     puts both back",
      default = true
   )]
   radar_button: bool,
   #[setting(
      key = "radarStatus",
      title = "Off the radar status",
      description = "The status Off the radar sets: online, idle, dnd or invisible",
      default = "idle"
   )]
   radar_status: String,
   #[setting(
      key = "radarHidesGame",
      title = "Hide your game",
      description = "Off the radar also stops showing the game you play",
      default = true
   )]
   hide_game:    bool,
   #[setting(
      key = "toasts",
      title = "Say when it changes",
      description = "Show a short note when a button turns on or off",
      default = true
   )]
   toasts:       bool,
}

const MIC: u32 = 1;
const RADAR: u32 = 2;
const SAVED: &str = "offTheRadar";
/// The original's MicLoopbackIcon.
const MIC_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none"><rect x="9" y="4" width="6" height="10" rx="3" stroke="currentColor" stroke-width="1.6"/><path d="M7 10a5 5 0 0 0 10 0" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/><path d="M12 15v4m-3 1h6" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/><path d="M6 7c-1.333 1.333-1.333 4.667 0 6m12-6c1.333 1.333 1.333 4.667 0 6" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" stroke-dasharray="2 2"/></svg>"##;
/// [`MIC_SVG`] struck through, as the original draws it while off.
const MIC_SVG_OFF: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none"><mask id="line"><rect width="24" height="24" fill="#ffffff"/><line x1="22" y1="2" x2="2" y2="22" stroke="#000000" stroke-width="6" stroke-linecap="round"/></mask><g mask="url(#line)"><rect x="9" y="4" width="6" height="10" rx="3" stroke="currentColor" stroke-width="1.6"/><path d="M7 10a5 5 0 0 0 10 0" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/><path d="M12 15v4m-3 1h6" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/><path d="M6 7c-1.333 1.333-1.333 4.667 0 6m12-6c1.333 1.333 1.333 4.667 0 6" stroke="currentColor" stroke-width="1.2" stroke-linecap="round" stroke-dasharray="2 2"/></g><line x1="22" y1="2" x2="2" y2="22" stroke="currentColor" stroke-width="2" stroke-linecap="round"/></svg>"##;
/// The original's RadarIcon.
const RADAR_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none"><g stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M11.291 11.295a1 1 0 0 0 .709 1.705v8c2.488 0 4.74 -1.01 6.37 -2.642m1.675 -2.319a8.962 8.962 0 0 0 .955 -4.039h-5"/><path d="M16 9a5 5 0 0 0 -5.063 -1.88m-2.466 1.347a5 5 0 0 0 .53 7.535"/><path d="M20.486 9a9 9 0 0 0 -12.525 -5.032m-2.317 1.675a9 9 0 0 0 3.36 14.852"/></g></svg>"##;
/// [`RADAR_SVG`] struck through, as the original draws it while off.
const RADAR_SVG_OFF: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none"><mask id="line"><rect width="24" height="24" fill="#ffffff"/><line x1="22" y1="2" x2="2" y2="22" stroke="#000000" stroke-width="6" stroke-linecap="round"/></mask><g mask="url(#line)"><g stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M11.291 11.295a1 1 0 0 0 .709 1.705v8c2.488 0 4.74 -1.01 6.37 -2.642m1.675 -2.319a8.962 8.962 0 0 0 .955 -4.039h-5"/><path d="M16 9a5 5 0 0 0 -5.063 -1.88m-2.466 1.347a5 5 0 0 0 .53 7.535"/><path d="M20.486 9a9 9 0 0 0 -12.525 -5.032m-2.317 1.675a9 9 0 0 0 3.36 14.852"/></g></g><line x1="22" y1="2" x2="2" y2="22" stroke="currentColor" stroke-width="2" stroke-linecap="round"/></svg>"##;

#[derive(Default)]
struct State {
   mic:         Option<(Node, Mounted)>,
   radar:       Option<(Node, Mounted)>,
   /// The mic test runs.
   testing:     bool,
   /// The mic test deafened you, so stopping it undeafens.
   deafened:    bool,
   /// Which `set_mic_test` argument shape worked.
   mic_shape:   Option<usize>,
   /// Off the radar is on, with what it changed.
   radar_saved: Option<Saved>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
   static BUSY: Cell<bool> = const { Cell::new(false) };
}

fn note(text: &str) {
   if Options::load().toasts {
      toast(text);
   }
}

fn button(label: &str, svg: &str, active: bool) -> Component {
   Component::Button(Button {
      label: label.to_owned(),
      icon: Some(Icon::Svg(svg.to_owned())),
      style: if active { ButtonStyle::Icon } else { ButtonStyle::Danger },
      active,
      disabled: false,
   })
}

fn mic_button() -> Component {
   let on = STATE.with_borrow(|state| state.testing);
   button("Mic Test Loopback", if on { MIC_SVG } else { MIC_SVG_OFF }, on)
}

fn radar_button() -> Component {
   let on = STATE.with_borrow(|state| state.radar_saved.is_some());
   button(
      if on {
         "Off The Radar (on)"
      } else {
         "Off The Radar (off)"
      },
      if on { RADAR_SVG } else { RADAR_SVG_OFF },
      on,
   )
}

fn place(tag: u32, show: bool, look: &Component) -> Option<(Node, Mounted)> {
   if !show {
      return None;
   }
   Node::create(tag, look)
      .and_then(|node| {
         mount(sunbird_sdk::Slot::AccountActions.name(), &node).map(|mounted| (node, mounted))
      })
      .inspect_err(|err| write(Level::Info, &format!("account row: {}", err.name())))
      .ok()
}

fn place_buttons(options: &Options) {
   STATE.with_borrow_mut(|state| {
      state.mic = None;
      state.radar = None;
   });
   let mic = place(MIC, options.mic_button, &mic_button());
   let radar = place(RADAR, options.radar_button, &radar_button());
   STATE.with_borrow_mut(|state| {
      state.mic = mic;
      state.radar = radar;
   });
}

fn redraw() {
   let (mic, radar) = (mic_button(), radar_button());
   STATE.with_borrow(|state| {
      if let Some((node, _)) = &state.mic {
         let _ = node.update(&mic);
      }
      if let Some((node, _)) = &state.radar {
         let _ = node.update(&radar);
      }
   });
}

/// The first value under any of `keys`, searching nested objects.
fn find(value: &Value, keys: &[&str]) -> Option<Value> {
   for key in keys {
      if let Some(hit) = value.get(key) {
         return Some(hit);
      }
   }
   value
      .entries()
      .iter()
      .find_map(|(_, inner)| find(inner, keys))
}

/// Whether you sit in a call, and whether you are deafened, from Discord's own
/// voice state.
async fn voice() -> (bool, bool) {
   let Some(state) = command("voice_state".to_owned(), "{}".to_owned())
      .await
      .ok()
      .and_then(|text| Value::parse(&text))
   else {
      return (false, false);
   };
   let in_call = find(&state, &["channel_id", "channel"]).is_some_and(|channel| {
      channel.unsigned().is_some()
         || channel.text().is_some_and(|text| !text.is_empty())
         || channel.get("id").is_some()
   });
   let deaf = find(&state, &["self_deaf", "deaf", "deafened"])
      .and_then(|deaf| deaf.boolean())
      .unwrap_or(false);
   (in_call, deaf)
}

async fn set_mic_test(on: bool) -> bool {
   let worked = STATE.with_borrow(|state| state.mic_shape);
   for (shape, args) in logic::mic_args(on, worked) {
      match command("set_mic_test".to_owned(), args).await {
         Ok(_) => {
            STATE.with_borrow_mut(|state| state.mic_shape = Some(shape));
            return true;
         },
         Err(err) => write(Level::Info, &format!("set_mic_test shape {shape}: {err}")),
      }
   }
   false
}

async fn toggle_deaf() -> bool {
   command("toggle_self_deaf".to_owned(), "{}".to_owned())
      .await
      .inspect_err(|err| write(Level::Warn, &format!("toggle_self_deaf: {err}")))
      .is_ok()
}

async fn mic_toggle() {
   if STATE.with_borrow(|state| state.testing) {
      set_mic_test(false).await;
      let deafened = STATE.with_borrow(|state| state.deafened);
      if deafened && voice().await.1 {
         toggle_deaf().await;
      }
      STATE.with_borrow_mut(|state| {
         state.testing = false;
         state.deafened = false;
      });
      note("Mic test loopback disabled");
   } else {
      if !set_mic_test(true).await {
         toast("Failed to start mic test loopback");
         return;
      }
      let (in_call, deaf) = voice().await;
      let deafen =
         logic::deafen_for_test(Options::load().deafen, in_call, deaf) && toggle_deaf().await;
      STATE.with_borrow_mut(|state| {
         state.testing = true;
         state.deafened = deafen;
      });
      note("Mic test loopback enabled");
   }
   redraw();
}

async fn patch_settings(body: String) -> Result<(), String> {
   let reply = send(Write {
      method: WriteMethod::Patch,
      path:   "/users/@me/settings".to_owned(),
      body:   Some(body),
   })
   .await
   .map_err(|err| err.name().to_owned())?;
   if (200..300).contains(&reply.status) {
      Ok(())
   } else {
      Err(format!("status {}", reply.status))
   }
}

async fn current() -> Saved {
   let settings = match get("/users/@me/settings".to_owned()).await {
      Ok(reply) if reply.status == 200 => Value::parse(&reply.body),
      _ => None,
   };
   Saved {
      status:    settings
         .as_ref()
         .and_then(|json| json.get("status"))
         .and_then(|status| status.text()),
      show_game: settings
         .as_ref()
         .and_then(|json| json.get("show_current_game"))
         .and_then(|show| show.boolean()),
   }
}

fn remember(saved: Option<&Saved>) {
   match saved {
      Some(saved) => {
         if let Err(err) = storage::set(SAVED, &logic::saved_json(saved)) {
            write(
               Level::Warn,
               &format!("could not save Off the radar: {err:?}"),
            );
         }
      },
      None => storage::delete(SAVED),
   }
}

fn recall() -> Option<Saved> {
   let json = Value::parse(&storage::get(SAVED)?)?;
   Some(Saved {
      status:    json.get("status").and_then(|status| status.text()),
      show_game: json.get("showGame").and_then(|show| show.boolean()),
   })
}

async fn radar_toggle() {
   let options = Options::load();
   let saved = STATE.with_borrow(|state| state.radar_saved.clone());
   let result = if let Some(saved) = saved {
      let result = match logic::restore_body(&saved) {
         Some(body) => patch_settings(body).await,
         None => Ok(()),
      };
      if result.is_ok() {
         STATE.with_borrow_mut(|state| state.radar_saved = None);
         remember(None);
         note("Off the radar off: status and game put back");
      }
      result
   } else {
      let mut before = current().await;
      if !options.hide_game {
         before.show_game = None;
      }
      let result =
         patch_settings(logic::radar_body(&options.radar_status, options.hide_game)).await;
      if result.is_ok() {
         remember(Some(&before));
         STATE.with_borrow_mut(|state| state.radar_saved = Some(before));
         note("Off the radar on");
      }
      result
   };
   if let Err(err) = result {
      write(Level::Warn, &format!("Off the radar: {err}"));
      toast("Off the radar couldn't change your settings");
   }
   redraw();
}

struct BetterUserTools;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [discord_read, discord_write],
   description: "Adds a mic test button and an Off the radar button to the account row. Off the radar changes the status others see",
   version: "0.1.1",
   author: "SickoHours",
   enabled: false,
)]
impl Plugin for BetterUserTools {
   async fn init() -> Result<(), String> {
      let saved = recall();
      STATE.with_borrow_mut(|state| state.radar_saved = saved);
      place_buttons(&Options::load());
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      if matches!(key, OptionsKey::MicButton | OptionsKey::RadarButton) {
         place_buttons(&options);
      }
   }

   async fn ui_event(tag: u32, event: Event, _place: Place) {
      if !matches!(event, Event::Press) || BUSY.replace(true) {
         return;
      }
      match tag {
         MIC => mic_toggle().await,
         RADAR => radar_toggle().await,
         _ => {},
      }
      BUSY.set(false);
   }
}
