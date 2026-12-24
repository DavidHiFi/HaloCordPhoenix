mod logic;
#[path = "../../shared/window.rs"]
mod window;

use std::cell::{
   Cell,
   RefCell,
};

use exports::sunbird::plugin::ui_handler::Event;
use logic::{
   Emote,
   Look,
   Set,
};
use sunbird::plugin::{
   commands::{
      Argument,
      Command,
      Outcome,
      Parameter,
      ParameterKind,
      Suggestion,
      declare,
   },
   discord_write::{
      Upload,
      Write,
      WriteMethod,
      send_multipart,
   },
   host::{
      Platform,
      defer,
      running_on,
      sleep,
   },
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
   storage,
   types::{
      Icon,
      Place,
   },
   ui::{
      Button,
      ButtonStyle,
      Completion,
      Completions,
      Component,
      DialogSize,
      Mounted,
      Node,
      Space,
      TextStyle,
      UiError,
      add_completions,
      current_place,
      insert_composer,
      mount,
      toast,
   },
};
use sunbird_sdk::Slot;
use window::{
   Area,
   Made,
};

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Still {
   #[choice(value = "png", label = "PNG")]
   Png,
   #[choice(value = "webp", label = "WebP")]
   Webp,
   #[choice(value = "avif", label = "AVIF")]
   Avif,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Moving {
   #[choice(value = "gif", label = "GIF")]
   Gif,
   #[choice(value = "webp", label = "WebP")]
   Webp,
   #[choice(value = "avif", label = "AVIF")]
   Avif,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "globalEmoteSet",
      title = "7TV's global emotes",
      description = "Include the emotes every 7TV user has",
      default = true
   )]
   global:      bool,
   #[setting(
      key = "emoteSetIds",
      title = "Your emote sets",
      description = "7TV emote set ids or links, split by commas. Their emotes win over global ones with the same name",
      default = ""
   )]
   sets:        String,
   #[setting(
      key = "animatedPickerEmotes",
      title = "Moving emotes in the picker",
      description = "Off shows their first frame, which can use less CPU and GPU",
      default = true
   )]
   picker:      bool,
   #[setting(
      key = "animatedInspectorEmotes",
      title = "Moving emote in the preview",
      description = "Let the emote you picked last move at the bottom of the picker",
      default = true
   )]
   inspector:   bool,
   #[setting(
      key = "sendAnimatedEmotes",
      title = "Send moving emotes",
      description = "Off sends the first frame of a moving emote",
      default = true
   )]
   moves:       bool,
   #[setting(
      key = "sendAttachments",
      title = "Send emotes as files",
      description = "Upload the emote as soon as you pick it, instead of adding its link to your message",
      default = false
   )]
   attach:      bool,
   #[setting(
      key = "keepOpen",
      title = "Keep the picker open",
      description = "Stay in the picker after picking an emote, to pick several",
      default = false
   )]
   keep:        bool,
   #[setting(
      key = "colonList",
      title = "In the : list",
      description = "Offer the emotes when you type : in the message box",
      default = true
   )]
   colon:       bool,
   #[setting(
      key = "command",
      title = "Command name",
      description = "The name you type after the slash to send an emote. Empty turns the command off",
      default = "7tv"
   )]
   name:        String,
   #[setting(
      key = "sendEmoteScale",
      title = "Size of sent emotes",
      description = "1 is smallest, 4 is largest",
      default = 3.0
   )]
   scale:       f64,
   #[setting(
      key = "loadEmoteScale",
      title = "Sharpness in the picker",
      description = "The size of the pictures the picker loads. 1 is smallest, 4 is largest",
      default = 3.0
   )]
   load_scale:  f64,
   #[setting(
      key = "avatarScale",
      title = "Sharpness of set pictures",
      description = "The size of the pictures next to the sets. 1 is smallest, 4 is largest",
      default = 3.0
   )]
   avatars:     f64,
   #[setting(
      key = "staticImageFormat",
      title = "Still emote format",
      description = "WebP is small, PNG shows everywhere",
      default = Still::Webp
   )]
   still:       Still,
   #[setting(
      key = "animatedImageFormat",
      title = "Moving emote format",
      description = "WebP is small, GIF moves everywhere",
      default = Moving::Webp
   )]
   moving:      Moving,
   #[setting(
      key = "refreshHours",
      title = "Refresh every (hours)",
      description = "How often the emote lists are fetched again. 0 fetches only when Discord starts",
      default = 6.0
   )]
   refresh:     f64,
}

