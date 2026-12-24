mod logic;

use std::cell::{
   Cell,
   RefCell,
};

use exports::sunbird::plugin::ui_handler::Event;
use logic::Picture;
use sunbird::plugin::{
   commands::{
      Argument,
      Command,
      Outcome,
      declare,
   },
   discord::get,
   json::Value,
   types::{
      Icon,
      Place,
   },
   ui::{
      Align,
      Button,
      ButtonStyle,
      Component,
      Dialog,
      DialogSize,
      Image,
      Mounted,
      Node,
      Scroll,
      Space,
      Stack,
      Text,
      TextStyle,
      UiError,
      copy,
      mount,
      open_dialog,
      open_url,
      toast,
   },
};
use sunbird_sdk::Slot;

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Location {
   #[choice(value = "header", label = "A button in the channel header")]
   Header,
   #[choice(value = "headerbar", label = "A button in the title bar")]
   TitleBar,
   #[choice(value = "command", label = "Only the /gallery command")]
   Command,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "location",
      title = "Where to open it",
      description = "/gallery always works; this adds a button too",
      default = Location::Header
   )]
   location: Location,
   #[setting(
      key = "includeGifs",
      title = "Include GIFs",
      description = "Also show GIFs, not only still pictures",
      default = true
   )]
   gifs:     bool,
   #[setting(
      key = "includeEmbeds",
      title = "Include pictures from links",
      description = "Pictures Discord shows under a posted link, not only uploads",
      default = true
   )]
   embeds:   bool,
   #[setting(
      key = "showCaptions",
      title = "Show file names",
      description = "Show each file's name under its picture",
      default = false
   )]
   captions: bool,
   #[setting(
      key = "pageSize",
      title = "Messages per page",
      description = "How many messages each load looks through, 10 to 100",
      default = 100.0
   )]
   page:     f64,
   #[setting(
      key = "preloadPages",
      title = "Pages loaded at first",
      description = "1 to 5. More finds older pictures before you press Load more",
      default = 2.0
   )]
   preload:  f64,
   #[setting(key = "columns", title = "Columns", description = "1 to 6", default = 3.0)]
   columns:  f64,
   #[setting(
      key = "tileSize",
      title = "Picture size",
      description = "Largest side of each picture in pixels, 64 to 400",
      default = 180.0
   )]
   tile:     f64,
   #[setting(
      key = "listHeight",
      title = "Gallery height",
      description = "Height of the scrolling area in pixels, 200 to 2000",
      default = 520.0
   )]
   height:   f64,
}

const OPEN: u32 = 0;
const ROOT: u32 = 1;
const CLOSE: u32 = 2;
const MORE: u32 = 3;
/// Tile buttons are tagged from here: three per picture, open, jump and copy link.
const TILE: u32 = 1000;

#[derive(Default)]
struct State {
   button:   Option<Mounted>,
   command:  Option<Command>,
   dialog:   Option<Mounted>,
   channel:  u64,
   guild:    Option<u64>,
   oldest:   Option<u64>,
   finished: bool,
   pictures: Vec<Picture>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
   static BUSY: Cell<bool> = const { Cell::new(false) };
}

fn number(value: Option<Value>) -> u32 {
   value.and_then(|inner| inner.unsigned()).map_or(0, |size| u32::try_from(size).unwrap_or(0))
}

fn text_of(value: &Value, key: &str) -> Option<String> {
   value.get(key).and_then(|inner| inner.text())
}

/// The pictures in one message, uploads first.
fn pictures(message: &Value, options: &Options) -> Vec<Picture> {
   let Some(id) = message.get("id").and_then(|inner| inner.unsigned()) else {
      return Vec::new();
   };
   let mut out = Vec::new();
   if let Some(files) = message.get("attachments") {
      for file in files.items() {
         let name = text_of(&file, "filename").unwrap_or_default();
         let kind = text_of(&file, "content_type");
         if !logic::is_picture(&name, kind.as_deref(), options.gifs) {
            continue;
         }
         let Some(url) = text_of(&file, "url") else {
            continue;
         };
         out.push(Picture {
            thumb: text_of(&file, "proxy_url").unwrap_or_else(|| url.clone()),
            url,
            name,
            width: number(file.get("width")),
            height: number(file.get("height")),
            message: id,
         });
      }
   }
   if options.embeds
      && let Some(embeds) = message.get("embeds")
   {
      for embed in embeds.items() {
         let gif = text_of(&embed, "type").as_deref() == Some("gifv");
         if gif && !options.gifs {
            continue;
         }
         let Some(picture) = embed.get("image").or_else(|| embed.get("thumbnail")) else {
            continue;
         };
         let (Some(url), Some(thumb)) = (text_of(&picture, "url"), text_of(&picture, "proxy_url")) else {
            continue;
         };
         let name = text_of(&embed, "title").unwrap_or_else(|| {
            url.rsplit('/').next().unwrap_or_default().split('?').next().unwrap_or_default().to_owned()
         });
         out.push(Picture {
            url,
            thumb,
            name,
            width: number(picture.get("width")),
            height: number(picture.get("height")),
            message: id,
         });
      }
   }
   out
}

