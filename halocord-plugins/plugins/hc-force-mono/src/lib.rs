//! Force Mono from TestCord: a button by your name that plays everyone in mono.
//!
//! The native library in `native/` averages the two channels as Discord decodes them. It is loaded
//! the first time this goes on, and stops by itself when this stops asking.

use std::cell::{
   Cell,
   RefCell,
};

use exports::sunbird::plugin::ui_handler::Event as UiEvent;
use sunbird::plugin::{
   host::{
      defer,
      sleep,
   },
   log::{
      Level,
      write,
   },
   native::{
      call,
      load,
   },
   settings::{
      self,
      Value,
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

/// The library's SHA-256, written by `build-native.ps1`.
const SHA256: &str = include_str!("../native.sha256");
/// Never fetched: Sunbird uses the copy saved as `native/<sha256>.dll` in its home when its hash
/// matches. The host is not a valid name, so without that copy the load fails.
const URL: &str = "https://[hc-force-mono]/hc_force_mono_native.dll";

const BUTTON: u32 = 1;
const LOOP: u32 = 2;
/// The library stops mixing six seconds after the last time it is asked.
const RENEW_MS: u32 = 2000;

/// The original's icon, and the same with its slash.
const ON: &str = concat!(
   r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256"><path fill="currentColor" fill-rule="evenodd" d=""#,
   "M128.802 95.03c-9.229-9.369-22.39-15.228-37-15.228-27.92 0-50.555 21.402-50.555 47.803 0 26.4 22.634 47.802 ",
   "50.555 47.802 14.711 0 27.954-5.94 37.193-15.423-12.232-16.88-14.177-19.888-14.177-32.38 0-12.016 5.924-18.458 ",
   "14.19-31.142 6.753 13.293 13.629 19.445 13.629 31.538 0 12.802-6.03 20.525-13.402 32.614 9.206 9.115 22.185 ",
   "14.793 36.567 14.793 27.922 0 50.556-21.401 50.556-47.802 0-26.4-22.634-47.803-50.556-47.803-14.608 0-27.77 ",
   "5.86-37 15.228zM128 75.374C138.501 68.202 151.252 64 165 64c35.899 0 65 28.654 65 64 0 35.346-29.101 64-65 ",
   "64-13.748 0-26.499-4.202-37-11.374C117.499 187.798 104.748 192 91 192c-35.899 0-65-28.654-65-64 0-35.346 ",
   r#"29.101-64 65-64 13.748 0 26.499 4.202 37 11.374z"/></svg>"#
);
const OFF: &str = concat!(
   r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256"><mask id="cut"><rect width="256" height="256" "##,
   r##"fill="#fff"/><line x1="235" y1="21" x2="21" y2="235" stroke="#000" stroke-width="64" stroke-linecap="round"/>"##,
   r##"</mask><path mask="url(#cut)" fill="currentColor" fill-rule="evenodd" d=""##,
   "M128.802 95.03c-9.229-9.369-22.39-15.228-37-15.228-27.92 0-50.555 21.402-50.555 47.803 0 26.4 22.634 47.802 ",
   "50.555 47.802 14.711 0 27.954-5.94 37.193-15.423-12.232-16.88-14.177-19.888-14.177-32.38 0-12.016 5.924-18.458 ",
   "14.19-31.142 6.753 13.293 13.629 19.445 13.629 31.538 0 12.802-6.03 20.525-13.402 32.614 9.206 9.115 22.185 ",
   "14.793 36.567 14.793 27.922 0 50.556-21.401 50.556-47.802 0-26.4-22.634-47.803-50.556-47.803-14.608 0-27.77 ",
   "5.86-37 15.228zM128 75.374C138.501 68.202 151.252 64 165 64c35.899 0 65 28.654 65 64 0 35.346-29.101 64-65 ",
   "64-13.748 0-26.499-4.202-37-11.374C117.499 187.798 104.748 192 91 192c-35.899 0-65-28.654-65-64 0-35.346 ",
   r#"29.101-64 65-64 13.748 0 26.499 4.202 37 11.374z"/><line x1="235" y1="21" x2="21" y2="235" "#,
   r#"stroke="currentColor" stroke-width="21" stroke-linecap="round"/></svg>"#
);

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(key = "forceMono", title = "Force mono", description = "Play everyone's incoming voice in mono.", default = false)]
   force_mono:  bool,
   #[setting(
      key = "showButton",
      title = "Show button",
      description = "Show a Force Mono button next to your mute and deafen buttons.",
      default = true
   )]
   show_button: bool,
}

