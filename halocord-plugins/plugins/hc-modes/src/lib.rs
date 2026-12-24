mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::{
   commands_handler::Outcome,
   ui_handler::Event,
};
use logic::{
   Auto,
   Custom,
   ENVELOPE_KIND,
   FILE_ENDINGS,
   STATUSES,
   clip,
   object,
   quoted,
};
use sunbird::plugin::{
   appearance::{
      Look,
      apply_theme,
      themes,
   },
   commands::{
      Argument,
      Command,
      Parameter,
      ParameterKind,
      Suggestion,
      declare,
   },
   discord::get,
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   entities::Message,
   host::{
      current_user,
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
   json::Value,
   storage,
   types::{
      Icon,
      Place,
   },
   ui::{
      Action,
      Align,
      Button,
      ButtonStyle,
      Choice,
      Component,
      Dialog,
      DialogSize,
      Input,
      InputStyle,
      MessageAction,
      Mounted,
      Node,
      Scroll,
      Select,
      SelectEntry,
      Space,
      Stack,
      Text,
      TextStyle,
      Toggle,
      UiError,
      add_message_action,
      choose,
      copy,
      current_place,
      mount,
      open_dialog,
      toast,
   },
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "autoSwitch",
      title = "Switch by itself",
      description = "Turn on a mode when its time window starts or you open one of its servers, and go back to the default mode after",
      default = true
   )]
   auto:     bool,
   #[setting(
      key = "checkSeconds",
      title = "Check every (seconds)",
      description = "How often the time and the open server are checked for switching",
      default = 5.0
   )]
   check:    f64,
   #[setting(
      key = "deviceTimeZone",
      title = "Use this computer's time zone",
      description = "Read time windows in this computer's time zone, daylight saving included. Turn off to set one below",
      default = true
   )]
   device:   bool,
   #[setting(
      key = "utcOffset",
      title = "Time zone when not using the computer's",
      description = "Hours ahead of UTC. 11 for Sydney in summer, -5 for New York in winter",
      default = 0.0
   )]
   offset:   f64,
   #[setting(
      key = "accountButton",
      title = "Button by your name",
      description = "A Modes button in the account row at the foot of the channel list",
      default = true
   )]
   button:   bool,
   #[setting(key = "command", title = "Command name", description = "Type /mode to open the window, or /mode Work to switch", default = "mode")]
   command:  String,
   #[setting(
      key = "showToasts",
      title = "Show notices",
      description = "Show a notice when a mode is switched on",
      default = true
   )]
   toasts:   bool,
}

impl Options {
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped to a small positive range")]
   fn check_ms(&self) -> u32 {
      (self.check.clamp(1.0, 300.0) * 1000.0) as u32
   }

   #[expect(clippy::cast_possible_truncation, reason = "clamped to real time zones")]
   fn offset_minutes(&self) -> i64 {
      let manual = (self.offset.clamp(-14.0, 14.0) * 60.0).round() as i64;
      if self.device { local_offset(now()).map_or(manual, |seconds| i64::from(seconds) / 60) } else { manual }
   }
}

#[derive(Clone, Debug)]
struct Mode {
   id:      String,
   name:    String,
   emoji:   Option<String>,
   status:  Option<String>,
   custom:  Custom,
   /// `None` leaves the theme alone; an empty list goes back to Discord's own look.
   themes:  Option<Vec<String>>,
   /// TestCord's plugin switches, kept so a shared file goes back out whole. Sunbird can't switch plugins.
   plugins: Option<String>,
   auto:    Option<Auto>,
   default: bool,
}

impl Mode {
   fn title(&self) -> String {
      self.emoji.as_ref().map_or_else(|| self.name.clone(), |emoji| format!("{emoji} {}", self.name))
   }
}

const TICK: u32 = 0;
const COMMAND: u32 = 1;
const IMPORT: u32 = 2;
const ROOT: u32 = 3;
const CLOSE: u32 = 4;
const NEW: u32 = 5;
const BLANK: u32 = 6;
const PASTE: u32 = 7;
const BUTTON: u32 = 8;
const SAVE: u32 = 20;
const CANCEL: u32 = 21;
const NAME: u32 = 22;
const EMOJI: u32 = 23;
const STATUS: u32 = 24;
const CUSTOM: u32 = 25;
const CUSTOM_TEXT: u32 = 26;
const CUSTOM_EMOJI: u32 = 27;
const THEME: u32 = 28;
const TRIGGER: u32 = 29;
const TIMES: u32 = 30;
const SERVERS: u32 = 31;
const HERE: u32 = 32;
const DEFAULT: u32 = 33;
/// Each mode's buttons are tagged from here, eight per row.
const ROWS: u32 = 1000;
const APPLY: u32 = 0;
const EDIT: u32 = 1;
const SHARE: u32 = 2;
const DELETE: u32 = 3;