/// One page of the channel's messages before `before`: its pictures, the oldest message id, and
/// whether the channel has no more.
async fn page(channel: u64, before: Option<u64>, options: &Options) -> Result<(Vec<Picture>, Option<u64>, bool), String> {
   let limit = options.page.clamp(10.0, 100.0) as u32;
   let mut path = format!("/channels/{channel}/messages?limit={limit}");
   if let Some(before) = before {
      path.push_str(&format!("&before={before}"));
   }
   let response = get(path).await.map_err(|err| format!("{err:?}"))?;
   if response.status == 403 {
      return Err("you can't read this channel's history".to_owned());
   }
   if response.status >= 300 {
      return Err(format!("Discord answered {}", response.status));
   }
   let list = Value::parse(&response.body).ok_or("Discord sent something unreadable")?.items();
   let oldest = list.last().and_then(|message| message.get("id")).and_then(|id| id.unsigned());
   let finished = (list.len() as u32) < limit;
   Ok((list.iter().flat_map(|message| pictures(message, options)).collect(), oldest, finished))
}

fn stack(gap: Space, align: Align, wrap: bool) -> Stack {
   Stack {
      gap,
      align,
      wrap,
   }
}

fn text(value: String, style: TextStyle) -> Component {
   Component::Text(Text {
      value,
      style,
      color: None,
   })
}

fn button(tag: u32, label: &str, style: ButtonStyle, disabled: bool) -> Result<Node, UiError> {
   Node::create(tag, &Component::Button(Button {
      label: label.to_owned(),
      icon: None,
      style,
      active: false,
      disabled,
   }))
}

fn build(state: &State, options: &Options) -> Result<(Node, Node), UiError> {
   let root = Node::create(ROOT, &Component::Column(stack(Space::Sm, Align::Stretch, false)))?;
   if state.pictures.is_empty() {
      let note = if state.finished { "No pictures in this channel." } else { "No pictures yet. Load more looks further back." };
      root.insert(&Node::create(ROOT, &text(note.to_owned(), TextStyle::Muted))?, None);
   } else {
      let grid = Node::create(ROOT, &Component::Scroll(Scroll {
         max_height: Some(options.height.clamp(200.0, 2000.0) as u32),
         columns:    options.columns.clamp(1.0, 6.0) as u8,
      }))?;
      let size = options.tile.clamp(64.0, 400.0) as u32;
      for (at, picture) in state.pictures.iter().enumerate() {
         let tile = Node::create(ROOT, &Component::Column(stack(Space::Xs, Align::Start, false)))?;
         let (width, height) = logic::fit(picture.width, picture.height, size);
         let image = Component::Image(Image {
            url: logic::sized(&picture.thumb, width, height),
            width,
            height,
         });
         // A refused picture leaves its buttons, so it can still be opened.
         if let Ok(shown) = Node::create(ROOT, &image) {
            tile.insert(&shown, None);
         }
         if options.captions {
            tile.insert(&Node::create(ROOT, &text(picture.name.clone(), TextStyle::Muted))?, None);
         }
         let row = Node::create(ROOT, &Component::Row(stack(Space::Xs, Align::Center, true)))?;
         let base = TILE + 3 * at as u32;
         row.insert(&button(base, "Open", ButtonStyle::Secondary, false)?, None);
         row.insert(&button(base + 1, "Jump", ButtonStyle::Ghost, false)?, None);
         row.insert(&button(base + 2, "Copy link", ButtonStyle::Ghost, false)?, None);
         tile.insert(&row, None);
         grid.insert(&tile, None);
      }
      root.insert(&grid, None);
   }
   let footer = Node::create(ROOT, &Component::Row(stack(Space::Sm, Align::End, false)))?;
   footer.insert(&button(MORE, "Load more", ButtonStyle::Secondary, state.finished)?, None);
   footer.insert(&button(CLOSE, "Close", ButtonStyle::Primary, false)?, None);
   Ok((root, footer))
}

