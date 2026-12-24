//! StreamEnhancer: Halo's own picture as his Go Live preview, the still people see before they
//! watch. Phoenix uploads a still of the stream with `POST /streams/{key}/preview`; this replaces
//! the picture in that request with the one in "Preview picture". A wasm plugin can't read files,
//! so the native library in `native/` reads and converts it. When the picture can't be read, the
//! stream's own still goes as Phoenix made it.
//!
//! "Raise Go Live's bit rate cap" (off) has the same library hook the media engine's video bit
//! rate limits and lift the most a stream may take to Halo's cap.
//!
//! "Stream picture" puts the Picture panel on a person's right-click menu: brightness, contrast,
//! saturation, hue and warmth for their Go Live, kept per streamer and drawn while you watch
//! them (the newest stream watched, when several are).

mod logic;
mod preview;

use std::{
   cell::{
      Cell,
      RefCell,
   },
   collections::BTreeMap,
};

use exports::sunbird::plugin::{
   discord_write_handler::RequestVerdict,
   ui_handler::Event as UiEvent,
};
use logic::Picture;
use sunbird::plugin::{
   discord::{
      Endpoint,
      Interceptor,
      Method,
      Pattern,
      Request,
      Route,
   },
   discord_write::intercept_requests,
   entities::Body,
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::{
      current_user,
      defer,
   },
   json::{
      Kind,
      Value,
   },
   log::{
      Level,
      write,
   },
   native::{
      call,
      load,
   },
   storage,
   types::{Icon, Place},
   ui::{
      Action,
      Align,
      Button,
      ButtonStyle,
      Checkbox,
      Choice,
      Component,
      Dialog,
      DialogSize,
      MenuAction,
      MenuTarget,
      Mounted,
      Node,
      Slider,
      SliderMark,
      Space,
      Stack,
      Text,
      TextStyle,
      UiError,
      add_menu_action,
      mount,
      open_dialog,
      open_sunbird_settings,
      toast,
   },
};
use sunbird_sdk::Slot;

/// The library's SHA-256, written by `build-native.sh` next to this file.
const SHA256: &str = include_str!("../native.sha256");
/// Never fetched: Sunbird uses the copy saved as `native/<sha256>.so` in its home when its hash
/// matches. Without one it would fetch this URL, which curl rejects as malformed (a bracketed
/// host that is no IPv6 address) before any lookup, proxy or connection.
const URL: &str = "https://[hc-halo-stream]/libhc_halo_stream_native.so";

#[derive(Clone, Copy, sunbird_sdk::Choice)]
enum Cap {
   #[choice(value = "15000", label = "15 Mbit/s")]
   Fifteen,
   #[choice(value = "20000", label = "20 Mbit/s")]
   Twenty,
   #[choice(value = "25000", label = "25 Mbit/s")]
   TwentyFive,
   #[choice(value = "30000", label = "30 Mbit/s")]
   Thirty,
   #[choice(value = "40000", label = "40 Mbit/s")]
   Forty,
   #[choice(value = "50000", label = "50 Mbit/s")]
   Fifty,
}

impl Cap {
   const fn kbps(self) -> u32 {
      match self {
         Self::Fifteen => 15_000,
         Self::Twenty => 20_000,
         Self::TwentyFive => 25_000,
         Self::Thirty => 30_000,
         Self::Forty => 40_000,
         Self::Fifty => 50_000,
      }
   }
}

#[derive(Clone, Copy, sunbird_sdk::Choice)]
enum FrameRate {
   #[choice(value = "0", label = "Discord's own (60)")]
   Discords,
   #[choice(value = "90", label = "90 fps")]
   Ninety,
   #[choice(value = "120", label = "120 fps")]
   OneTwenty,
   #[choice(value = "144", label = "144 fps")]
   OneFortyFour,
   #[choice(value = "165", label = "165 fps")]
   OneSixtyFive,
   #[choice(value = "240", label = "240 fps")]
   TwoForty,
}

impl FrameRate {
   const fn fps(self) -> u32 {
      match self {
         Self::Discords => 0,
         Self::Ninety => 90,
         Self::OneTwenty => 120,
         Self::OneFortyFour => 144,
         Self::OneSixtyFive => 165,
         Self::TwoForty => 240,
      }
   }
}