const SEND: u32 = 0;
const LOAD: u32 = 1;
const OPEN: u32 = 2;
const ROOT: u32 = 3;
const SEARCH: u32 = 4;
const KEEP: u32 = 5;
/// Tags from here on are one per set, 1000 for each kind.
const HEADS: u32 = 1000;
const MORE: u32 = 2000;
const JUMPS: u32 = 3000;
const WARNINGS: u32 = 4000;
/// And from here on one per drawn emote.
const EMOTES_FROM: u32 = 10_000;

const COLUMNS: u8 = 6;
/// Emotes drawn before "Show more". Discord draws the whole dialog on every frame.
const PAGE: usize = 48;

const LOGO: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="-3 0 250 250"><g fill="#000"><path d="M17 33 111 33 139 82 65 211 30 211 19 192 82 82 12 82 0 62Z"/><path d="M134 33 193 33 204 52 187 82 162 82Z"/><path d="M151 102 174 142 199 101 232 101 244 121 192 211 157 211 123 150Z"/></g></svg>"##;

/// The open picker.
struct Picker {
   _window:   Mounted,
   warnings:  Area,
   jumps:     Area,
   grid:      Area,
   inspector: Area,
   channel:   Option<u64>,
   typed:     String,
   keep:      bool,
   /// Per set, whether it is folded and how many of its emotes are drawn.
   sections:  Vec<(bool, usize)>,
   /// How many search results are drawn.
   found:     usize,
   /// The emote behind each emote button.
   buttons:   Vec<(usize, usize)>,
   last:      Option<(usize, usize)>,
}

thread_local! {
   /// 7TV's own set first, then the chosen ones in order.
   static SETS: RefCell<Vec<Set>> = const { RefCell::new(Vec::new()) };
   static WARNED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
   static EMOTES: RefCell<Vec<Emote>> = const { RefCell::new(Vec::new()) };
   static ROWS: RefCell<Option<Completions>> = const { RefCell::new(None) };
   static COMMAND: RefCell<Option<Command>> = const { RefCell::new(None) };
   static BUTTON: RefCell<Option<Mounted>> = const { RefCell::new(None) };
   static PICKER: RefCell<Option<Picker>> = const { RefCell::new(None) };
   /// Bumped on every reload so an older refresh loop ends.
   static RUN: Cell<u64> = const { Cell::new(0) };
}

fn text(json: &Value, key: &str) -> String {
   json.get(key).and_then(|inner| inner.text()).unwrap_or_default()
}

#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "a small picture size")]
fn pixels(json: Option<&Value>, key: &str) -> u32 {
   json.and_then(|file| file.get(key)).and_then(|inner| inner.number()).map_or(32, |size| size as u32)
}

async fn emote_set(id: &str) -> Result<Set, String> {
   let request = Request {
      method:  Method::Get,
      url:     format!("https://7tv.io/v3/emote-sets/{id}"),
      headers: vec![("Accept".to_owned(), "application/json".to_owned())],
      body:    None,
   };
   let reply = fetch(request).await.map_err(|err| format!("{err:?}"))?;
   if reply.status == 404 {
      return Err(format!("no emote set {id}"));
   }
   if !(200..300).contains(&reply.status) {
      return Err(format!("7TV answered {}", reply.status));
   }
   let json = Value::parse(&String::from_utf8_lossy(&reply.body))
      .ok_or_else(|| "7TV sent something unreadable".to_owned())?;
   let list = json.get("emotes").map(|emotes| emotes.items()).unwrap_or_default();
   let emotes = list
      .iter()
      .filter_map(|emote| {
         let data = emote.get("data")?;
         let host = data.get("host")?;
         let files = host.get("files").map(|files| files.items()).unwrap_or_default();
         let first = files.iter().find(|file| text(file, "name") == "1x.webp");
         Some(Emote {
            name:     text(emote, "name"),
            host:     text(&host, "url"),
            animated: data.get("animated").and_then(|flag| flag.boolean()).unwrap_or(false),
            files:    files
               .iter()
               .flat_map(|file| [text(file, "name"), text(file, "static_name")])
               .filter(|name| !name.is_empty())
               .collect(),
            size:     (pixels(first, "width"), pixels(first, "height")),
         })
      })
      .collect();
   Ok(Set {
      id: text(&json, "id"),
      name: text(&json, "name"),
      avatar: json.get("owner").map(|owner| text(&owner, "avatar_url")).unwrap_or_default(),
      emotes,
   })
}

