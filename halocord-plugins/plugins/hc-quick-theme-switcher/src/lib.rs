mod logic;

use std::cell::{
   Cell,
   RefCell,
};

use exports::sunbird::plugin::ui_handler::Event;
use logic::{
   Item,
   Kind,
   Order,
};
use sunbird::plugin::{
   appearance::{
      Look,
      LookError,
      apply_theme,
      theme_css,
      themes,
   },
   commands::{
      Command,
      Outcome,
      register,
   },
   host::{
      defer,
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
   storage,
   types::Place,
   ui::{
      Mounted,
      Shortcut,
      add_shortcut,
      toast,
   },
};

#[derive(Clone, Copy, sunbird_sdk::Choice)]
enum Sort {
   #[choice(value = "alphabetical", label = "A-Z")]
   AToZ,
   #[choice(value = "reverse", label = "Z-A")]
   ZToA,
   #[choice(value = "recent", label = "As listed")]
   AsListed,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "includeLocal",
      title = "Include local themes",
      description = "Themes in HaloCord's themes folder",
      default = true
   )]
   include_local:  bool,
   #[setting(
      key = "includeOnline",
      title = "Include online themes",
      description = "The links in the list below",
      default = true
   )]
   include_online: bool,
   #[setting(
      key = "themeLinks",
      title = "Online theme links",
      description = "One CSS link per line. Start a line with @light or @dark to note its mode, or # to skip it",
      default = "",
      multiline
   )]
   theme_links:    String,
   #[setting(
      key = "sortOrder",
      title = "Sort method",
      description = "As listed keeps the folder's order, then the links in the order you wrote them",
      default = Sort::AToZ
   )]
   sort_order:     Sort,
   #[setting(
      key = "autoRefresh",
      title = "Auto-refresh theme list",
      description = "Notice themes added to or removed from the folder",
      default = true
   )]
   auto_refresh:   bool,
   #[setting(
      key = "refreshSeconds",
      title = "Check the folder every (seconds)",
      description = "1 to 60",
      default = 2.0
   )]
   refresh_seconds: f64,
   #[setting(
      key = "showNotifications",
      title = "Show notifications",
      description = "Say when themes are added or removed",
      default = true
   )]
   show_notifications: bool,
   #[setting(
      key = "announceSwitch",
      title = "Name the theme when switching",
      description = "A short note with the new theme's name",
      default = true
   )]
   announce_switch: bool,
   #[setting(
      key = "remember",
      title = "Keep the theme after a restart",
      description = "Put the last theme you switched to back on when Discord starts",
      default = true
   )]
   remember:       bool,
   #[setting(
      key = "shortcuts",
      title = "Keyboard shortcuts",
      description = "Ctrl+Shift with the keys below while Discord is focused",
      default = true
   )]
   shortcuts:      bool,
   #[setting(
      key = "nextKey",
      title = "Next theme key",
      description = "Held with Ctrl+Shift. A letter, a digit, or a key name like right",
      default = "right"
   )]
   next_key:       String,
   #[setting(
      key = "previousKey",
      title = "Previous theme key",
      description = "Held with Ctrl+Shift",
      default = "left"
   )]
   previous_key:   String,
   #[setting(
      key = "enableKey",
      title = "Turn the theme on key",
      description = "Held with Ctrl+Shift",
      default = "up"
   )]
   enable_key:     String,
   #[setting(
      key = "disableKey",
      title = "Turn the theme off key",
      description = "Held with Ctrl+Shift",
      default = "down"
   )]
   disable_key:    String,
   #[setting(
      key = "reloadKey",
      title = "Reload the list key",
      description = "Held with Ctrl+Shift+Alt",
      default = "R"
   )]
   reload_key:     String,
   #[setting(
      key = "commands",
      title = "Add /theme commands",
      description = "/theme-next, /theme-previous, /theme-on, /theme-off, /theme-reload and /themes",
      default = true
   )]
   commands:       bool,
}

impl Options {
   fn order(&self) -> Order {
      match self.sort_order {
         Sort::AToZ => Order::AToZ,
         Sort::ZToA => Order::ZToA,
         Sort::AsListed => Order::AsListed,
      }
   }
}

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {
   Next,
   Previous,
   On,
   Off,
   Reload,
   List,
   Watch,
}