/// Which codec Go Live sends.
#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Format {
   #[choice(value = "server", label = "Auto: one everyone watching can play")]
   Server,
   #[choice(value = "phoenix", label = "HaloCord's own pick")]
   Phoenix,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "raiseCap",
      title = "Raise Go Live's bit rate cap",
      description = "Lets a stream's video climb past Discord's own 9 Mbit/s (10 at most) to the \
                     cap below, while your connection keeps up. Hooks HaloCord's media engine. \
                     Takes effect on the next stream",
      default = false
   )]
   raise_cap:      bool,
   #[setting(
      key = "streamCap",
      title = "Most video bit rate",
      description = "The most a stream's video may take while the cap is raised",
      default = Cap::Fifty
   )]
   stream_cap:     Cap,
   #[setting(
      key = "encoderCap",
      title = "Lift the encoder's own limit too",
      description = "The video encoder is set up with Discord's 9 Mbit/s apart from the stream's \
                     cap; this lifts it to the cap above as well, while the cap is raised. Takes \
                     effect on the next stream",
      default = true
   )]
   encoder_cap:    bool,
   #[setting(
      key = "frameRate",
      title = "Go Live frame rate",
      description = "When you pick 60 fps in Go Live's menu, stream at this rate instead (your \
                     screen gives at most its refresh rate). Hooks HaloCord's media engine. Takes \
                     effect on the next stream",
      default = FrameRate::Discords
   )]
   frame_rate:     FrameRate,
   #[setting(
      key = "customPreview",
      title = "Custom stream preview",
      description = "Shows the picture below as your stream's preview, the still people see \
                     before they watch, in place of a still of your screen",
      default = false
   )]
   custom_preview: bool,
   #[setting(
      key = "previewPath",
      title = "Preview picture",
      description = "A picture file, made a JPEG at most 1280 by 720. ~ is your home folder. If \
                     it can't be read, your screen's still goes",
      default = ""
   )]
   preview_path:   String,
   #[setting(
      key = "streamPicture",
      title = "Stream picture",
      description = "Adds Stream picture to a person's right-click menu: brightness, contrast, \
                     saturation, hue and warmth for their Go Live, kept per streamer and drawn \
                     while you watch them. Hooks HaloCord's video drawing once a picture is changed",
      default = true
   )]
   stream_picture: bool,
   #[setting(
      key = "cameraCheck",
      title = "Camera check (logs only)",
      description = "Logs where your camera's 720p at 30 fps comes from, each time you turn your \
                     camera on or off in a call: numbers the media engine works the camera's size \
                     out from. Reads HaloCord's media engine, changes nothing",
      default = false
   )]
   camera_check:   bool,
   #[setting(
      key = "streamFormat",
      title = "Stream video format",
      description = "Auto sends the format (AV1, H.265 or H.264) Discord picks for everyone \
                     watching, and switches when someone whose Discord can't play AV1 joins or \
                     leaves, as the official apps do. HaloCord's own pick can keep AV1 for them, \
                     and they see \"failed to start stream\". Hooks HaloCord's media engine",
      default = Format::Server
   )]
   stream_format:  Format,
   #[setting(
      key = "showPanelButton",
      title = "Stream Settings in the account panel",
      description = "Show a shortcut to Stream Settings beside the account controls",
      default = true
   )]
   show_panel_button: bool,
   #[setting(
      key = "showPreviewButton",
      title = "Custom Stream Preview in the account panel",
      description = "Show a picture shortcut while you are sharing your screen",
      default = true
   )]
   show_preview_button: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Request,
   Stream,
   StreamGone,
   Ready,
   Voice,
   Row,
   Draw,
   Dialog,
   /// The panel made again by Reset: a late dismissal of the first never closes the second.
   DialogAgain,
   Brightness,
   Contrast,
   Saturation,
   Hue,
   Warmth,
   Enhance,
   Reset,
   Done,
   Settings,
   StreamCreate,
   PreviewShortcut,
}

// Other handlers keep their fixed SDK tags; dialog controls carry their opening's ID.
enum PluginTag {
   Hook(Hook),
   Preview(preview::DialogEvent),
}

impl TryFrom<u32> for PluginTag {
   type Error = u32;

   fn try_from(raw: u32) -> Result<Self, Self::Error> {
      Hook::try_from(raw).map(Self::Hook).or_else(|raw| {
         preview::DialogEvent::try_from(raw).map(Self::Preview)
      })
   }
}

/// The Picture panel open for one streamer: the slider labels it updates as they move.
struct Open {
   _dialog: Mounted,
   tag:     Hook,
   user:    u64,
   labels:  Vec<(Hook, Node)>,
}