fn show() {
   let options = Options::load();
   STATE.with_borrow_mut(|state| {
      state.dialog = None;
      let opened = build(state, &options).and_then(|(root, footer)| {
         open_dialog(
            &Dialog {
               title:    "Gallery".to_owned(),
               subtitle: Some(match state.pictures.len() {
                  1 => "1 picture".to_owned(),
                  count => format!("{count} pictures"),
               }),
               size:     DialogSize::Large,
            },
            &root,
            Some(&footer),
         )
      });
      match opened {
         Ok(dialog) => state.dialog = Some(dialog),
         Err(err) => toast(&format!("Gallery: could not open ({})", err.name())),
      }
   });
}

/// Loads `pages` more pages into the gallery, then shows it again.
async fn load(pages: u32) {
   if BUSY.replace(true) {
      return;
   }
   let options = Options::load();
   let (channel, mut before) = STATE.with_borrow(|state| (state.channel, state.oldest));
   for _ in 0..pages {
      match page(channel, before, &options).await {
         Ok((found, oldest, finished)) => STATE.with_borrow_mut(|state| {
            let mut all = std::mem::take(&mut state.pictures);
            all.extend(found);
            state.pictures = logic::unique(all);
            state.oldest = oldest.or(state.oldest);
            state.finished = finished;
            before = state.oldest;
         }),
         Err(err) => {
            toast(&format!("Gallery: {err}"));
            break;
         }
      }
      if STATE.with_borrow(|state| state.finished) {
         break;
      }
   }
   BUSY.set(false);
   show();
}

async fn open(place: Place) {
   let Some(channel) = place.channel else {
      toast("Gallery: open a channel first");
      return;
   };
   STATE.with_borrow_mut(|state| {
      state.channel = channel;
      state.guild = place.guild;
      state.oldest = None;
      state.finished = false;
      state.pictures.clear();
   });
   load(Options::load().preload.clamp(1.0, 5.0) as u32).await;
}

fn sync(options: &Options) {
   let button = (options.location != Location::Command)
      .then(|| {
         Node::create(OPEN, &Component::Button(Button {
            label:    "Gallery".to_owned(),
            icon:     Some(Icon::Mana("Images".to_owned())),
            style:    ButtonStyle::Icon,
            active:   false,
            disabled: false,
         }))
         .and_then(|node| {
            if options.location == Location::TitleBar && let Ok(mounted) = mount("title-bar", &node) {
               return Ok(mounted);
            }
            mount(Slot::HeaderActions.name(), &node)
         })
         .ok()
      })
      .flatten();
   STATE.with_borrow_mut(|state| state.button = button);
}

fn tile_press(tag: u32) {
   let at = ((tag - TILE) / 3) as usize;
   let Some((picture, channel, guild)) =
      STATE.with_borrow(|state| state.pictures.get(at).map(|picture| (picture.clone(), state.channel, state.guild)))
   else {
      return;
   };
   match (tag - TILE) % 3 {
      0 => {
         if open_url(&picture.url).is_err() {
            toast("Gallery: could not open the picture");
         }
      }
      1 => {
         STATE.with_borrow_mut(|state| state.dialog = None);
         if open_url(&logic::jump(guild, channel, picture.message)).is_err() {
            toast("Gallery: could not jump to the message");
         }
      }
      _ => {
         copy(&picture.url);
         toast("Link copied");
      }
   }
}

struct ChannelGallery;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [discord_read],
   description: "Shows every picture in the open channel or DM as a gallery, from a header button or /gallery",
   version: "0.2.0",
   author: "DavidHiFi",
)]
impl Plugin for ChannelGallery {
   async fn init() -> Result<(), String> {
      sync(&Options::load());
      let command = declare(0, "gallery", "Show the pictures in this channel", None, &[])
         .map_err(|err| format!("/gallery: {err:?}"))?;
      STATE.with_borrow_mut(|state| state.command = Some(command));
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      if matches!(key, OptionsKey::Location) {
         sync(&settings);
      }
   }

   async fn command_with(_tag: u32, _arguments: Vec<Argument>, place: Place) -> Outcome {
      open(place).await;
      Outcome::None
   }

   async fn ui_event(tag: u32, event: Event, place: Place) {
      match (tag, event) {
         (OPEN, Event::Press) => open(place).await,
         (ROOT, Event::Dismissed) | (CLOSE, Event::Press) => STATE.with_borrow_mut(|state| {
            state.dialog = None;
            state.pictures.clear();
         }),
         (MORE, Event::Press) => load(1).await,
         (tag, Event::Press) if tag >= TILE => tile_press(tag),
         _ => {}
      }
   }
}