const SAVED: &str = "current";

#[derive(sunbird_sdk::FromJson)]
struct Saved {
   online: bool,
   id:     String,
}

#[derive(Default)]
struct State {
   items:       Vec<Item>,
   index:       usize,
   /// The theme on screen, if this plugin put one there.
   shown:       Option<(Kind, String)>,
   local_count: Option<usize>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
   static LOOK: RefCell<Option<Look>> = const { RefCell::new(None) };
   static SHORTCUTS: RefCell<Vec<Mounted>> = const { RefCell::new(Vec::new()) };
   static COMMANDS: RefCell<Vec<Command>> = const { RefCell::new(Vec::new()) };
   /// Bumped to stop an older folder watch.
   static WATCH: Cell<u64> = const { Cell::new(0) };
}

fn local_themes() -> Vec<Item> {
   match themes() {
      Ok(found) => {
         found
            .into_iter()
            .map(|theme| {
               Item {
                  name: theme.name,
                  id:   theme.file,
                  kind: Kind::Local,
               }
            })
            .collect()
      },
      Err(LookError::NotOnThisPlatform) => Vec::new(),
      Err(LookError::Failed(why)) => {
         write(Level::Warn, &format!("reading themes: {why}"));
         Vec::new()
      },
   }
}

fn build(options: &Options) -> (Vec<Item>, usize) {
   let local = if options.include_local { local_themes() } else { Vec::new() };
   let local_count = local.len();
   let mut items = local;
   if options.include_online {
      items.extend(logic::online(&options.theme_links));
   }
   logic::sort(&mut items, options.order());
   (items, local_count)
}

/// Rebuilds the list and keeps the place on the theme that was current.
fn refresh(options: &Options, announce: bool) {
   let (items, local_count) = build(options);
   let note = STATE.with_borrow_mut(|state| {
      let before = state.items.len();
      let current = state.items.get(state.index).map(|item| (item.kind, item.id.clone()));
      let shown = state.shown.clone();
      state.index = shown
         .or(current)
         .and_then(|(kind, id)| logic::find(&items, kind, &id))
         .unwrap_or(0);
      state.local_count = Some(local_count);
      let after = items.len();
      state.items = items;
      logic::change_note(before, after, "theme")
   });
   if announce
      && options.show_notifications
      && let Some(note) = note
   {
      toast(&note);
   }
}

async fn online_css(link: &str) -> Result<String, String> {
   let request = Request {
      method:  Method::Get,
      url:     logic::clean_link(link).to_owned(),
      headers: vec![],
      body:    None,
   };
   let response = fetch(request).await.map_err(|err| format!("{err:?}"))?;
   if !(200..300).contains(&response.status) {
      return Err(format!("the link answered {}", response.status));
   }
   String::from_utf8(response.body).map_err(|_| "the link did not send text".to_owned())
}

fn save(shown: Option<&Item>) {
   match shown {
      Some(item) => {
         let json = format!(
            "{{\"online\":{},\"id\":{}}}",
            item.kind == Kind::Online,
            logic::quote(&item.id)
         );
         if let Err(err) = storage::set(SAVED, &json) {
            write(Level::Warn, &format!("saving the theme: {}", err.name()));
         }
      },
      None => storage::delete(SAVED),
   }
}

/// Puts `item` on screen in place of whatever this plugin showed before.
async fn show(item: Item, announce: bool) -> Result<(), String> {
   let look = match item.kind {
      Kind::Local => apply_theme(&item.id),
      Kind::Online => theme_css(&online_css(&item.id).await?),
   };
   let look = match look {
      Ok(look) => look,
      Err(LookError::Failed(why)) => return Err(why),
      Err(LookError::NotOnThisPlatform) => return Err("themes need HaloCord on desktop".to_owned()),
   };
   // The old look goes first, so dropping it cannot take back the new one.
   LOOK.set(None);
   LOOK.set(Some(look));
   STATE.with_borrow_mut(|state| state.shown = Some((item.kind, item.id.clone())));
   save(Some(&item));
   if announce {
      toast(&format!("Theme: {}", item.name));
   }
   Ok(())
}