#[derive(Default)]
struct Pictures {
   saved:    BTreeMap<u64, Picture>,
   watching: logic::Watching,
   hooks:    Vec<Subscription>,
   row:      Option<Action>,
   open:     Option<Open>,
   /// What the library was last told (`off` or `m=...`), so an unchanged picture isn't resent.
   drawn:    Option<String>,
}

const PICTURES_KEY: &str = "pictures";

thread_local! {
   static LIBRARY: Cell<Option<u32>> = const { Cell::new(None) };
   /// Whether a load is under way. Only one runs (a second `load` would retire the first's id),
   /// and the one that lands applies the settings as they are then.
   static LOADING: Cell<bool> = const { Cell::new(false) };
   static HOOK: std::cell::RefCell<Option<Interceptor>> = const { std::cell::RefCell::new(None) };
   static PICTURES: RefCell<Pictures> = RefCell::new(Pictures::default());
   /// Whether this account's camera was on at its last voice state, so the camera check logs once
   /// a change.
   static CAMERA_ON: Cell<bool> = const { Cell::new(false) };
   static SETTINGS_BUTTON: RefCell<Option<(Mounted, Node)>> = const { RefCell::new(None) };
}

fn show_settings_button(show: bool) {
   if !show {
      SETTINGS_BUTTON.set(None);
      return;
   }
   if SETTINGS_BUTTON.with_borrow(Option::is_some) {
      return;
   }
   let button = Component::Button(Button {
      label: "Stream Settings".to_owned(),
      icon: Some(Icon::Mana("ScreenArrow".to_owned())),
      style: ButtonStyle::Icon,
      active: false,
      disabled: false,
   });
   match Node::create(Hook::Settings.into(), &button)
      .and_then(|node| Ok((mount(Slot::AccountActions.name(), &node)?, node)))
   {
      Ok(button) => SETTINGS_BUTTON.set(Some(button)),
      Err(err) => write(Level::Warn, &format!("stream: no account shortcut: {}", err.name())),
   }
}

/// The saved pictures, read back; a row that doesn't read is left out.
fn load_pictures() -> BTreeMap<u64, Picture> {
   let Some(json) = storage::get(PICTURES_KEY).and_then(|text| Value::parse(&text)) else {
      return BTreeMap::new();
   };
   json
      .entries()
      .into_iter()
      .filter_map(|(user, row)| {
         let numbers = row.items().iter().map(Value::number).collect::<Option<Vec<_>>>()?;
         Some((user.parse().ok()?, logic::decode_picture(&numbers)?))
      })
      .take(logic::MOST_PICTURES)
      .collect()
}

fn store_pictures(saved: &BTreeMap<u64, Picture>) {
   if let Err(err) = storage::set(PICTURES_KEY, &logic::encode_pictures(saved)) {
      write(Level::Warn, &format!("stream: pictures not saved ({})", err.name()));
   }
}

/// What the library should draw now (`logic::drawn_streamer`); `off` when that is plain.
fn wanted_picture(pictures: &Pictures, on: bool) -> String {
   let streamer = logic::drawn_streamer(&pictures.watching, pictures.open.as_ref().map(|open| open.user));
   let picture = streamer.and_then(|user| pictures.saved.get(&user).copied()).unwrap_or_default();
   if on && !picture.plain() { picture.native_arg() } else { "off".to_owned() }
}

/// Tells the library the picture to draw, when it changed. Loads the library only for a picture
/// that isn't plain; `off` goes only to a library already loaded.
async fn draw_picture() {
   let on = Options::load().stream_picture;
   let wanted = PICTURES.with_borrow(|pictures| wanted_picture(pictures, on));
   if PICTURES.with_borrow(|pictures| pictures.drawn.as_deref() == Some(wanted.as_str())) {
      return;
   }
   let id = if wanted == "off" { LIBRARY.get() } else { library().await };
   let Some(id) = id else {
      return;
   };
   // The wait above may have let a newer picture in: send what is wanted now.
   let wanted = PICTURES.with_borrow(|pictures| wanted_picture(pictures, Options::load().stream_picture));
   match call(id, "hc_stream_picture", wanted.as_bytes()) {
      Ok(Some(answer)) => {
         let answer = String::from_utf8_lossy(&answer);
         let took = answer.contains("\"picture\":true") || wanted == "off";
         if took {
            PICTURES.with_borrow_mut(|pictures| pictures.drawn = Some(wanted.clone()));
         }
         let what = if wanted == "off" { "Discord's own" } else { "adjusted" };
         write(if took { Level::Info } else { Level::Warn }, &format!("stream: picture {what}: {answer}"));
      },
      Ok(None) => write(Level::Warn, "stream: picture: no answer"),
      Err(err) => write(Level::Warn, &format!("stream: picture: {err}")),
   }
}