fn place_rows(options: &Options) {
   ROWS.set(None);
   if !options.colon {
      return;
   }
   let look = sent(options);
   let rows: Vec<Completion> = EMOTES.with_borrow(|emotes| {
      emotes
         .iter()
         .map(|emote| Completion {
            name:   emote.name.clone(),
            insert: logic::link(emote, look),
         })
         .collect()
   });
   if !rows.is_empty() {
      ROWS.set(add_completions(&rows).ok());
   }
}

fn place_command(name: &str) {
   COMMAND.set(None);
   let name: String = name
      .trim()
      .trim_start_matches('/')
      .chars()
      .filter(|letter| letter.is_ascii_alphanumeric() || matches!(letter, '-' | '_'))
      .collect::<String>()
      .to_ascii_lowercase();
   if name.is_empty() {
      return;
   }
   let parameter = Parameter {
      name:        "emote".to_owned(),
      description: "The emote's name".to_owned(),
      kind:        ParameterKind::Text,
      required:    true,
   };
   match declare(SEND, &name, "Send a 7TV emote", None, &[parameter]) {
      Ok(command) => {
         let _ = command.suggest("emote");
         COMMAND.set(Some(command));
      },
      Err(err) => toast(&format!("7TV Emotes: /{name} is unavailable ({err:?})")),
   }
}

#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
fn scale(chosen: f64) -> u8 {
   chosen.round().clamp(1.0, 4.0) as u8
}

/// How an emote is sent.
fn sent(options: &Options) -> Look<'static> {
   Look {
      scale:  scale(options.scale),
      still:  still(options),
      moving: moving(options),
      moves:  options.moves,
   }
}

/// How an emote is drawn in the picker. Every emote has WebP files.
fn drawn(options: &Options, moves: bool) -> Look<'static> {
   Look { scale: scale(options.load_scale), still: "webp", moving: "webp", moves }
}

fn still(options: &Options) -> &'static str {
   match options.still {
      Still::Png => "png",
      Still::Webp => "webp",
      Still::Avif => "avif",
   }
}

fn moving(options: &Options) -> &'static str {
   match options.moving {
      Moving::Gif => "gif",
      Moving::Webp => "webp",
      Moving::Avif => "avif",
   }
}

/// Fetches every chosen set again, then draws the `:` rows and an open picker anew. What went
/// wrong is shown in the picker, and as a toast when `loud`.
async fn load(loud: bool) {
   let options = Options::load();
   let (ids, invalid): (Vec<String>, Vec<String>) =
      logic::set_ids(&options.sets).into_iter().partition(|id| logic::valid(id));
   let mut warnings = Vec::new();
   let mut sets = Vec::new();
   let mut global = false;
   if options.global {
      match emote_set("global").await {
         Ok(set) => {
            sets.push(set);
            global = true;
         },
         Err(err) => warnings.push(format!("Failed to load global emote set: {err}")),
      }
   }
   let mut failed = Vec::new();
   for id in ids {
      match emote_set(&id).await {
         Ok(set) => sets.push(set),
         Err(err) => failed.push(err),
      }
   }
   if !failed.is_empty() {
      let sets = if failed.len() == 1 { "set" } else { "sets" };
      warnings.push(format!("Failed to load {} emote {sets}: {}", failed.len(), failed.join(", ")));
   }
   let broken = !warnings.is_empty();
   if !invalid.is_empty() {
      let ids = if invalid.len() == 1 { "id" } else { "ids" };
      warnings.push(format!("{} invalid set {ids}: {}", invalid.len(), invalid.join(", ")));
   }
   for warning in &warnings {
      write(Level::Warn, &format!("hc-seven-tv-emotes: {warning}"));
      if loud {
         toast(&format!("7TV Emotes: {warning}"));
      }
   }
   WARNED.set(warnings);
   // Keeps the last good lists when 7TV is down.
   if !sets.is_empty() || !broken {
      // The chosen sets come first here, so their emotes win over global ones.
      let mut lists: Vec<Vec<Emote>> = sets.iter().map(|set| set.emotes.clone()).collect();
      if global {
         lists.rotate_left(1);
      }
      EMOTES.set(logic::merge(lists));
      SETS.set(sets);
      place_rows(&Options::load());
      PICKER.with_borrow_mut(|picker| {
         if let Some(picker) = picker {
            picker.sections = sections();
            picker.buttons.clear();
            picker.last = None;
         }
      });
   }
   redraw(true);
}