#[derive(Default)]
struct State {
   modes:     Vec<Mode>,
   active:    Option<String>,
   loaded:    bool,
   /// The mode auto switching turned on, so it knows when to go back to the default.
   auto_on:   Option<String>,
   last_best: Option<Option<String>>,
   ticks:     u64,
   look:      Option<Look>,
   command:   Option<Command>,
   import:    Option<Action>,
   button:    Option<(Node, Mounted)>,
   dialog:    Option<Mounted>,
   body:      Option<Node>,
   summary:   Option<Node>,
   shown:     Vec<Node>,
   /// The mode being edited, and its place in the list when it already exists.
   draft:     Option<(Mode, Option<usize>)>,
   times:     String,
   servers:   String,
   counter:   u64,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn new_id() -> String {
   STATE.with_borrow_mut(|state| {
      state.counter += 1;
      format!("{:x}-{:x}", now(), state.counter)
   })
}

fn text(value: &Value, key: &str) -> Option<String> {
   value.get(key).and_then(|v| v.text())
}

/// A mode from TestCord's JSON, tidied the way TestCord tidies a shared file.
fn read_mode(raw: &Value, fresh_id: bool) -> Option<Mode> {
   let name = clip(&text(raw, "name")?, 60);
   let custom = match raw.get("customStatus") {
      None => Custom::Leave,
      Some(value) => match text(&value, "text") {
         Some(words) => Custom::Set {
            text:  clip(&words, 128),
            emoji: text(&value, "emojiName").map(|e| clip(&e, 64)).filter(|e| !e.is_empty()),
         },
         None => Custom::Clear,
      },
   };
   let auto = raw.get("auto").and_then(|auto| match text(&auto, "kind").as_deref() {
      Some("time") => Some(Auto::Time {
         start: clip(&text(&auto, "start")?, 5),
         end:   clip(&text(&auto, "end")?, 5),
      }),
      Some("guild") => Some(Auto::Guild(logic::ids(
         &auto.get("guildIds")?.items().iter().filter_map(Value::text).collect::<Vec<_>>().join(" "),
      ))),
      Some("game") => Some(Auto::Game(auto.get("games")?.items().iter().filter_map(Value::text).take(20).collect())),
      _ => None,
   });
   let plugins = raw.get("plugins").filter(|p| !p.entries().is_empty()).map(|p| p.to_text());
   Some(Mode {
      id: if fresh_id { new_id() } else { text(raw, "id").unwrap_or_else(new_id) },
      name: if name.is_empty() { "Shared mode".to_owned() } else { name },
      emoji: text(raw, "emoji").map(|e| clip(&e, 8)).filter(|e| !e.is_empty()),
      status: text(raw, "status").filter(|s| STATUSES.iter().any(|(key, _)| key == s)),
      custom,
      themes: raw.get("themes").map(|list| list.items().iter().filter_map(Value::text).take(30).collect()),
      plugins,
      auto,
      default: raw.get("isDefault").and_then(|d| d.boolean()).unwrap_or(false),
   })
}

fn mode_json(mode: &Mode) -> String {
   let mut fields = vec![("id", quoted(&mode.id)), ("name", quoted(&mode.name))];
   if let Some(emoji) = &mode.emoji {
      fields.push(("emoji", quoted(emoji)));
   }
   if let Some(status) = &mode.status {
      fields.push(("status", quoted(status)));
   }
   match &mode.custom {
      Custom::Leave => {},
      Custom::Clear => fields.push(("customStatus", "null".to_owned())),
      Custom::Set { text, emoji } => {
         let mut inner = vec![("text", quoted(text))];
         if let Some(emoji) = emoji {
            inner.push(("emojiName", quoted(emoji)));
         }
         fields.push(("customStatus", object(&inner)));
      },
   }
   if let Some(list) = &mode.themes {
      let list: Vec<String> = list.iter().map(|t| quoted(t)).collect();
      fields.push(("themes", format!("[{}]", list.join(","))));
   }
   if let Some(plugins) = &mode.plugins {
      fields.push(("plugins", plugins.clone()));
   }
   match &mode.auto {
      None => {},
      Some(Auto::Time { start, end }) => {
         fields.push(("auto", object(&[("kind", quoted("time")), ("start", quoted(start)), ("end", quoted(end))])));
      },
      Some(Auto::Guild(ids)) => {
         let ids: Vec<String> = ids.iter().map(|id| quoted(&id.to_string())).collect();
         fields.push(("auto", object(&[("kind", quoted("guild")), ("guildIds", format!("[{}]", ids.join(",")))])));
      },
      Some(Auto::Game(games)) => {
         let games: Vec<String> = games.iter().map(|g| quoted(g)).collect();
         fields.push(("auto", object(&[("kind", quoted("game")), ("games", format!("[{}]", games.join(",")))])));
      },
   }
   if mode.default {
      fields.push(("isDefault", "true".to_owned()));
   }
   object(&fields)
}

fn load() {
   if STATE.with_borrow(|state| state.loaded) {
      return;
   }
   let stored = storage::get("modes").and_then(|json| Value::parse(&json));
   let modes = stored
      .as_ref()
      .and_then(|v| v.get("modes"))
      .map(|list| list.items().iter().filter_map(|raw| read_mode(raw, false)).collect())
      .unwrap_or_default();
   let active = stored.as_ref().and_then(|v| text(v, "activeId"));
   STATE.with_borrow_mut(|state| {
      state.modes = modes;
      state.active = active;
      state.loaded = true;
   });
}

fn save() {
   let json = STATE.with_borrow(|state| {
      let modes: Vec<String> = state.modes.iter().map(mode_json).collect();
      let active = state.active.as_deref().map_or_else(|| "null".to_owned(), quoted);
      object(&[("modes", format!("[{}]", modes.join(","))), ("activeId", active)])
   });
   if storage::set("modes", &json).is_err() {
      toast("Modes: couldn't save your modes");
   }
}

fn notify(text: &str) {
   if Options::load().toasts {
      toast(text);
   }
}

/// Finds a theme by its file or name, since TestCord's shared files name Vencord theme files.
fn theme_file(wanted: &str) -> Option<String> {
   let list = themes().ok()?;
   let plain = |s: &str| s.trim().to_lowercase().trim_end_matches(".css").trim_end_matches(".theme").to_owned();
   let wanted = plain(wanted);
   list.into_iter().find(|t| plain(&t.file) == wanted || plain(&t.name) == wanted).map(|t| t.file)
}

async fn apply(mode: &Mode) {
   let mut problems = Vec::new();
   if let Some(body) = logic::settings_body(mode.status.as_deref(), &mode.custom) {
      let result = send(Write {
         method: WriteMethod::Patch,
         path:   "/users/@me/settings".to_owned(),
         body:   Some(body),
      })
      .await;
      match result {
         Ok(response) if (200..300).contains(&response.status) => {},
         Ok(response) => problems.push(format!("status not changed (HTTP {})", response.status)),
         Err(err) => problems.push(format!("status not changed ({})", err.name())),
      }
   }
   if let Some(list) = &mode.themes {
      match list.iter().find_map(|wanted| theme_file(wanted)) {
         Some(file) => match apply_theme(&file) {
            Ok(look) => STATE.with_borrow_mut(|state| state.look = Some(look)),
            Err(_) => problems.push("theme not applied".to_owned()),
         },
         None if list.is_empty() => STATE.with_borrow_mut(|state| state.look = None),
         None => problems.push(format!("no theme named {} in your themes folder", list.join(" or "))),
      }
   }
   STATE.with_borrow_mut(|state| state.active = Some(mode.id.clone()));
   save();
   if problems.is_empty() {
      notify(&format!("Mode: {}", mode.title()));
   } else {
      toast(&format!("Mode {}: {}", mode.title(), problems.join(", ")));
   }
   redraw();
}

async fn apply_by_hand(at: usize) {
   let Some(mode) = STATE.with_borrow_mut(|state| {
      state.auto_on = None;
      state.modes.get(at).cloned()
   }) else {
      return;
   };
   apply(&mode).await;
}

/// TestCord's evaluateAuto: switch to the best matching mode, or back to the default when the one
/// it switched on stops matching.
async fn evaluate() {
   let options = Options::load();
   if !options.auto {
      return;
   }
   let minutes = logic::local_minutes(now(), options.offset_minutes());
   let guild = current_place().guild;
   let (best, active, auto_on, default) = STATE.with_borrow(|state| {
      let autos: Vec<Option<Auto>> = state.modes.iter().map(|m| m.auto.clone()).collect();
      let best = logic::best(&autos, minutes, guild).and_then(|at| state.modes.get(at).cloned());
      (best, state.active.clone(), state.auto_on.clone(), state.modes.iter().find(|m| m.default).cloned())
   });
   let best_id = best.as_ref().map(|m| m.id.clone());
   if STATE.with_borrow(|state| state.last_best.as_ref() == Some(&best_id)) {
      return;
   }
   STATE.with_borrow_mut(|state| state.last_best = Some(best_id));
   if let Some(best) = best {
      if active.as_deref() != Some(best.id.as_str()) {
         apply(&best).await;
      }
      STATE.with_borrow_mut(|state| state.auto_on = Some(best.id));
   } else if active.is_some()
      && active == auto_on
      && let Some(default) = default.filter(|d| Some(&d.id) != active.as_ref())
   {
      apply(&default).await;
      STATE.with_borrow_mut(|state| state.auto_on = Some(default.id));
   }
}

fn restart_ticks() {
   let tick = STATE.with_borrow_mut(|state| {
      state.ticks += 1;
      state.last_best = None;
      state.auto_on = None;
      state.ticks
   });
   defer(TICK, tick);
}

fn place_command(name: &str) {
   STATE.with_borrow_mut(|state| state.command = None);
   let parameter = Parameter {
      name:        "name".to_owned(),
      description: "The mode to switch to. Leave empty to open the Modes window".to_owned(),
      kind:        ParameterKind::Text,
      required:    false,
   };
   let name = name.trim().trim_start_matches('/').to_lowercase();
   match declare(COMMAND, &name, "Switches to one of your modes, or opens the Modes window", None, &[parameter]) {
      Ok(command) => {
         let _ = command.suggest("name");
         STATE.with_borrow_mut(|state| state.command = Some(command));
      },
      Err(err) => toast(&format!("Modes: /{name} is unavailable ({err:?})")),
   }
}

fn set_button(on: bool) {
   STATE.with_borrow_mut(|state| state.button = None);
   if !on {
      return;
   }
   let made = Node::create(BUTTON, &Component::Button(Button {
      label:    "Modes".to_owned(),
      icon:     Some(Icon::Mana("Layers".to_owned())),
      style:    ButtonStyle::Icon,
      active:   false,
      disabled: false,
   }))
   .and_then(|node| mount(sunbird_sdk::Slot::AccountActions.name(), &node).map(|mounted| (node, mounted)));
   if let Ok(button) = made {
      STATE.with_borrow_mut(|state| state.button = Some(button));
   }
}

fn stack(gap: Space, align: Align) -> Stack {
   Stack {
      gap,
      align,
      wrap: true,
   }
}

fn words(value: String, style: TextStyle) -> Component {
   Component::Text(Text {
      value,
      style,
      color: None,
   })
}

fn button(label: &str, style: ButtonStyle) -> Component {
   Component::Button(Button {
      label: label.to_owned(),
      icon: None,
      style,
      active: false,
      disabled: false,
   })
}

fn input(initial: &str, placeholder: &str) -> Component {
   Component::Input(Input {
      initial:     initial.to_owned(),
      placeholder: placeholder.to_owned(),
      style:       InputStyle::Plain,
      multiline:   false,
   })
}

fn select(tag: u32, entries: &[(String, String)], selected: &str) -> Result<Node, UiError> {
   Node::create_select(tag, &Select {
      entries:  entries.iter().map(|(value, label)| SelectEntry { value: value.clone(), label: label.clone() }).collect(),
      selected: Some(selected.to_owned()),
   })
}

fn describe(mode: &Mode, offset: i64) -> String {
   let mut parts = Vec::new();
   if let Some(status) = &mode.status {
      parts.push(logic::status_label(status).to_owned());
   }
   match &mode.custom {
      Custom::Leave => {},
      Custom::Clear => parts.push("clears the custom status".to_owned()),
      Custom::Set { text, .. } => parts.push(format!("custom status \"{text}\"")),
   }
   match mode.themes.as_deref() {
      None => {},
      Some([]) => parts.push("Discord's own look".to_owned()),
      Some(list) => parts.push(format!("theme {}", list.join(", "))),
   }
   match &mode.auto {
      None => {},
      Some(Auto::Time { start, end }) => parts.push(format!("on from {start} to {end} ({})", logic::zone(offset))),
      Some(Auto::Guild(ids)) => parts.push(format!("on in {} server{}", ids.len(), if ids.len() == 1 { "" } else { "s" })),
      Some(Auto::Game(_)) => parts.push("game trigger (not available in HaloCord)".to_owned()),
   }
   if mode.plugins.is_some() {
      parts.push("plugin switches kept but not used".to_owned());
   }
   if mode.default {
      parts.push("default".to_owned());
   }
   if parts.is_empty() { "Changes nothing yet. Edit it to pick what it does.".to_owned() } else { parts.join(", ") }
}

fn list_view(body: &Node, options: &Options) -> Result<Vec<Node>, UiError> {
   let offset = options.offset_minutes();
   let (modes, active) = STATE.with_borrow(|state| (state.modes.clone(), state.active.clone()));
   let mut out = Vec::new();
   if modes.is_empty() {
      let empty = Node::create(ROOT, &words("No modes yet. Make one from your current status, or a blank one.".to_owned(), TextStyle::Muted))?;
      body.insert(&empty, None);
      out.push(empty);
   }
   let scroll = Node::create(ROOT, &Component::Scroll(Scroll {
      max_height: Some(380),
      columns:    1,
   }))?;
   for (at, mode) in modes.iter().enumerate() {
      #[expect(clippy::cast_possible_truncation, reason = "a person keeps a handful of modes")]
      let tag = |what: u32| ROWS + at as u32 * 8 + what;
      let card = Node::create(ROOT, &Component::Column(stack(Space::Xs, Align::Stretch)))?;
      let on = active.as_deref() == Some(mode.id.as_str());
      let title = if on { format!("{} (on)", mode.title()) } else { mode.title() };
      card.insert(&Node::create(ROOT, &words(title, TextStyle::Label))?, None);
      card.insert(&Node::create(ROOT, &words(describe(mode, offset), TextStyle::Muted))?, None);
      let controls = Node::create(ROOT, &Component::Row(stack(Space::Sm, Align::Center)))?;
      controls.insert(&Node::create(tag(APPLY), &button("Switch on", ButtonStyle::Primary))?, None);
      controls.insert(&Node::create(tag(EDIT), &button("Edit", ButtonStyle::Secondary))?, None);
      controls.insert(&Node::create(tag(SHARE), &button("Copy to share", ButtonStyle::Ghost))?, None);
      controls.insert(&Node::create(tag(DELETE), &button("Delete", ButtonStyle::Danger))?, None);
      card.insert(&controls, None);
      scroll.insert(&card, None);
   }
   body.insert(&scroll, None);
   out.push(scroll);
   let paste = Node::create(PASTE, &input("", "Paste a shared mode here and press Enter"))?;
   body.insert(&paste, None);
   out.push(paste);
   Ok(out)
}

fn edit_view(body: &Node) -> Result<Vec<Node>, UiError> {
   let Some((mode, _)) = STATE.with_borrow(|state| state.draft.clone()) else {
      return Ok(Vec::new());
   };
   let (times, servers) = STATE.with_borrow(|state| (state.times.clone(), state.servers.clone()));
   let form = Node::create(ROOT, &Component::Column(stack(Space::Sm, Align::Stretch)))?;
   let label = |value: &str| Node::create(ROOT, &words(value.to_owned(), TextStyle::Label));
   form.insert(&label("Name and emoji")?, None);
   let top = Node::create(ROOT, &Component::Row(stack(Space::Sm, Align::Center)))?;
   top.insert(&Node::create(NAME, &input(&mode.name, "Work, Gaming, Sleep..."))?, None);
   top.insert(&Node::create(EMOJI, &input(mode.emoji.as_deref().unwrap_or(""), "Emoji"))?, None);
   form.insert(&top, None);

   form.insert(&label("Status")?, None);
   let mut statuses = vec![(String::new(), "Leave as it is".to_owned())];
   statuses.extend(STATUSES.iter().map(|(key, name)| ((*key).to_owned(), (*name).to_owned())));
   form.insert(&select(STATUS, &statuses, mode.status.as_deref().unwrap_or(""))?, None);

   form.insert(&label("Custom status")?, None);
   let customs = [("leave", "Leave as it is"), ("clear", "Clear it"), ("set", "Set it to")].map(|(v, l)| (v.to_owned(), l.to_owned()));
   let (kind, words_now, emoji_now) = match &mode.custom {
      Custom::Leave => ("leave", String::new(), String::new()),
      Custom::Clear => ("clear", String::new(), String::new()),
      Custom::Set { text, emoji } => ("set", text.clone(), emoji.clone().unwrap_or_default()),
   };
   form.insert(&select(CUSTOM, &customs, kind)?, None);
   if kind == "set" {
      let row = Node::create(ROOT, &Component::Row(stack(Space::Sm, Align::Center)))?;
      row.insert(&Node::create(CUSTOM_TEXT, &input(&words_now, "What it says"))?, None);
      row.insert(&Node::create(CUSTOM_EMOJI, &input(&emoji_now, "Emoji"))?, None);
      form.insert(&row, None);
   }

   form.insert(&label("Theme")?, None);
   let mut looks = vec![(String::new(), "Leave as it is".to_owned()), ("\u{0}".to_owned(), "Discord's own look".to_owned())];
   looks.extend(themes().unwrap_or_default().into_iter().map(|t| (t.file, t.name)));
   let picked = match mode.themes.as_deref() {
      None => String::new(),
      Some([]) => "\u{0}".to_owned(),
      Some([first, ..]) => theme_file(first).unwrap_or_else(|| first.clone()),
   };
   if !picked.is_empty() && !looks.iter().any(|(file, _)| *file == picked) {
      looks.push((picked.clone(), format!("{picked} (not in your themes folder)")));
   }
   form.insert(&select(THEME, &looks, &picked)?, None);

   form.insert(&label("Switch on by itself")?, None);
   let triggers = [("none", "Only by hand"), ("time", "Between two times"), ("guild", "In chosen servers")].map(|(v, l)| (v.to_owned(), l.to_owned()));
   let trigger = match &mode.auto {
      None | Some(Auto::Game(_)) => "none",
      Some(Auto::Time { .. }) => "time",
      Some(Auto::Guild(_)) => "guild",
   };
   form.insert(&select(TRIGGER, &triggers, trigger)?, None);
   match trigger {
      "time" => form.insert(&Node::create(TIMES, &input(&times, "22:00-07:00"))?, None),
      "guild" => {
         let row = Node::create(ROOT, &Component::Row(stack(Space::Sm, Align::Center)))?;
         row.insert(&Node::create(SERVERS, &input(&servers, "Server IDs, separated by spaces"))?, None);
         row.insert(&Node::create(HERE, &button("Add this server", ButtonStyle::Secondary))?, None);
         form.insert(&row, None);
      },
      _ => {},
   }
   if matches!(mode.auto, Some(Auto::Game(_))) {
      form.insert(&Node::create(ROOT, &words("This mode came with a game trigger. HaloCord can't see running games, so it stays off.".to_owned(), TextStyle::Muted))?, None);
   }
   form.insert(
      &Node::create(DEFAULT, &Component::Toggle(Toggle {
         label: "Default: come back to this when a switched-on mode stops matching".to_owned(),
         on:    mode.default,
      }))?,
      None,
   );
   let controls = Node::create(ROOT, &Component::Row(stack(Space::Sm, Align::End)))?;
   controls.insert(&Node::create(CANCEL, &button("Cancel", ButtonStyle::Secondary))?, None);
   controls.insert(&Node::create(SAVE, &button("Save", ButtonStyle::Primary))?, None);
   form.insert(&controls, None);
   body.insert(&form, None);
   Ok(vec![form])
}

/// Rebuilds the window's body for the list or the editor.
fn redraw() {
   let options = Options::load();
   let old = STATE.with_borrow_mut(|state| std::mem::take(&mut state.shown));
   let editing = STATE.with_borrow(|state| state.draft.is_some());
   let summary = STATE.with_borrow(|state| {
      let active = state.active.as_ref().and_then(|id| state.modes.iter().find(|m| &m.id == id)).map_or_else(|| "none".to_owned(), Mode::title);
      format!(
         "{} modes. On now: {active}. Switching by itself is {}. Times in {}.",
         state.modes.len(),
         if options.auto { "on" } else { "off" },
         logic::zone(options.offset_minutes())
      )
   });
   // The views only read the state, so they can run while the window's nodes are borrowed.
   let shown = STATE.with_borrow(|state| {
      let body = state.body.as_ref()?;
      for node in &old {
         body.remove(node);
      }
      if let Some(node) = &state.summary {
         let _ = node.update(&words(summary, TextStyle::Muted));
      }
      Some(if editing { edit_view(body) } else { list_view(body, &options) })
   });
   let Some(shown) = shown else {
      return;
   };
   let shown = shown.unwrap_or_else(|err| {
      toast(&format!("Modes: couldn't draw the window ({})", err.name()));
      Vec::new()
   });
   STATE.with_borrow_mut(|state| state.shown = shown);
}

fn open_window() {
   load();
   let built = (|| -> Result<(Mounted, Node, Node), UiError> {
      let root = Node::create(ROOT, &Component::Column(stack(Space::Sm, Align::Stretch)))?;
      let summary = Node::create(ROOT, &words(String::new(), TextStyle::Muted))?;
      root.insert(&summary, None);
      let body = Node::create(ROOT, &Component::Column(stack(Space::Sm, Align::Stretch)))?;
      root.insert(&body, None);
      let footer = Node::create(ROOT, &Component::Row(stack(Space::Sm, Align::End)))?;
      footer.insert(&Node::create(BLANK, &button("New blank mode", ButtonStyle::Secondary))?, None);
      footer.insert(&Node::create(NEW, &button("New from my status", ButtonStyle::Secondary))?, None);
      footer.insert(&Node::create(CLOSE, &button("Close", ButtonStyle::Primary))?, None);
      let dialog = open_dialog(
         &Dialog {
            title:    "Modes".to_owned(),
            subtitle: Some("Switch status, custom status and theme together".to_owned()),
            size:     DialogSize::Medium,
         },
         &root,
         Some(&footer),
      )?;
      Ok((dialog, summary, body))
   })();
   match built {
      Ok((dialog, summary, body)) => {
         STATE.with_borrow_mut(|state| {
            state.dialog = Some(dialog);
            state.summary = Some(summary);
            state.body = Some(body);
            state.shown.clear();
            state.draft = None;
         });
         redraw();
      },
      Err(err) => toast(&format!("Modes: couldn't open the window ({})", err.name())),
   }
}

fn close() {
   STATE.with_borrow_mut(|state| {
      state.dialog = None;
      state.body = None;
      state.summary = None;
      state.shown.clear();
      state.draft = None;
   });
}

fn start_edit(mode: Mode, at: Option<usize>) {
   let times = match &mode.auto {
      Some(Auto::Time { start, end }) => format!("{start}-{end}"),
      _ => String::new(),
   };
   let servers = match &mode.auto {
      Some(Auto::Guild(ids)) => ids.iter().map(u64::to_string).collect::<Vec<_>>().join(" "),
      _ => String::new(),
   };
   STATE.with_borrow_mut(|state| {
      state.draft = Some((mode, at));
      state.times = times;
      state.servers = servers;
   });
   redraw();
}

fn edit_draft(f: impl FnOnce(&mut Mode), redraw_after: bool) {
   STATE.with_borrow_mut(|state| {
      if let Some((mode, _)) = state.draft.as_mut() {
         f(mode);
      }
   });
   if redraw_after {
      redraw();
   }
}

fn save_draft() {
   let (times, servers) = STATE.with_borrow(|state| (state.times.clone(), state.servers.clone()));
   let Some((mut mode, at)) = STATE.with_borrow(|state| state.draft.clone()) else {
      return;
   };
   mode.name = clip(&mode.name, 60);
   if mode.name.is_empty() {
      toast("Give the mode a name first");
      return;
   }
   match &mode.auto {
      Some(Auto::Time { .. }) => match logic::window(&times) {
         Some((start, end)) => mode.auto = Some(Auto::Time { start, end }),
         None => {
            toast("Type the times like 22:00-07:00");
            return;
         },
      },
      Some(Auto::Guild(_)) => {
         let ids = logic::ids(&servers);
         if ids.is_empty() {
            toast("Add at least one server");
            return;
         }
         mode.auto = Some(Auto::Guild(ids));
      },
      _ => {},
   }
   if let Custom::Set { text, .. } = &mode.custom
      && text.trim().is_empty()
   {
      mode.custom = Custom::Clear;
   }
   STATE.with_borrow_mut(|state| {
      if mode.default {
         for other in &mut state.modes {
            other.default = false;
         }
      }
      match at.filter(|at| *at < state.modes.len()) {
         Some(at) => state.modes[at] = mode,
         None => state.modes.push(mode),
      }
      state.draft = None;
      state.last_best = None;
   });
   save();
   redraw();
}

async fn from_status() {
   let response = get("/users/@me/settings".to_owned()).await;
   let settings = match response {
      Ok(response) if response.status == 200 => Value::parse(&response.body),
      _ => None,
   };
   let Some(settings) = settings else {
      toast("Modes: couldn't read your status");
      return;
   };
   let custom = settings.get("custom_status").and_then(|custom| {
      text(&custom, "text").filter(|t| !t.is_empty()).map(|words| Custom::Set {
         text:  words,
         emoji: text(&custom, "emoji_name").filter(|e| !e.is_empty()),
      })
   });
   let mode = Mode {
      id:      new_id(),
      name:    String::new(),
      emoji:   None,
      status:  text(&settings, "status").filter(|s| STATUSES.iter().any(|(key, _)| key == s)),
      custom:  custom.unwrap_or(Custom::Clear),
      themes:  None,
      plugins: None,
      auto:    None,
      default: false,
   };
   start_edit(mode, None);
}

fn import_text(raw: &str) -> Result<String, String> {
   let value = Value::parse(raw.trim().trim_matches('`').trim_start_matches("json").trim()).ok_or("That isn't a shared mode")?;
   let inner = if text(&value, "kind").as_deref() == Some(ENVELOPE_KIND) || text(&value, "kind").as_deref() == Some("kitcord-mode") {
      value.get("mode").ok_or("That file has no mode in it")?
   } else {
      value
   };
   let mode = read_mode(&inner, true).ok_or("That isn't a valid mode")?;
   let name = mode.title();
   STATE.with_borrow_mut(|state| {
      let mut mode = mode;
      mode.default = false;
      state.modes.push(mode);
   });
   save();
   redraw();
   Ok(name)
}

fn share_text(mode: &Mode) -> String {
   let mut inner = mode.clone();
   inner.default = false;
   let sender = object(&[("id", quoted(&current_user().map(|id| id.to_string()).unwrap_or_default())), ("username", quoted("HaloCord"))]);
   object(&[
      ("v", "1".to_owned()),
      ("kind", quoted(ENVELOPE_KIND)),
      ("sender", sender),
      ("created", now().to_string()),
      ("mode", mode_json(&inner)),
   ])
}

fn mode_file(message: &Message) -> Option<String> {
   message.attachments().into_iter().find_map(|file| {
      let name = file.filename()?.to_lowercase();
      if FILE_ENDINGS.iter().any(|end| name.ends_with(end)) { file.url() } else { None }
   })
}

async fn row_action(at: usize, what: u32) {
   let Some(mode) = STATE.with_borrow(|state| state.modes.get(at).cloned()) else {
      return;
   };
   match what {
      APPLY => apply_by_hand(at).await,
      EDIT => start_edit(mode, Some(at)),
      SHARE => {
         copy(&share_text(&mode));
         toast("Copied. Paste it to a friend; they import it with Import mode on the message, or paste it in their Modes window");
      },
      DELETE => {
         let picks = vec![
            Choice {
               label:  "Delete".to_owned(),
               icon:   None,
               danger: true,
            },
            Choice {
               label:  "Keep it".to_owned(),
               icon:   None,
               danger: false,
            },
         ];
         if choose(Some(format!("Delete {}?", mode.title())), None, picks).await == Some(0) {
            STATE.with_borrow_mut(|state| {
               state.modes.retain(|m| m.id != mode.id);
               if state.active.as_deref() == Some(mode.id.as_str()) {
                  state.active = None;
               }
               state.last_best = None;
            });
            save();
            redraw();
         }
      },
      _ => {},
   }
}

struct Modes;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [discord_read, discord_write, http],
   description: "Save sets of status, custom status and theme as modes, switch with one click or /mode, and let them switch by time or server",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for Modes {
   async fn init() -> Result<(), String> {
      load();
      let options = Options::load();
      place_command(&options.command);
      set_button(options.button);
      let action = MessageAction {
         row:         Choice {
            label:  "Import mode".to_owned(),
            icon:   None,
            danger: false,
         },
         priority:    0,
         conditional: true,
         children:    Vec::new(),
      };
      let import = add_message_action(IMPORT, &action).map_err(|err| format!("message action: {}", err.name()))?;
      STATE.with_borrow_mut(|state| state.import = Some(import));
      restart_ticks();
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      match key {
         OptionsKey::Command => place_command(&settings.command),
         OptionsKey::Button => set_button(settings.button),
         OptionsKey::Auto | OptionsKey::Check | OptionsKey::Device | OptionsKey::Offset => {
            restart_ticks();
            redraw();
         },
         OptionsKey::Toasts => {},
      }
   }

   async fn deferred(_tag: u32, id: u64) {
      if STATE.with_borrow(|state| state.ticks) != id {
         return;
      }
      evaluate().await;
      sleep(Options::load().check_ms()).await;
      if STATE.with_borrow(|state| state.ticks) == id {
         defer(TICK, id);
      }
   }

   async fn command(_tag: u32, args: String, _place: Place) -> Outcome {
      load();
      let wanted = args.trim().to_lowercase();
      if wanted.is_empty() {
         open_window();
         return Outcome::None;
      }
      let found = STATE.with_borrow(|state| {
         state
            .modes
            .iter()
            .position(|m| m.name.to_lowercase() == wanted)
            .or_else(|| state.modes.iter().position(|m| m.name.to_lowercase().starts_with(&wanted)))
      });
      match found {
         Some(at) => {
            apply_by_hand(at).await;
            Outcome::None
         },
         None => Outcome::Reply(format!("No mode called \"{}\". Type /{} to see your modes.", args.trim(), Options::load().command.trim())),
      }
   }

   async fn suggestions(_tag: u32, _parameter: String, typed: String, _arguments: Vec<Argument>, _place: Place) -> Vec<Suggestion> {
      load();
      let typed = typed.trim().to_lowercase();
      STATE.with_borrow(|state| {
         state
            .modes
            .iter()
            .filter(|m| m.name.to_lowercase().contains(&typed))
            .take(25)
            .map(|m| Suggestion { label: m.title(), value: m.name.clone() })
            .collect()
      })
   }

   fn action_visible(_tag: u32, message: &Message) -> bool {
      mode_file(message).is_some() || message.content().is_some_and(|text| text.contains(ENVELOPE_KIND))
   }

   async fn message_action(_tag: u32, _child: Option<u32>, message: &Message) {
      load();
      let raw = match message.content().filter(|text| text.contains(ENVELOPE_KIND)) {
         Some(text) => Some(text),
         None => match mode_file(message) {
            Some(url) => {
               let request = Request {
                  method:  Method::Get,
                  url,
                  headers: Vec::new(),
                  body:    None,
               };
               match fetch(request).await {
                  Ok(response) if (200..300).contains(&response.status) && response.body.len() <= 200_000 => {
                     String::from_utf8(response.body).ok()
                  },
                  _ => None,
               }
            },
            None => None,
         },
      };
      match raw.ok_or_else(|| "Couldn't download that mode".to_owned()).and_then(|raw| import_text(&raw)) {
         Ok(name) => toast(&format!("Imported mode {name}")),
         Err(err) => toast(&err),
      }
   }

   async fn ui_event(tag: u32, event: Event, _place: Place) {
      match (tag, event) {
         (BUTTON, Event::Press) => open_window(),
         (ROOT, Event::Dismissed) | (CLOSE, Event::Press) => close(),
         (BLANK, Event::Press) => start_edit(
            Mode {
               id:      new_id(),
               name:    String::new(),
               emoji:   None,
               status:  None,
               custom:  Custom::Leave,
               themes:  None,
               plugins: None,
               auto:    None,
               default: false,
            },
            None,
         ),
         (NEW, Event::Press) => from_status().await,
         (PASTE, Event::Submit(raw)) => match import_text(&raw) {
            Ok(name) => toast(&format!("Imported mode {name}")),
            Err(err) => toast(&err),
         },
         (CANCEL, Event::Press) => {
            STATE.with_borrow_mut(|state| state.draft = None);
            redraw();
         },
         (SAVE, Event::Press) => save_draft(),
         (NAME, Event::Input(value)) => edit_draft(|m| m.name = value, false),
         (EMOJI, Event::Input(value)) => edit_draft(|m| m.emoji = Some(clip(&value, 8)).filter(|e| !e.is_empty()), false),
         (STATUS, Event::Input(value)) => edit_draft(|m| m.status = Some(value).filter(|s| !s.is_empty()), false),
         (CUSTOM, Event::Input(value)) => edit_draft(
            |m| {
               m.custom = match value.as_str() {
                  "clear" => Custom::Clear,
                  "set" => match &m.custom {
                     Custom::Set { .. } => m.custom.clone(),
                     _ => Custom::Set { text: String::new(), emoji: None },
                  },
                  _ => Custom::Leave,
               };
            },
            true,
         ),
         (CUSTOM_TEXT, Event::Input(value)) => edit_draft(
            |m| {
               if let Custom::Set { text, .. } = &mut m.custom {
                  *text = clip(&value, 128);
               }
            },
            false,
         ),
         (CUSTOM_EMOJI, Event::Input(value)) => edit_draft(
            |m| {
               if let Custom::Set { emoji, .. } = &mut m.custom {
                  *emoji = Some(clip(&value, 64)).filter(|e| !e.is_empty());
               }
            },
            false,
         ),
         (THEME, Event::Input(value)) => edit_draft(
            |m| {
               m.themes = match value.as_str() {
                  "" => None,
                  "\u{0}" => Some(Vec::new()),
                  file => Some(vec![file.to_owned()]),
               };
            },
            false,
         ),
         (TRIGGER, Event::Input(value)) => edit_draft(
            |m| {
               m.auto = match value.as_str() {
                  "time" => Some(Auto::Time { start: String::new(), end: String::new() }),
                  "guild" => Some(Auto::Guild(Vec::new())),
                  _ => None,
               };
            },
            true,
         ),
         (TIMES, Event::Input(value) | Event::Submit(value)) => STATE.with_borrow_mut(|state| state.times = value),
         (SERVERS, Event::Input(value) | Event::Submit(value)) => STATE.with_borrow_mut(|state| state.servers = value),
         (HERE, Event::Press) => match current_place().guild {
            Some(guild) => {
               STATE.with_borrow_mut(|state| {
                  if !logic::ids(&state.servers).contains(&guild) {
                     state.servers = format!("{} {guild}", state.servers).trim().to_owned();
                  }
               });
               redraw();
            },
            None => toast("Open a server behind this window first"),
         },
         (DEFAULT, Event::Toggled(on)) => edit_draft(|m| m.default = on, false),
         (at, Event::Press) if at >= ROWS => row_action(((at - ROWS) / 8) as usize, (at - ROWS) % 8).await,
         _ => {},
      }
   }
}