fn place_row(on: bool) {
   let row = if on {
      let action = MenuAction {
         row:         Choice { label: "Stream picture".to_owned(), icon: None, danger: false },
         priority:    0,
         conditional: true,
         children:    Vec::new(),
      };
      match add_menu_action(Hook::Row.into(), MenuTarget::User, &action) {
         Ok(row) => Some(row),
         Err(err) => {
            write(Level::Warn, &format!("stream: no Stream picture row here ({})", err.name()));
            None
         },
      }
   } else {
      None
   };
   PICTURES.with_borrow_mut(|pictures| pictures.row = row);
}

fn line(value: &str, style: TextStyle) -> Component {
   Component::Text(Text { value: value.to_owned(), style, color: None })
}

fn button(label: &str, style: ButtonStyle) -> Component {
   Component::Button(Button { label: label.to_owned(), icon: None, style, active: false, disabled: false })
}

/// Each slider's range, plain value and how its value reads.
fn slider_spec(hook: Hook) -> Option<((f64, f64, f64), f64, &'static str)> {
   Some(match hook {
      Hook::Brightness => (logic::BRIGHTNESS, 1.0, "Brightness"),
      Hook::Contrast => (logic::CONTRAST, 1.0, "Contrast"),
      Hook::Saturation => (logic::SATURATION, 1.0, "Saturation"),
      Hook::Hue => (logic::HUE, 0.0, "Hue"),
      Hook::Warmth => (logic::WARMTH, 0.0, "Warmth"),
      _ => return None,
   })
}

fn value_of(picture: &Picture, hook: Hook) -> f64 {
   match hook {
      Hook::Brightness => picture.brightness,
      Hook::Contrast => picture.contrast,
      Hook::Saturation => picture.saturation,
      Hook::Hue => picture.hue,
      Hook::Warmth => picture.warmth,
      _ => 0.0,
   }
}

fn set_value(picture: &mut Picture, hook: Hook, value: f64) {
   match hook {
      Hook::Brightness => picture.brightness = value,
      Hook::Contrast => picture.contrast = value,
      Hook::Saturation => picture.saturation = value,
      Hook::Hue => picture.hue = value,
      Hook::Warmth => picture.warmth = value,
      _ => {},
   }
}

fn label_text(hook: Hook, value: f64) -> String {
   let name = slider_spec(hook).map_or("", |(_, _, name)| name);
   match hook {
      Hook::Hue => format!("{name} {value:+.0}°"),
      Hook::Warmth => format!("{name} {:+.0}", value * 100.0),
      _ => format!("{name} {:.0}%", value * 100.0),
   }
}

fn slider(hook: Hook, value: f64) -> Slider {
   let ((least, most, step), plain, _) = slider_spec(hook).unwrap_or(((0.0, 1.0, 0.01), 0.0, ""));
   Slider {
      min:   least as f32,
      max:   most as f32,
      step:  step as f32,
      value: value as f32,
      marks: vec![SliderMark { value: plain as f32, label: None }],
   }
}

const SLIDERS: [Hook; 5] = [Hook::Brightness, Hook::Contrast, Hook::Saturation, Hook::Hue, Hook::Warmth];

fn open_panel(tag: Hook, user: u64, picture: Picture, watched: bool) -> Result<Open, UiError> {
   let root = Node::create(tag.into(), &Component::Column(Stack { gap: Space::Sm, align: Align::Stretch, wrap: false }))?;
   let mut labels = Vec::new();
   for hook in SLIDERS {
      let value = value_of(&picture, hook);
      let label = Node::create(tag.into(), &line(&label_text(hook, value), TextStyle::Label))?;
      root.insert(&label, None);
      let track = Node::create_slider(hook.into(), &slider(hook, value))?;
      root.insert(&track, None);
      labels.push((hook, label));
   }
   let enhance = Node::create_checkbox(Hook::Enhance.into(), &Checkbox { label: "Enhance".to_owned(), checked: picture.enhance })?;
   root.insert(&enhance, None);
   let footer = Node::create(tag.into(), &Component::Row(Stack { gap: Space::Sm, align: Align::End, wrap: false }))?;
   footer.insert(&Node::create(Hook::Reset.into(), &button("Reset", ButtonStyle::Secondary))?, None);
   footer.insert(&Node::create(Hook::Done.into(), &button("Done", ButtonStyle::Primary))?, None);
   let subtitle = if watched {
      "Kept for them; drawn while theirs is the one stream you watch"
   } else {
      "Kept for them; drawn when theirs is the one stream you watch"
   };
   let dialog = open_dialog(
      &Dialog { title: "Stream picture".to_owned(), subtitle: Some(subtitle.to_owned()), size: DialogSize::Small },
      &root,
      Some(&footer),
   )?;
   Ok(Open { _dialog: dialog, tag, user, labels })
}