fn reload() {
   let run = RUN.get() + 1;
   RUN.set(run);
   defer(LOAD, run);
}

fn place_button() {
   let desktop = matches!(running_on(), Platform::Windows | Platform::Linux | Platform::Macos);
   let button = Component::Button(Button {
      label:    "7TV Emotes".to_owned(),
      icon:     Some(if desktop {
         Icon::Svg(LOGO.to_owned())
      } else {
         Icon::Mana("ReactionIcon".to_owned())
      }),
      style:    ButtonStyle::Icon,
      active:   false,
      disabled: false,
   });
   let placed = Node::create(OPEN, &button).and_then(|node| mount(Slot::ComposerActions.name(), &node));
   match placed {
      Ok(shown) => BUTTON.set(Some(shown)),
      Err(err) => write(Level::Warn, &format!("hc-seven-tv-emotes: no message box button: {}", err.name())),
   }
}

fn folded_key(id: &str) -> String {
   format!("SevenTVEmotes_expanded_{id}")
}

fn fold(id: &str, folded: bool) {
   if folded {
      let _ = storage::set(&folded_key(id), "false");
   } else {
      storage::delete(&folded_key(id));
   }
}

fn sections() -> Vec<(bool, usize)> {
   SETS.with_borrow(|sets| {
      sets.iter().map(|set| (storage::get(&folded_key(&set.id)).is_some(), PAGE)).collect()
   })
}

fn tag(base: u32, at: usize) -> u32 {
   base + u32::try_from(at).unwrap_or(0)
}

/// The number behind a tag of the kind that starts at `base`.
fn number(tag: u32, base: u32, end: u32) -> Option<usize> {
   (base..end).contains(&tag).then(|| usize::try_from(tag - base).unwrap_or(0))
}

fn draw_warnings() -> Made {
   let rows = WARNED.with_borrow(|warnings| {
      warnings
         .iter()
         .enumerate()
         .map(|(at, warning)| {
            window::row(Space::Sm, vec![
               window::button(tag(WARNINGS, at), "Dismiss", ButtonStyle::Secondary)?,
               window::coloured(warning, TextStyle::Body, 0x00F9_E2AF)?,
            ])
         })
         .collect::<Result<Vec<_>, UiError>>()
   })?;
   window::column(Space::Xs, rows)
}

/// One button per set, with its owner's picture. Pressing one shows only that set.
fn draw_jumps(options: &Options) -> Made {
   let sets = SETS.with_borrow(|sets| {
      if sets.len() < 2 {
         return Ok(Vec::new());
      }
      sets
         .iter()
         .enumerate()
         .map(|(at, set)| {
            let mut parts = Vec::new();
            if !set.avatar.is_empty() {
               parts.push(window::image(&logic::avatar(&set.avatar, scale(options.avatars)), 24, 24)?);
            }
            parts.push(window::button(tag(JUMPS, at), &set.name, ButtonStyle::Secondary)?);
            window::row(Space::Xs, parts)
         })
         .collect::<Result<Vec<_>, UiError>>()
   })?;
   window::wrapping(Space::Sm, sets)
}

fn draw_emotes(picker: &mut Picker, sets: &[Set], shown: &[(usize, usize)], look: Look<'_>) -> Made {
   let mut cells = Vec::with_capacity(shown.len());
   for &(set, at) in shown {
      let emote = &sets[set].emotes[at];
      let (width, height) = logic::drawn(emote);
      let press = tag(EMOTES_FROM, picker.buttons.len());
      picker.buttons.push((set, at));
      cells.push(window::cell(vec![
         window::image(&logic::link(emote, look), width, height)?,
         window::button(press, &logic::short(&emote.name), ButtonStyle::Ghost)?,
      ])?);
   }
   window::grid(None, COLUMNS, cells)
}

