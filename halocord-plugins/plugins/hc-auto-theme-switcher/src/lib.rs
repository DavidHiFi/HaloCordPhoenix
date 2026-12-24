mod logic;

use std::cell::{
   Cell,
   RefCell,
};

use logic::Mode;
use sunbird::plugin::{
   appearance::{
      Look,
      apply_theme,
      theme_css,
      themes,
   },
   commands::{
      Argument,
      Command,
      Outcome,
      declare,
   },
   host::{
      defer,
      local_offset,
      now,
      sleep,
   },
   http::{
      Method,
      Request,
      fetch,
   },
   types::Place,
   ui::{
      host_state,
      toast,
   },
};

/// How often the clock is checked.
const CHECK_MS: u32 = 30_000;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "lightThemeStartTime",
      title = "Light starts at",
      description = "24-hour time, like 07:00",
      default = "07:00"
   )]
   light_start: String,
   #[setting(
      key = "darkThemeStartTime",
      title = "Dark starts at",
      description = "24-hour time, like 19:00",
      default = "19:00"
   )]
   dark_start:  String,
   #[setting(
      key = "lightTheme",
      title = "Light theme file",
      description = "A file from your themes folder. Type /themes to list them. Empty uses none",
      default = ""
   )]
   light:       String,
   #[setting(
      key = "darkTheme",
      title = "Dark theme file",
      description = "A file from your themes folder. Type /themes to list them. Empty uses none",
      default = ""
   )]
   dark:        String,
   #[setting(
      key = "lightThemeURLs",
      title = "Light theme links",
      description = "Online CSS themes to load in the light part of the day, one link per line",
      default = "",
      multiline
   )]
   light_urls:  String,
   #[setting(
      key = "darkThemeURLs",
      title = "Dark theme links",
      description = "Online CSS themes to load in the dark part of the day, one link per line",
      default = "",
      multiline
   )]
   dark_urls:   String,
   #[setting(
      key = "notify",
      title = "Say when it switches",
      description = "Show a short note each time the theme changes",
      default = false
   )]
   notify:      bool,
   #[setting(
      key = "changeBasedOnSystemAppearance",
      title = "Follow Windows light or dark mode",
      description = "Use the light or dark theme that matches Windows, in place of the times above",
      default = false
   )]
   follow_system: bool,
}

#[derive(Default)]
struct State {
   mode:    Option<Mode>,
   file:    Option<Look>,
   online:  Option<Look>,
   command: Option<Command>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
   static GENERATION: Cell<u64> = const { Cell::new(0) };
}

fn current_mode(options: &Options) -> Mode {
   if options.follow_system
      && let Some(mode) = host_state(logic::SYSTEM_STATE).ok().flatten().as_deref().and_then(logic::system_mode)
   {
      return mode;
   }
   let at = now();
   let minutes = logic::local_minutes(at, local_offset(at).unwrap_or(0));
   let light = logic::clock(&options.light_start).unwrap_or(7 * 60);
   let dark = logic::clock(&options.dark_start).unwrap_or(19 * 60);
   logic::mode(minutes, light, dark)
}

async fn online_css(links: Vec<String>) -> String {
   let mut css = String::new();
   for url in links {
      let request = Request {
         method: Method::Get,
         url: url.clone(),
         headers: Vec::new(),
         body: None,
      };
      match fetch(request).await {
         Ok(reply) if reply.status == 200 => {
            css.push_str(&String::from_utf8_lossy(&reply.body));
            css.push('\n');
         },
         _ => toast(&format!("Auto theme: could not load {url}")),
      }
   }
   css
}

/// Puts on the theme for the current part of the day, if it changed or `force` is set.
async fn switch(force: bool) {
   let options = Options::load();
   let mode = current_mode(&options);
   if !force && STATE.with_borrow(|state| state.mode == Some(mode)) {
      return;
   }
   let (file, links) = match mode {
      Mode::Light => (options.light.trim().to_owned(), logic::links(&options.light_urls)),
      Mode::Dark => (options.dark.trim().to_owned(), logic::links(&options.dark_urls)),
   };
   STATE.with_borrow_mut(|state| {
      state.mode = Some(mode);
      state.file = None;
      state.online = None;
   });
   if !file.is_empty() {
      match apply_theme(&file) {
         Ok(look) => STATE.with_borrow_mut(|state| state.file = Some(look)),
         Err(err) => toast(&format!("Auto theme: could not use {file} ({err:?})")),
      }
   }
   if !links.is_empty() {
      let css = online_css(links).await;
      if !css.is_empty() {
         match theme_css(&css) {
            Ok(look) => STATE.with_borrow_mut(|state| state.online = Some(look)),
            Err(err) => toast(&format!("Auto theme: could not use the links ({err:?})")),
         }
      }
   }
   if options.notify {
      toast(match mode {
         Mode::Light => "Switched to the light theme",
         Mode::Dark => "Switched to the dark theme",
      });
   }
}

fn restart() {
   let generation = GENERATION.get() + 1;
   GENERATION.set(generation);
   defer(0, generation);
}

struct AutoThemeSwitcher;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [http],
   description: "Switches between a light and a dark theme by the time of day or with Windows, from your themes folder or online links",
   version: "0.2.1",
   min_sunbird: "2026.12.18.0700",
   author: "DavidHiFi",
)]
impl Plugin for AutoThemeSwitcher {
   async fn init() -> Result<(), String> {
      let command = declare(0, "themes", "List the theme files Auto Theme Switcher can use", None, &[])
         .map_err(|err| format!("/themes: {err:?}"))?;
      STATE.with_borrow_mut(|state| state.command = Some(command));
      restart();
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, _options: Options) {
      restart();
   }

   async fn command_with(_tag: u32, _arguments: Vec<Argument>, _place: Place) -> Outcome {
      match themes() {
         Ok(list) if list.is_empty() => Outcome::Reply("Your themes folder is empty.".to_owned()),
         Ok(list) => {
            let lines: Vec<String> = list.iter().map(|theme| format!("`{}`: {}", theme.file, theme.name)).collect();
            Outcome::Reply(format!("Theme files:\n{}", lines.join("\n")))
         },
         Err(err) => Outcome::Reply(format!("Could not list themes ({err:?}).")),
      }
   }

   async fn deferred(_tag: u32, generation: u64) {
      switch(true).await;
      loop {
         if GENERATION.get() != generation {
            return;
         }
         sleep(CHECK_MS).await;
         if GENERATION.get() != generation {
            return;
         }
         switch(false).await;
      }
   }
}