/// Changes the open panel's streamer's picture with `change`, saves it, and shows it.
fn change_picture(change: impl FnOnce(&mut Picture)) {
   PICTURES.with_borrow_mut(|pictures| {
      let Some(user) = pictures.open.as_ref().map(|open| open.user) else {
         return;
      };
      let mut picture = pictures.saved.get(&user).copied().unwrap_or_default();
      change(&mut picture);
      let picture = picture.clamped();
      if picture.plain() {
         pictures.saved.remove(&user);
      } else if pictures.saved.len() < logic::MOST_PICTURES || pictures.saved.contains_key(&user) {
         pictures.saved.insert(user, picture);
      } else {
         toast(&format!("StreamEnhancer: {} streamers already have a picture", logic::MOST_PICTURES));
         return;
      }
      store_pictures(&pictures.saved);
      if let Some(open) = pictures.open.as_ref() {
         for (hook, label) in &open.labels {
            let _ = label.update(&line(&label_text(*hook, value_of(&picture, *hook)), TextStyle::Label));
         }
      }
   });
   defer(Hook::Draw.into(), 0);
}

/// Opens the panel again with fresh sliders at the picture as saved (after Reset). A slider's
/// knob follows the plugin only when its declared value changes, and changing that during a drag
/// can overwrite where the knob is let go, so the sliders are made anew instead.
fn reopen_panel() {
   PICTURES.with_borrow_mut(|pictures| {
      let Some((tag, user)) = pictures.open.take().map(|open| (open.tag, open.user)) else {
         return;
      };
      let again = if tag == Hook::Dialog { Hook::DialogAgain } else { Hook::Dialog };
      let picture = pictures.saved.get(&user).copied().unwrap_or_default();
      match open_panel(again, user, picture, pictures.watching.watches(user)) {
         Ok(open) => pictures.open = Some(open),
         Err(err) => toast(&format!("StreamEnhancer: no picture panel here ({})", err.name())),
      }
   });
}

fn start_over() {
   preview::reset();
   PICTURES.with_borrow_mut(|pictures| pictures.watching.start_over());
   defer(Hook::Draw.into(), 0);
}

fn on_stream(json: &Value, hook: Hook) {
   let Some(key) = json.get("stream_key").and_then(|key| key.text()) else {
      return;
   };
   match hook {
      Hook::StreamCreate => preview::created(&key),
      Hook::StreamGone => preview::deleted(&key),
      _ => {},
   }
   let me = current_user().unwrap_or(0);
   PICTURES.with_borrow_mut(|pictures| {
      if hook == Hook::StreamGone {
         pictures.watching.leave(&key);
      } else {
         pictures.watching.join(&key, me);
      }
   });
   defer(Hook::Draw.into(), 0);
}

/// The library's id, loading it if no load is under way; None while another call's load runs
/// (that one finishes the work) or when it can't be loaded.
async fn library() -> Option<u32> {
   if let Some(id) = LIBRARY.get() {
      return Some(id);
   }
   if LOADING.get() {
      return None;
   }
   LOADING.set(true);
   let loaded = load(URL.to_owned(), SHA256.trim().to_owned()).await;
   LOADING.set(false);
   match loaded {
      Ok(id) => {
         LIBRARY.set(Some(id));
         // A new library starts with Discord's own engine values: give it the settings as they
         // are now, including a change made while this load ran (that `apply` found the load
         // under way and stopped). Setting them again later is harmless.
         let options = Options::load();
         set_cap(id, &options);
         set_video(id, &options);
         // A new library draws Discord's own picture: send it the one wanted, including any
         // change made while this load ran (that draw found the load under way and stopped).
         PICTURES.with_borrow_mut(|pictures| pictures.drawn = None);
         defer(Hook::Draw.into(), 0);
         Some(id)
      },
      Err(err) => {
         write(
            Level::Warn,
            &format!("stream: native library not loaded ({err}); your screen's still goes"),
         );
         None
      },
   }
}