fn draw_grid(picker: &mut Picker, options: &Options) -> Made {
   picker.buttons.clear();
   let look = drawn(options, options.picker);
   SETS.with_borrow(|sets| {
      let mut parts = Vec::new();
      if sets.is_empty() {
         let empty = if options.global || !options.sets.trim().is_empty() {
            "No emotes loaded yet"
         } else {
            "No emote sets. Add their ids in the settings of 7TV Emotes"
         };
         parts.push(window::text(empty, TextStyle::Muted)?);
      } else if picker.typed.trim().is_empty() {
         for (at, set) in sets.iter().enumerate() {
            let (folded, most) = picker.sections[at];
            let mut head = Vec::new();
            if !set.avatar.is_empty() {
               head.push(window::image(&logic::avatar(&set.avatar, scale(options.avatars)), 20, 20)?);
            }
            head.push(window::text(&set.name, TextStyle::Label)?);
            head.push(window::text(&set.emotes.len().to_string(), TextStyle::Muted)?);
            let label = if folded { "Show" } else { "Hide" };
            head.push(window::button(tag(HEADS, at), label, ButtonStyle::Ghost)?);
            parts.push(window::row(Space::Sm, head)?);
            if folded {
               continue;
            }
            let shown: Vec<_> = (0..set.emotes.len().min(most)).map(|emote| (at, emote)).collect();
            parts.push(draw_emotes(picker, sets, &shown, look)?);
            if set.emotes.len() > most {
               let left = format!("Show more ({} left)", set.emotes.len() - most);
               parts.push(window::button(tag(MORE, at), &left, ButtonStyle::Secondary)?);
            }
         }
      } else {
         let found = logic::matching(sets, &picker.typed);
         if found.is_empty() {
            parts.push(window::text("No emotes match your search", TextStyle::Muted)?);
         } else {
            let shown = &found[..found.len().min(picker.found)];
            parts.push(draw_emotes(picker, sets, shown, look)?);
            if found.len() > shown.len() {
               let left = format!("Show more ({} left)", found.len() - shown.len());
               parts.push(window::button(MORE, &left, ButtonStyle::Secondary)?);
            }
         }
      }
      window::scroll(380, parts)
   })
}

/// The emote picked last, or a hint.
fn draw_inspector(last: Option<(usize, usize)>, options: &Options) -> Made {
   SETS.with_borrow(|sets| {
      let picked = last.and_then(|(set, at)| sets.get(set).map(|set| (set, at)));
      let Some((set, emote)) = picked.and_then(|(set, at)| set.emotes.get(at).map(|emote| (set, emote)))
      else {
         let hint = if options.attach {
            "Pick an emote to send it"
         } else {
            "Pick an emote to add it to your message"
         };
         return window::text(hint, TextStyle::Muted);
      };
      let (width, height) = logic::drawn(emote);
      let mut parts = vec![
         window::image(&logic::link(emote, drawn(options, options.inspector)), width, height)?,
         window::column(Space::None, vec![
            window::text(&format!(":{}:", emote.name), TextStyle::Label)?,
            window::text(&format!("from {}", set.name), TextStyle::Muted)?,
         ])?,
      ];
      if !set.avatar.is_empty() {
         parts.push(window::image(&logic::avatar(&set.avatar, scale(options.avatars)), 24, 24)?);
      }
      window::row(Space::Md, parts)
   })
}

/// Draws the open picker's emotes anew, and with `all` its other parts too.
fn redraw(all: bool) {
   let options = Options::load();
   let drawn = PICKER.with_borrow_mut(|picker| {
      let Some(picker) = picker else {
         return Ok(());
      };
      let grid = draw_grid(picker, &options)?;
      picker.grid.swap(grid);
      if all {
         picker.warnings.swap(draw_warnings()?);
         picker.jumps.swap(draw_jumps(&options)?);
         picker.inspector.swap(draw_inspector(picker.last, &options)?);
      }
      Ok::<(), UiError>(())
   });
   if let Err(err) = drawn {
      write(Level::Warn, &format!("hc-seven-tv-emotes: the picker was not drawn: {}", err.name()));
   }
}