struct Shown {
   node:     Node,
   _mounted: Mounted,
}

thread_local! {
   static SHOWN: RefCell<Option<Shown>> = const { RefCell::new(None) };
   static LIBRARY: Cell<Option<u32>> = const { Cell::new(None) };
   /// Goes up with each change, so only the newest loop keeps asking.
   static RUN: Cell<u64> = const { Cell::new(0) };
}

fn look(on: bool) -> Component {
   Component::Button(Button {
      label:    if on { "Disable Force Mono" } else { "Enable Force Mono" }.to_owned(),
      icon:     Some(Icon::Svg(if on { ON } else { OFF }.to_owned())),
      style:    if on { ButtonStyle::Icon } else { ButtonStyle::Danger },
      active:   on,
      disabled: false,
   })
}

fn place_button(on: bool, shown: bool) {
   if !shown {
      SHOWN.set(None);
      return;
   }
   let updated = SHOWN.with_borrow(|shown| {
      shown.as_ref().map(|shown| {
         let _ = shown.node.update(&look(on));
      })
   });
   if updated.is_some() {
      return;
   }
   let placed = Node::create(BUTTON, &look(on)).and_then(|node| Ok((mount(Slot::AccountActions.name(), &node)?, node)));
   match placed {
      Ok((mounted, node)) => SHOWN.set(Some(Shown { node, _mounted: mounted })),
      Err(err) => write(Level::Info, &format!("hc-force-mono: no button by your name: {}", err.name())),
   }
}

async fn library() -> Result<u32, String> {
   if let Some(library) = LIBRARY.get() {
      return Ok(library);
   }
   let library = load(URL.to_owned(), SHA256.trim().to_owned()).await?;
   LIBRARY.set(Some(library));
   Ok(library)
}

/// Starts or stops mixing to match the setting.
fn apply(on: bool) {
   let run = RUN.get() + 1;
   RUN.set(run);
   if on {
      defer(LOOP, run);
   } else if let Some(library) = LIBRARY.get()
      && let Err(err) = call(library, "hc_voice_mono", b"0")
   {
      write(Level::Warn, &format!("hc-force-mono: could not stop: {err}"));
   }
}

struct ForceMono;

#[sunbird_sdk::plugin(
   platform: "windows",
   settings: Options,
   grants: [native],
   enabled: false,
   description: "Plays everyone's incoming voice in mono, with an optional button next to mute and deafen.",
   version: "0.1.1",
   author: "deracul (from TestCord's Force Mono)",
)]
impl Plugin for ForceMono {
   async fn init() -> Result<(), String> {
      let options = Options::load();
      let on = options.force_mono;
      place_button(on, options.show_button);
      if on {
         apply(true);
      }
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      place_button(options.force_mono, options.show_button);
      if matches!(key, OptionsKey::ForceMono) {
         apply(options.force_mono);
      }
   }

   async fn deferred(_tag: u32, run: u64) {
      let library = match library().await {
         Ok(library) => library,
         Err(err) => {
            write(Level::Warn, &format!("hc-force-mono: native library not loaded: {err}"));
            toast("Force Mono could not start yet. Accept its native library to use it.");
            return;
         },
      };
      while RUN.get() == run {
         if let Err(err) = call(library, "hc_voice_mono", b"1") {
            write(Level::Warn, &format!("hc-force-mono: {err}"));
            return;
         }
         sleep(RENEW_MS).await;
      }
   }

   async fn ui_event(tag: u32, event: UiEvent, _place: Place) {
      if tag != BUTTON || !matches!(event, UiEvent::Press) {
         return;
      }
      let on = !Options::load().force_mono;
      if settings::set("forceMono", &Value::Switch(on)) {
         toast(if on { "Force Mono Enabled" } else { "Force Mono Disabled" });
      }
   }
}