/// Sets the engine's cap: Halo's while raised, Discord's own otherwise (which never hooks).
fn set_cap(id: u32, options: &Options) {
   let kbps = if options.raise_cap { options.stream_cap.kbps() } else { 0 };
   match call(id, "hc_stream_engine", format!("cap={kbps}").as_bytes()) {
      Ok(Some(answer)) => {
         let answer = String::from_utf8_lossy(&answer);
         let level = if answer.contains("\"hooked\":true") || kbps == 0 {
            Level::Info
         } else {
            Level::Warn
         };
         write(level, &format!("stream: bit rate cap {kbps} kbit/s: {answer}"));
      },
      Ok(None) => write(Level::Warn, "stream: bit rate cap: no answer"),
      Err(err) => write(Level::Warn, &format!("stream: bit rate cap: {err}")),
   }
}

/// One `hc_stream_engine` setting, logged: Info when it took, Warn otherwise.
fn set_engine(id: u32, what: &str, arg: &str, took: bool) {
   match call(id, "hc_stream_engine", arg.as_bytes()) {
      Ok(Some(answer)) => {
         let answer = String::from_utf8_lossy(&answer);
         let level = if took || answer.contains("\"hooked\":true") { Level::Info } else { Level::Warn };
         write(level, &format!("stream: {what}: {answer}"));
      },
      Ok(None) => write(Level::Warn, &format!("stream: {what}: no answer")),
      Err(err) => write(Level::Warn, &format!("stream: {what}: {err}")),
   }
}

/// The encoder's own ceiling (follows the cap), the frame rate and the camera check. Off never
/// hooks anything.
fn set_video(id: u32, options: &Options) {
   let encoder = options.raise_cap && options.encoder_cap;
   set_engine(id, "encoder ceiling", if encoder { "encoder=1" } else { "encoder=0" }, !encoder);
   let fps = options.frame_rate.fps();
   set_engine(id, "frame rate", &format!("fps={fps}"), fps == 0);
   let camera = options.camera_check;
   set_engine(id, "camera check", if camera { "camera=probe" } else { "camera=off" }, !camera);
   let server = options.stream_format == Format::Server;
   set_engine(id, "stream video format", if server { "codec=server" } else { "codec=phoenix" }, !server);
}

/// Logs what the camera check saw, when it is on and this account's camera turned on or off.
fn on_own_camera(video: bool) {
   if CAMERA_ON.replace(video) == video || !Options::load().camera_check {
      return;
   }
   if let Some(id) = LIBRARY.get() {
      set_engine(id, if video { "camera check (camera on)" } else { "camera check (camera off)" }, "camera", true);
   }
}

/// Loads the library when the preview, the cap, the frame rate, the camera check or the stream
/// format needs it, then applies the
/// settings as they are after the wait, and logs whether each works.
async fn apply() {
   let wanted = {
      let options = Options::load();
      options.raise_cap
         || options.custom_preview
         || options.frame_rate.fps() != 0
         || options.camera_check
         || options.stream_format == Format::Server
   };
   if !wanted && LIBRARY.get().is_none() {
      return;
   }
   let Some(id) = library().await else {
      return;
   };
   // Nothing below waits, so these are the newest settings and no other change runs in between.
   let options = Options::load();
   set_cap(id, &options);
   set_video(id, &options);
   if !options.custom_preview {
      return;
   }
   match call(id, "hc_stream_preview_check", options.preview_path.trim().as_bytes()) {
      Ok(Some(answer)) => {
         let answer = String::from_utf8_lossy(&answer);
         if let Some(ok) = answer.strip_prefix("ok: ") {
            write(Level::Info, &format!("stream: preview picture ready ({ok})"));
         } else {
            write(Level::Warn, &format!("stream: preview picture: {answer}; your screen's still goes"));
         }
      },
      Ok(None) => write(Level::Warn, "stream: preview picture: no answer"),
      Err(err) => write(Level::Warn, &format!("stream: preview picture: {err}")),
   }
}

/// Halo's picture as the upload's `data:` URI, read now so a changed file is picked up.
fn picture(id: u32, path: &str) -> Result<String, String> {
   match call(id, "hc_stream_preview", path.trim().as_bytes()) {
      Ok(Some(answer)) => logic::preview_answer(&answer),
      Ok(None) => Err("no answer".to_owned()),
      Err(err) => Err(err),
   }
}