fn open_picker(channel: Option<u64>) -> Result<(), UiError> {
   PICKER.set(None);
   let options = Options::load();
   let empty = || window::column(Space::None, Vec::new());
   let warnings = Area::new(draw_warnings()?)?;
   let jumps = Area::new(draw_jumps(&options)?)?;
   let grid = Area::new(empty()?)?;
   let inspector = Area::new(draw_inspector(None, &options)?)?;
   let root = window::tagged_column(ROOT, Space::Sm, vec![
      window::input(SEARCH, "", "Search 7TV Emotes", false)?,
   ])?;
   for part in [&warnings, &jumps, &grid] {
      root.insert(part.node(), None);
   }
   let footer = window::row(Space::Lg, vec![window::toggle(KEEP, "Keep open", options.keep)?])?;
   footer.insert(inspector.node(), None);
   let shown = window::open("7TV Emotes", DialogSize::Large, &root, Some(&footer))?;
   PICKER.set(Some(Picker {
      _window: shown,
      warnings,
      jumps,
      grid,
      inspector,
      channel,
      typed: String::new(),
      keep: options.keep,
      sections: sections(),
      found: PAGE,
      buttons: Vec::new(),
      last: None,
   }));
   redraw(false);
   Ok(())
}

async fn upload(channel: u64, name: &str, link: String) -> Result<(), String> {
   let request = Request { method: Method::Get, url: link.clone(), headers: Vec::new(), body: None };
   let picture = fetch(request).await.map_err(|err| format!("{err:?}"))?;
   if !(200..300).contains(&picture.status) {
      return Err(format!("7TV answered {}", picture.status));
   }
   let filename = logic::file_name(name, &link);
   let kind = filename.rsplit('.').next().unwrap_or("webp").to_owned();
   let message = Write {
      method: WriteMethod::Post,
      path:   format!("/channels/{channel}/messages"),
      body:   Some(logic::payload(&filename)),
   };
   let file = Upload { filename, content_type: format!("image/{kind}"), bytes: picture.body };
   match send_multipart(message, vec![file]).await {
      Ok(reply) if (200..300).contains(&reply.status) => Ok(()),
      Ok(reply) if reply.status == 429 => Err("Discord says to slow down".to_owned()),
      Ok(reply) => Err(format!("Discord answered {}", reply.status)),
      Err(err) => Err(err.name().to_owned()),
   }
}

async fn pick(at: usize) {
   let options = Options::load();
   let picked = PICKER.with_borrow_mut(|picker| {
      let picker = picker.as_mut()?;
      let (set, emote) = *picker.buttons.get(at)?;
      picker.last = Some((set, emote));
      let found = SETS.with_borrow(|sets| {
         sets
            .get(set)
            .and_then(|set| set.emotes.get(emote))
            .map(|emote| (emote.name.clone(), logic::link(emote, sent(&options))))
      })?;
      if let Ok(body) = draw_inspector(picker.last, &options) {
         picker.inspector.swap(body);
      }
      Some((found, picker.channel, picker.keep))
   });
   let Some(((name, link), channel, keep)) = picked else {
      return;
   };
   if !keep {
      PICKER.set(None);
   }
   if !options.attach {
      if let Err(err) = insert_composer(&format!("{link} ")) {
         toast(&format!("Could not add {name} to your message ({})", err.name()));
      }
      return;
   }
   let Some(channel) = channel else {
      toast("Open a channel first");
      return;
   };
   if let Err(err) = upload(channel, &name, link).await {
      toast(&format!("Could not send {name}: {err}"));
   }
}

fn change(tag: u32) {
   let picker_changed = PICKER.with_borrow_mut(|picker| {
      let picker = picker.as_mut()?;
      SETS.with_borrow(|sets| {
         if let Some(at) = number(tag, HEADS, MORE) {
            let section = picker.sections.get_mut(at)?;
            section.0 = !section.0;
            fold(&sets.get(at)?.id, section.0);
         } else if let Some(at) = number(tag, MORE, JUMPS) {
            if picker.typed.trim().is_empty() {
               picker.sections.get_mut(at)?.1 += PAGE;
            } else {
               picker.found += PAGE;
            }
         } else if let Some(wanted) = number(tag, JUMPS, WARNINGS) {
            for (at, (section, set)) in picker.sections.iter_mut().zip(sets).enumerate() {
               section.0 = at != wanted;
               fold(&set.id, section.0);
            }
         }
         Some(())
      })
   });
   if picker_changed.is_some() {
      redraw(false);
   }
}