fn hide() {
   LOOK.set(None);
   STATE.with_borrow_mut(|state| state.shown = None);
   save(None);
}

fn current() -> Option<Item> {
   STATE.with_borrow(|state| state.items.get(state.index).cloned())
}

async fn switch(forward: bool) -> String {
   let item = STATE.with_borrow_mut(|state| {
      if state.items.is_empty() {
         return None;
      }
      state.index = logic::step(state.index, state.items.len(), forward);
      state.items.get(state.index).cloned()
   });
   let Some(item) = item else {
      return "No themes to switch between".to_owned();
   };
   let name = item.name.clone();
   match show(item, Options::load().announce_switch).await {
      Ok(()) => format!("Theme: {name}"),
      Err(why) => {
         write(Level::Warn, &format!("{name}: {why}"));
         toast(&format!("Could not load {name}"));
         format!("Could not load {name}: {why}")
      },
   }
}

/// Turns the current theme on or off, like the original's up and down arrows.
async fn toggle(on: bool) -> String {
   let Some(item) = current() else {
      return "No themes in the list".to_owned();
   };
   let showing = STATE.with_borrow(|state| state.shown.is_some());
   if on == showing {
      return if on { "A theme is already on" } else { "No theme is on" }.to_owned();
   }
   if !on {
      hide();
      return "Theme off".to_owned();
   }
   let name = item.name.clone();
   match show(item, false).await {
      Ok(()) => format!("Theme on: {name}"),
      Err(why) => format!("Could not load {name}: {why}"),
   }
}

fn reload() -> String {
   refresh(&Options::load(), false);
   let count = STATE.with_borrow(|state| state.items.len());
   let note = format!("Reloaded {count} themes");
   toast(&note);
   note
}

fn listing() -> String {
   STATE.with_borrow(|state| {
      if state.items.is_empty() {
         return "No themes. Add .theme.css files to the themes folder or links in the settings"
            .to_owned();
      }
      let mut out = String::from("Themes:");
      for (at, item) in state.items.iter().enumerate() {
         let on = state.shown.as_ref() == Some(&(item.kind, item.id.clone()));
         let mark = if on { " (on)" } else if at == state.index { " (current)" } else { "" };
         let place = if item.kind == Kind::Online { " [link]" } else { "" };
         out.push_str(&format!("\n{}. {}{place}{mark}", at + 1, item.name));
      }
      out
   })
}

fn sync_shortcuts(options: &Options) {
   SHORTCUTS.with_borrow_mut(|held| {
      held.clear();
      if !options.shortcuts {
         return;
      }
      let keys = [
         (Hook::Next, &options.next_key, false),
         (Hook::Previous, &options.previous_key, false),
         (Hook::On, &options.enable_key, false),
         (Hook::Off, &options.disable_key, false),
         (Hook::Reload, &options.reload_key, true),
      ];
      for (tag, key, alt) in keys {
         let key = key.trim();
         if key.is_empty() {
            continue;
         }
         let shortcut = Shortcut {
            key: key.to_owned(),
            ctrl: true,
            shift: true,
            alt,
         };
         match add_shortcut(tag.into(), &shortcut) {
            Ok(mounted) => held.push(mounted),
            Err(err) => write(Level::Info, &format!("no shortcut for {key}: {}", err.name())),
         }
      }
   });
}

fn sync_commands(wanted: bool) {
   COMMANDS.with_borrow_mut(|commands| {
      commands.clear();
      if !wanted {
         return;
      }
      let rows = [
         (Hook::Next, "theme-next", "Switch to the next theme"),
         (Hook::Previous, "theme-previous", "Switch to the previous theme"),
         (Hook::On, "theme-on", "Turn the current theme on"),
         (Hook::Off, "theme-off", "Turn the theme off and go back to Discord's look"),
         (Hook::Reload, "theme-reload", "Read the theme list again"),
         (Hook::List, "themes", "List the themes you can switch between"),
      ];
      for (hook, name, description) in rows {
         match register(hook.into(), name, description, None) {
            Ok(command) => commands.push(command),
            Err(err) => write(Level::Info, &format!("no /{name}: {err:?}")),
         }
      }
   });
}