/// The keys of `json`, for a log line about a body of an unexpected shape (no values).
fn keys(json: &Value) -> String {
   json
      .entries()
      .into_iter()
      .map(|(key, _)| key)
      .collect::<Vec<_>>()
      .join(", ")
}

fn rewrite(request: &Request, body: &Body) -> Result<String, String> {
   let key = logic::preview_upload_key(&request.path).ok_or("not a preview upload")?;
   if !logic::owns_stream(current_user(), &key) {
      return Err(String::new());
   }
   let options = Options::load();
   if !options.custom_preview {
      return Err(String::new());
   }
   let id = LIBRARY.get().ok_or("the native library is not loaded")?;
   let json = body
      .text()
      .as_deref()
      .and_then(Value::parse)
      .ok_or("the upload is not JSON")?;
   let thumbnail = json.get("thumbnail").filter(|value| value.kind() == Kind::Text);
   if !thumbnail
      .and_then(|value| value.text())
      .is_some_and(|text| logic::is_picture_uri(&text))
   {
      return Err(format!("the upload has no picture where expected (keys: {})", keys(&json)));
   }
   let uri = picture(id, &options.preview_path)?;
   let quoted = logic::thumbnail_json(&uri).ok_or("the picture is not a JPEG URI")?;
   if !json.set("thumbnail", &quoted) {
      return Err("the upload could not be changed".to_owned());
   }
   let kind = match logic::stream_kind(&key) {
      logic::StreamKind::Server => "server",
      logic::StreamKind::Call => "call",
      logic::StreamKind::Other => "other",
   };
   write(
      Level::Info,
      &format!("stream: sent your preview picture ({} KB, {kind} stream)", uri.len() / 1024),
   );
   Ok(json.to_text())
}

struct StreamEnhancer;

#[sunbird_sdk::plugin(
   platform: "linux",
   settings: Options,
   tags: PluginTag,
   grants: [discord_write, gateway, native],
   enabled: false,
   warning: "Runs its own native library to read your preview picture and to hook HaloCord's media \
             engine (the stream video format, and the cap, frame rate and camera check when on) \
             or its video drawing when a stream's picture changes (HaloCord asks first)",
   description: "Your own picture as your Go Live preview, a stream format every viewer can play, a higher Go Live bit rate cap, frame rates above 60, each streamer's picture and a camera check",
   version: "0.4.1",
   author: "Halo",
)]
impl Plugin for StreamEnhancer {
   async fn init() -> Result<(), String> {
      let hook = intercept_requests(Hook::Request.into(), &Route {
         method:   Some(Method::Post),
         endpoint: Endpoint::Path(Pattern {
            prefix: "/streams/".to_owned(),
            suffix: Some("/preview".to_owned()),
         }),
      });
      HOOK.set(Some(hook));
      let all = || Filter { channel: None, guild: None, author: None };
      let mut hooks = Vec::new();
      for (hook, event) in [
         (Hook::StreamCreate, "STREAM_CREATE"),
         (Hook::Stream, "STREAM_UPDATE"),
         (Hook::StreamGone, "STREAM_DELETE"),
         (Hook::Ready, "READY"),
         (Hook::Voice, "VOICE_STATE_UPDATE"),
      ] {
         match subscribe(hook.into(), event, all()) {
            Ok(subscription) => hooks.push(subscription),
            Err(err) => write(Level::Warn, &format!("stream: {event}: {}", err.name())),
         }
      }
      PICTURES.with_borrow_mut(|pictures| {
         pictures.hooks = hooks;
         pictures.saved = load_pictures();
      });
      let options = Options::load();
      place_row(options.stream_picture);
      show_settings_button(options.show_panel_button);
      apply().await;
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      if key == OptionsKey::ShowPreviewButton {
         preview::show_button(settings.show_preview_button);
         return;
      }
      if key == OptionsKey::ShowPanelButton {
         show_settings_button(settings.show_panel_button);
         return;
      }
      if key == OptionsKey::StreamPicture {
         if !settings.stream_picture {
            PICTURES.with_borrow_mut(|pictures| pictures.open = None);
         }
         place_row(settings.stream_picture);
         draw_picture().await;
         return;
      }
      apply().await;
   }

   async fn account_switched(_user: u64) {
      preview::reset();
   }