struct SevenTvEmotes;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [http, discord_write],
   description: "An emote picker, a : list and a command for the emotes on 7TV",
   version: "0.2.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for SevenTvEmotes {
   async fn init() -> Result<(), String> {
      place_command(&Options::load().name);
      place_button();
      reload();
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      match key {
         OptionsKey::Name => place_command(&options.name),
         OptionsKey::Global | OptionsKey::Sets | OptionsKey::Refresh => reload(),
         _ => {
            place_rows(&options);
            redraw(true);
         },
      }
   }

   async fn deferred(_tag: u32, id: u64) {
      let mut loud = id > 1;
      while RUN.get() == id {
         load(loud).await;
         loud = false;
         let hours = Options::load().refresh;
         if hours <= 0.0 {
            return;
         }
         // Sleep is capped at an hour, so long waits are slept an hour at a time.
         #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
         let mut left = (hours.clamp(0.25, 168.0) * 60.0) as u32;
         while left > 0 && RUN.get() == id {
            let step = left.min(60);
            sleep(step * 60_000).await;
            left -= step;
         }
      }
   }

   async fn command(_tag: u32, args: String, _place: Place) -> Outcome {
      let options = Options::load();
      let typed = args.trim().trim_matches(':');
      let found = EMOTES.with_borrow(|emotes| {
         let exact = emotes.iter().find(|emote| emote.name == typed);
         exact
            .or_else(|| logic::search(emotes, typed, 1).into_iter().next())
            .map(|emote| logic::link(emote, sent(&options)))
      });
      match found {
         Some(link) => Outcome::Send(link),
         None if EMOTES.with_borrow(Vec::is_empty) => {
            Outcome::Reply("7TV Emotes has no emotes loaded yet. Check its settings.".to_owned())
         },
         None => Outcome::Reply(format!("No 7TV emote is called \"{typed}\".")),
      }
   }

   async fn suggestions(
      _tag: u32,
      _parameter: String,
      typed: String,
      _arguments: Vec<Argument>,
      _place: Place,
   ) -> Vec<Suggestion> {
      EMOTES.with_borrow(|emotes| {
         logic::search(emotes, &typed, 25)
            .into_iter()
            .map(|emote| {
               let kind = if emote.animated { " (moving)" } else { "" };
               Suggestion { label: format!("{}{kind}", emote.name), value: emote.name.clone() }
            })
            .collect()
      })
   }

   async fn ui_event(tag: u32, event: Event, place: Place) {
      match (tag, event) {
         (OPEN, Event::Press) => {
            let channel = place.channel.or_else(|| current_place().channel);
            if let Err(err) = open_picker(channel) {
               toast(&format!("7TV Emotes could not open ({})", err.name()));
            }
         },
         (ROOT, Event::Dismissed) => PICKER.set(None),
         (KEEP, Event::Toggled(on)) => PICKER.with_borrow_mut(|picker| {
            if let Some(picker) = picker {
               picker.keep = on;
            }
         }),
         (SEARCH, Event::Input(typed)) => {
            PICKER.with_borrow_mut(|picker| {
               if let Some(picker) = picker {
                  picker.typed = typed;
                  picker.found = PAGE;
               }
            });
            redraw(false);
         },
         (EMOTES_FROM.., Event::Press) => {
            pick(usize::try_from(tag - EMOTES_FROM).unwrap_or(usize::MAX)).await;
         },
         (WARNINGS..EMOTES_FROM, Event::Press) => {
            WARNED.with_borrow_mut(|warnings| {
               let at = number(tag, WARNINGS, EMOTES_FROM).unwrap_or(usize::MAX);
               if at < warnings.len() {
                  warnings.remove(at);
               }
            });
            redraw(true);
         },
         (HEADS..WARNINGS, Event::Press) => change(tag),
         _ => {},
      }
   }
}