fn start_watch(options: &Options) {
   let generation = WATCH.get() + 1;
   WATCH.set(generation);
   if options.auto_refresh && options.include_local {
      defer(Hook::Watch.into(), generation);
   }
}

/// One look at the folder; schedules the next while this watch is still the newest.
async fn watch(generation: u64) {
   let options = Options::load();
   let wait = (options.refresh_seconds.clamp(1.0, 60.0) * 1000.0) as u32;
   sleep(wait).await;
   if WATCH.get() != generation {
      return;
   }
   let count = local_themes().len();
   let before = STATE.with_borrow(|state| state.local_count);
   if let Some(before) = before
      && before != count
   {
      refresh(&options, false);
      if options.show_notifications
         && let Some(note) = logic::change_note(before, count, "local theme")
      {
         toast(&note);
      }
   }
   STATE.with_borrow_mut(|state| state.local_count = Some(count));
   defer(Hook::Watch.into(), generation);
}

/// Puts back the theme saved last time, when it is still in the list.
async fn restore() {
   let Some(saved) = storage::get(SAVED).and_then(|json| Saved::parse(&json)) else {
      return;
   };
   let kind = if saved.online { Kind::Online } else { Kind::Local };
   let item = STATE.with_borrow_mut(|state| {
      let at = logic::find(&state.items, kind, &saved.id)?;
      state.index = at;
      state.items.get(at).cloned()
   });
   if let Some(item) = item
      && let Err(why) = show(item, false).await
   {
      write(Level::Info, &format!("restoring the theme: {why}"));
   }
}

struct QuickThemeSwitcher;

#[sunbird_sdk::plugin(
   platform: "desktop",
   tags: Hook,
   settings: Options,
   grants: [http],
   description: "Step through your themes with Ctrl+Shift+arrow keys or /theme commands",
   version: "0.1.0",
   author: "HaloCord (from Equicord's QuickThemeSwitcher by prism)",
   enabled: false,
)]
impl Plugin for QuickThemeSwitcher {
   async fn init() -> Result<(), String> {
      let options = Options::load();
      refresh(&options, false);
      if options.remember {
         restore().await;
      }
      sync_shortcuts(&options);
      sync_commands(options.commands);
      start_watch(&options);
      Ok(())
   }

   async fn command(tag: Hook, _args: String, _place: Place) -> Outcome {
      let reply = match tag {
         Hook::Next => switch(true).await,
         Hook::Previous => switch(false).await,
         Hook::On => toggle(true).await,
         Hook::Off => toggle(false).await,
         Hook::Reload => reload(),
         Hook::List => listing(),
         Hook::Watch => return Outcome::None,
      };
      Outcome::Reply(reply)
   }

   async fn ui_event(tag: Hook, event: Event, _place: Place) {
      if !matches!(event, Event::Press) {
         return;
      }
      match tag {
         Hook::Next => {
            switch(true).await;
         },
         Hook::Previous => {
            switch(false).await;
         },
         Hook::On => {
            toggle(true).await;
         },
         Hook::Off => {
            toggle(false).await;
         },
         Hook::Reload => {
            reload();
         },
         _ => {},
      }
   }

   async fn deferred(tag: Hook, id: u64) {
      if let Hook::Watch = tag {
         watch(id).await;
      }
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      match key {
         OptionsKey::IncludeLocal
         | OptionsKey::IncludeOnline
         | OptionsKey::ThemeLinks
         | OptionsKey::SortOrder => {
            refresh(&options, true);
            start_watch(&options);
         },
         OptionsKey::AutoRefresh | OptionsKey::RefreshSeconds => start_watch(&options),
         OptionsKey::Shortcuts
         | OptionsKey::NextKey
         | OptionsKey::PreviousKey
         | OptionsKey::EnableKey
         | OptionsKey::DisableKey
         | OptionsKey::ReloadKey => sync_shortcuts(&options),
         OptionsKey::Commands => sync_commands(options.commands),
         OptionsKey::Remember if !options.remember => storage::delete(SAVED),
         _ => {},
      }
   }
}