   async fn gateway_event(tag: PluginTag, payload: &Payload) {
      let PluginTag::Hook(hook) = tag else {
         return;
      };
      let json = payload.json();
      match hook {
         Hook::StreamCreate | Hook::Stream | Hook::StreamGone => on_stream(&json, hook),
         Hook::Ready => start_over(),
         Hook::Voice => {
            // This account out of every call: no stream can be watched now.
            let me = current_user().unwrap_or(0);
            let user = json.get("user_id").and_then(|id| id.text()).and_then(|id| id.parse::<u64>().ok());
            let left = json.get("channel_id").is_none_or(|channel| channel.kind() == Kind::Null);
            if me != 0 && user == Some(me) {
               let video = !left && json.get("self_video").and_then(|video| video.boolean()).unwrap_or(false);
               on_own_camera(video);
               if left {
                  start_over();
               } else {
                  let channel = json.get("channel_id").and_then(|id| id.text())
                     .and_then(|id| id.parse::<u64>().ok());
                  let streaming = json.get("self_stream").and_then(|stream| stream.boolean());
                  preview::voice_changed(channel, streaming);
               }
            }
         },
         _ => {},
      }
   }

   async fn deferred(tag: PluginTag, _id: u64) {
      if matches!(tag, PluginTag::Hook(Hook::Draw)) {
         draw_picture().await;
      }
   }

   fn menu_action_visible(_tag: PluginTag, target: MenuTarget, user: u64) -> bool {
      // Every person: a stream already on screen when the plugin started isn't known as watched.
      target == MenuTarget::User && user != 0 && Options::load().stream_picture
   }

   fn menu_children(_tag: PluginTag, _target: MenuTarget, _id: u64) -> Vec<Choice> {
      Vec::new()
   }

   async fn menu_action(_tag: PluginTag, _child: Option<u32>, target: MenuTarget, user: u64) {
      if target != MenuTarget::User {
         return;
      }
      PICTURES.with_borrow_mut(|pictures| {
         pictures.open = None;
         let picture = pictures.saved.get(&user).copied().unwrap_or_default();
         match open_panel(Hook::Dialog, user, picture, pictures.watching.watches(user)) {
            Ok(open) => pictures.open = Some(open),
            Err(err) => toast(&format!("StreamEnhancer: no picture panel here ({})", err.name())),
         }
      });
      defer(Hook::Draw.into(), 0);
   }

   async fn ui_event(tag: PluginTag, event: UiEvent, _place: Place) {
      let tag = match tag {
         PluginTag::Hook(hook) => hook,
         PluginTag::Preview(tag) => {
            preview::ui_event(tag, event).await;
            return;
         },
      };
      match (tag, event) {
         (Hook::PreviewShortcut, UiEvent::Press) => preview::open(),
         (Hook::Settings, UiEvent::Press) if Options::load().show_panel_button => {
            if let Err(err) = open_sunbird_settings(Some("hc-halo-stream")) {
               toast(&format!("Could not open Stream Settings ({})", err.name()));
            }
         },
         (hook, UiEvent::Input(value)) if slider_spec(hook).is_some() => {
            let Ok(value) = value.trim().parse::<f64>() else {
               return;
            };
            change_picture(|picture| set_value(picture, hook, value));
         },
         (Hook::Enhance, UiEvent::Toggled(on)) => change_picture(|picture| picture.enhance = on),
         (Hook::Reset, UiEvent::Press) => {
            change_picture(|picture| *picture = Picture::default());
            reopen_panel();
         },
         (Hook::Done, UiEvent::Press) => {
            PICTURES.with_borrow_mut(|pictures| pictures.open = None);
            defer(Hook::Draw.into(), 0);
         },
         (tag @ (Hook::Dialog | Hook::DialogAgain), UiEvent::Dismissed) => {
            PICTURES.with_borrow_mut(|pictures| {
               if pictures.open.as_ref().is_some_and(|open| open.tag == tag) {
                  pictures.open = None;
               }
            });
            defer(Hook::Draw.into(), 0);
         },
         _ => {},
      }
   }

   fn discord_request(_tag: PluginTag, request: Request, body: &Body) -> RequestVerdict {
      if request.method != Method::Post || !logic::is_preview_upload("POST", &request.path) {
         return RequestVerdict::Keep;
      }
      match rewrite(&request, body) {
         Ok(text) => RequestVerdict::Replace(text),
         Err(why) => {
            if !why.is_empty() {
               write(Level::Warn, &format!("stream: your screen's still goes: {why}"));
            }
            RequestVerdict::Keep
         },
      }
   }
}
