mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler::Event as UiEvent;
use logic::{
   Collection,
   Collections,
   Gif,
   SortBy,
};
use sunbird::plugin::{
   host::{
      local_offset,
      now,
   },
   json::Value,
   storage,
   types::Place,
   ui::{
      Align,
      Button,
      ButtonStyle,
      Choice,
      Component,
      Dialog,
      DialogSize,
      GifAction,
      Icon,
      Image,
      Input,
      InputStyle,
      Mounted,
      Node,
      PickedGif,
      Scroll,
      Space,
      Stack,
      Text,
      TextStyle,
      UiError,
      add_gif_action,
      choose,
      copy,
      insert_composer,
      mount,
      open_dialog,
      toast,
   },
};
use sunbird_sdk::Slot;

const PICK: u32 = 1;
const PICKER_BUTTON: u32 = 2;
const DIALOG: u32 = 3;
const CLOSE: u32 = 4;
const BACK: u32 = 5;
const NEW: u32 = 6;
const IMPORT: u32 = 7;
const EXPORT: u32 = 8;
const RESET: u32 = 9;
const TEXT: u32 = 10;
const SAVE: u32 = 11;
const CANCEL: u32 = 12;
/// `OPEN + n` opens the n-th collection drawn, `MORE + n` its menu, `USE + n` types the n-th GIF
/// drawn and `GIF_MORE + n` opens that GIF's menu.
const OPEN: u32 = 1000;
const MORE: u32 = 2000;
const USE: u32 = 3000;
const GIF_MORE: u32 = 4000;
const KEY: &str = "collections";

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum SortType {
   #[choice(value = "1", label = "Name")]
   Name,
   #[choice(value = "2", label = "Creation Date")]
   Created,
   #[choice(value = "3", label = "Modified Date")]
   Modified,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum SortOrder {
   #[choice(value = "asc", label = "Ascending")]
   Ascending,
   #[choice(value = "desc", label = "Descending")]
   Descending,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(key = "itemPrefix", title = "Item prefix", description = "The prefix for gif and image items", default = "gc-item:")]
   item_prefix:       String,
   #[setting(key = "collectionPrefix", title = "Collection prefix", description = "The prefix for collections", default = "gc:")]
   collection_prefix: String,
   #[setting(key = "stopWarnings", title = "Skip warnings", description = "Stop deletion warnings", default = false)]
   stop_warnings:     bool,
   #[setting(key = "showCopyImageLink", title = "Copy Image Link", description = "Show the 'Copy Image Link' option in gif menus", default = false)]
   image_link:        bool,
   #[setting(key = "preventDuplicates", title = "Prevent duplicates", description = "Prevent adding the same GIF to a collection multiple times", default = false)]
   no_doubles:        bool,
   #[setting(
      key = "defaultEmptyCollectionImage",
      title = "Empty collection image",
      description = "The image / gif that will be shown when a collection has no images / gifs",
      default = "https://c.tenor.com/YEG33HsLEaIAAAAC/parksandrec-oops.gif"
   )]
   empty_image:       String,
   #[setting(key = "collectionsSortType", title = "Sort by", description = "Default sorting for collections", default = SortType::Name)]
   sort_type:         SortType,
   #[setting(key = "collectionsSortOrder", title = "Sort order", description = "Default sort order for collections", default = SortOrder::Ascending)]
   sort_order:        SortOrder,
   #[setting(key = "pickerButton", title = "Collections button", description = "Shows a Collections button in the GIF picker that opens your collections", default = true)]
   picker_button:     bool,
   #[setting(key = "closeOnPick", title = "Close after picking", description = "Closes the collections window after a GIF is put in the message box", default = true)]
   close_on_pick:     bool,
   #[setting(key = "gifsPerRow", title = "GIFs per row", description = "How many GIFs each row of a collection shows (1 to 6)", default = 3.0)]
   per_row:           f64,
   #[setting(key = "previewSize", title = "Preview size", description = "How wide each picture in the collections window is, in pixels (40 to 400)", default = 140.0)]
   preview:           f64,
}

impl Options {
   fn sort(&self) -> (SortBy, bool) {
      let by = match self.sort_type {
         SortType::Name => SortBy::Name,
         SortType::Created => SortBy::Created,
         SortType::Modified => SortBy::Modified,
      };
      (by, self.sort_order == SortOrder::Descending)
   }

   fn per_row(&self) -> u8 {
      if self.per_row.is_finite() { self.per_row.clamp(1.0, 6.0) as u8 } else { 3 }
   }

   fn preview(&self) -> u32 {
      if self.preview.is_finite() { self.preview.clamp(40.0, 400.0) as u32 } else { 140 }
   }
}

/// What the collections window shows.
#[derive(Clone)]
enum View {
   List,
   Open(String),
   /// A new collection, holding the GIF that asked for it, or a rename of `renaming`.
   Name { renaming: Option<String>, pending: Option<Gif> },
   Import,
}

struct Shown {
   _dialog: Mounted,
   root:    Node,
   body:    Option<Node>,
   view:    View,
   /// What the typed box holds now.
   draft:   String,
   /// Collection names in the order drawn, for `OPEN` and `MORE`.
   names:   Vec<String>,
   /// GIF ids in the order drawn, for `USE` and `GIF_MORE`.
   gifs:    Vec<String>,
}

#[derive(Default)]
struct State {
   all:    Collections,
   shown:  Option<Shown>,
   picker: Option<GifAction>,
   button: Option<Mounted>,
   made:   u64,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn button(label: &str, style: ButtonStyle) -> Component {
   Component::Button(Button { label: label.to_owned(), icon: None, style, active: false, disabled: false })
}

fn line(value: String, style: TextStyle) -> Component {
   Component::Text(Text { value, style, color: None })
}

fn stack(row: bool, gap: Space, align: Align, wrap: bool) -> Component {
   let stack = Stack { gap, align, wrap };
   if row { Component::Row(stack) } else { Component::Column(stack) }
}

fn number(value: Option<Value>) -> Option<u64> {
   let value = value?;
   value.unsigned().or_else(|| value.number().filter(|n| n.is_finite() && *n >= 0.0).map(|n| n as u64))
}

fn gif_of(value: &Value) -> Option<Gif> {
   let url = value.get("url")?.text()?;
   Some(Gif {
      id: value.get("id").and_then(|i| i.text()).unwrap_or_else(|| url.clone()),
      src: value.get("src").and_then(|s| s.text()).unwrap_or_else(|| url.clone()),
      width: number(value.get("width")).unwrap_or(0).min(u64::from(u32::MAX)) as u32,
      height: number(value.get("height")).unwrap_or(0).min(u64::from(u32::MAX)) as u32,
      added_at: number(value.get("addedAt")),
      url,
   })
}

fn collection_of(value: &Value) -> Option<Collection> {
   let name = value.get("name")?.text()?;
   let gifs: Vec<Gif> = value.get("gifs").map(|g| g.items()).unwrap_or_default().iter().filter_map(gif_of).collect();
   let src = value.get("src").and_then(|s| s.text()).unwrap_or_default();
   Some(Collection {
      format: number(value.get("format")).map_or_else(|| logic::format_of(&src), |f| if f == 2 { 2 } else { 1 }),
      src,
      name,
      gifs,
      created_at: number(value.get("createdAt")),
      last_updated: number(value.get("lastUpdated")),
   })
}

/// The collections out of an export file, or `None` when it is not one.
fn parse(text: &str) -> Option<Collections> {
   let json = Value::parse(text)?;
   let list = json.get("collections")?.items();
   Some(Collections::capped(list.iter().filter_map(collection_of).collect()))
}

fn load() -> Collections {
   storage::get(KEY).and_then(|text| parse(&text)).unwrap_or_default()
}

fn save(all: &Collections) {
   if let Err(err) = storage::set(KEY, &all.encode()) {
      toast(&format!("GIF Collections: could not save ({})", err.name()));
   }
}

fn when(at: Option<u64>) -> String {
   at.map_or_else(|| "Unknown".to_owned(), |at| logic::date_time(at, local_offset(at).unwrap_or(0)))
}

fn view_list(state: &State, options: &Options, body: &Node) -> Result<Vec<String>, UiError> {
   let tools = Node::create(DIALOG, &stack(true, Space::Sm, Align::Center, true))?;
   tools.insert(&Node::create(NEW, &button("Create Collection", ButtonStyle::Primary))?, None);
   tools.insert(&Node::create(IMPORT, &button("Import Collections", ButtonStyle::Secondary))?, None);
   tools.insert(&Node::create(EXPORT, &button("Export Collections", ButtonStyle::Secondary))?, None);
   tools.insert(&Node::create(RESET, &button("Reset Collections", ButtonStyle::Danger))?, None);
   body.insert(&tools, None);
   if state.all.list.is_empty() {
      let empty = "No collections yet. Right-click a GIF in the GIF picker and pick Add To Collection.";
      body.insert(&Node::create(DIALOG, &line(empty.to_owned(), TextStyle::Muted))?, None);
      return Ok(Vec::new());
   }
   let size = options.preview();
   let grid = Node::create(DIALOG, &Component::Scroll(Scroll { max_height: Some(520), columns: options.per_row() }))?;
   let (by, descending) = options.sort();
   let mut names = Vec::new();
   for (n, at) in state.all.sorted(by, descending).into_iter().enumerate() {
      let collection = &state.all.list[at];
      let card = Node::create(DIALOG, &stack(false, Space::Xs, Align::Start, false))?;
      let picture = Image { url: collection.src.clone(), width: size, height: size * 3 / 4 };
      if let Ok(picture) = Node::create(OPEN + n as u32, &Component::Image(picture)) {
         card.insert(&picture, None);
      }
      card.insert(&Node::create(DIALOG, &line(logic::strip_prefix(&collection.name).to_owned(), TextStyle::Label))?, None);
      let count = collection.gifs.len();
      card.insert(&Node::create(DIALOG, &line(format!("{count} {}", if count == 1 { "GIF" } else { "GIFs" }), TextStyle::Muted))?, None);
      let actions = Node::create(DIALOG, &stack(true, Space::Xs, Align::Center, false))?;
      actions.insert(&Node::create(OPEN + n as u32, &button("Open", ButtonStyle::Primary))?, None);
      actions.insert(&Node::create(MORE + n as u32, &button("More", ButtonStyle::Ghost))?, None);
      card.insert(&actions, None);
      grid.insert(&card, None);
      names.push(collection.name.clone());
   }
   body.insert(&grid, None);
   Ok(names)
}

fn view_open(state: &State, options: &Options, body: &Node, name: &str) -> Result<Vec<String>, UiError> {
   let head = Node::create(DIALOG, &stack(true, Space::Sm, Align::Center, false))?;
   head.insert(&Node::create(BACK, &button("Back", ButtonStyle::Secondary))?, None);
   head.insert(&Node::create(DIALOG, &line(logic::strip_prefix(name).to_owned(), TextStyle::Heading))?, None);
   body.insert(&head, None);
   let Some(collection) = state.all.find(name) else {
      body.insert(&Node::create(DIALOG, &line("This collection is gone.".to_owned(), TextStyle::Muted))?, None);
      return Ok(Vec::new());
   };
   if collection.gifs.is_empty() {
      body.insert(&Node::create(DIALOG, &line("This collection is empty.".to_owned(), TextStyle::Muted))?, None);
      return Ok(Vec::new());
   }
   let size = options.preview();
   let grid = Node::create(DIALOG, &Component::Scroll(Scroll { max_height: Some(520), columns: options.per_row() }))?;
   let mut ids = Vec::new();
   // Newest first, as the original lists them.
   for (n, gif) in collection.gifs.iter().rev().enumerate() {
      let cell = Node::create(DIALOG, &stack(false, Space::Xs, Align::Start, false))?;
      let height = if gif.width == 0 { size } else { (u64::from(size) * u64::from(gif.height) / u64::from(gif.width)).clamp(u64::from(size / 3), u64::from(size * 2)) as u32 };
      if let Ok(picture) = Node::create(USE + n as u32, &Component::Image(Image { url: gif.src.clone(), width: size, height })) {
         cell.insert(&picture, None);
      }
      let actions = Node::create(DIALOG, &stack(true, Space::Xs, Align::Center, false))?;
      actions.insert(&Node::create(USE + n as u32, &button("Use", ButtonStyle::Primary))?, None);
      actions.insert(&Node::create(GIF_MORE + n as u32, &button("More", ButtonStyle::Ghost))?, None);
      cell.insert(&actions, None);
      grid.insert(&cell, None);
      ids.push(gif.id.clone());
   }
   body.insert(&grid, None);
   Ok(ids)
}

fn view_form(body: &Node, title: &str, hint: &str, initial: &str, multiline: bool, action: &str) -> Result<(), UiError> {
   body.insert(&Node::create(DIALOG, &line(title.to_owned(), TextStyle::Label))?, None);
   let input = Input { initial: initial.to_owned(), placeholder: hint.to_owned(), style: InputStyle::Plain, multiline };
   body.insert(&Node::create(TEXT, &Component::Input(input))?, None);
   let actions = Node::create(DIALOG, &stack(true, Space::Sm, Align::Center, false))?;
   actions.insert(&Node::create(SAVE, &button(action, ButtonStyle::Primary))?, None);
   actions.insert(&Node::create(CANCEL, &button("Cancel", ButtonStyle::Secondary))?, None);
   body.insert(&actions, None);
   Ok(())
}

/// Draws the open window anew for its view.
fn redraw(state: &mut State) {
   let Some(view) = state.shown.as_ref().map(|s| s.view.clone()) else { return };
   let options = Options::load();
   let drawn = (|| {
      let body = Node::create(DIALOG, &stack(false, Space::Md, Align::Stretch, false))?;
      let (names, gifs) = match &view {
         View::List => (view_list(state, &options, &body)?, Vec::new()),
         View::Open(name) => (Vec::new(), view_open(state, &options, &body, name)?),
         View::Name { renaming, .. } => {
            let (title, initial, action) = match renaming {
               Some(old) => ("Rename", logic::strip_prefix(old), "Rename"),
               None => ("Create Collection", "", "Create"),
            };
            view_form(&body, title, "Collection Name", initial, false, action)?;
            (Vec::new(), Vec::new())
         },
         View::Import => {
            let warning = "Importing collections will overwrite your current collections. Paste the text of an exported collections file below.";
            body.insert(&Node::create(DIALOG, &line(warning.to_owned(), TextStyle::Muted))?, None);
            view_form(&body, "Import Collections", "{\"collections\": [...]}", "", true, "Import")?;
            (Vec::new(), Vec::new())
         },
      };
      Ok::<_, UiError>((body, names, gifs))
   })();
   let Some(shown) = state.shown.as_mut() else { return };
   match drawn {
      Ok((body, names, gifs)) => {
         if let Some(old) = shown.body.take() {
            shown.root.remove(&old);
         }
         shown.root.insert(&body, None);
         shown.body = Some(body);
         shown.names = names;
         shown.gifs = gifs;
      },
      Err(err) => toast(&format!("GIF Collections: could not draw the window ({})", err.name())),
   }
}

/// Opens the collections window on `view`, or moves the open one there.
fn show(view: View) {
   STATE.with_borrow_mut(|state| {
      let draft = match &view {
         View::Name { renaming: Some(old), .. } => logic::strip_prefix(old).to_owned(),
         _ => String::new(),
      };
      if let Some(shown) = state.shown.as_mut() {
         shown.view = view;
         shown.draft = draft;
      } else {
         let opened = (|| {
            let root = Node::create(DIALOG, &stack(false, Space::Md, Align::Stretch, false))?;
            let footer = Node::create(DIALOG, &stack(true, Space::Sm, Align::End, false))?;
            footer.insert(&Node::create(CLOSE, &button("Close", ButtonStyle::Secondary))?, None);
            let dialog = Dialog { title: "GIF Collections".to_owned(), subtitle: None, size: DialogSize::Large };
            let mounted = open_dialog(&dialog, &root, Some(&footer))?;
            Ok::<_, UiError>(Shown { _dialog: mounted, root, body: None, view, draft, names: Vec::new(), gifs: Vec::new() })
         })();
         match opened {
            Ok(shown) => state.shown = Some(shown),
            Err(err) => {
               toast(&format!("GIF Collections: could not open the window ({})", err.name()));
               return;
            },
         }
      }
      redraw(state);
   });
}

/// Changes the collections, saves them and redraws the open window. `Err` is shown as a toast.
fn change<T>(edit: impl FnOnce(&mut Collections, &Options, u64) -> Result<T, &'static str>) -> Option<T> {
   let options = Options::load();
   STATE.with_borrow_mut(|state| {
      match edit(&mut state.all, &options, now()) {
         Ok(done) => {
            save(&state.all);
            redraw(state);
            Some(done)
         },
         Err(why) => {
            toast(why);
            None
         },
      }
   })
}

fn new_gif(picked: PickedGif) -> Gif {
   let options = Options::load();
   let at = now();
   let count = STATE.with_borrow_mut(|state| {
      state.made = state.made.wrapping_add(1);
      state.made
   });
   Gif {
      id:       logic::new_id(&options.item_prefix, at, count),
      src:      picked.src.unwrap_or_else(|| picked.url.clone()),
      url:      picked.url,
      width:    picked.width,
      height:   picked.height,
      added_at: Some(at),
   }
}

fn row(label: &str, danger: bool) -> Choice {
   Choice { label: label.to_owned(), icon: None, danger }
}

/// Asks before something that cannot be undone, unless warnings are off.
async fn sure(message: String, action: &str) -> bool {
   if Options::load().stop_warnings {
      return true;
   }
   choose(Some("Are you sure?".to_owned()), Some(message), vec![row(action, true), row("Cancel", false)]).await == Some(0)
}

/// The collections in the order the settings sort them.
fn sorted_names() -> Vec<String> {
   let (by, descending) = Options::load().sort();
   STATE.with_borrow(|state| state.all.sorted(by, descending).into_iter().map(|at| state.all.list[at].name.clone()).collect())
}

async fn add_to_collection(gif: Gif) {
   let names = sorted_names();
   let mut rows: Vec<Choice> = names.iter().map(|name| row(logic::strip_prefix(name), false)).collect();
   rows.push(row("Create Collection", false));
   let Some(picked) = choose(Some("Add To Collection".to_owned()), None, rows).await else { return };
   match names.get(picked as usize) {
      Some(name) => {
         let name = name.clone();
         if change(|all, options, at| all.add(&name, gif, options.no_doubles, at)).is_some() {
            toast(&format!("Added to {}", logic::strip_prefix(&name)));
         }
      },
      None => show(View::Name { renaming: None, pending: Some(gif) }),
   }
}

fn place_button(options: &Options) {
   let mounted = if options.picker_button {
      let made = Node::create(PICKER_BUTTON, &Component::Button(Button {
         label:    "Collections".to_owned(),
         icon:     Some(Icon::Mana("Gif".to_owned())),
         style:    ButtonStyle::Secondary,
         active:   false,
         disabled: false,
      }))
      .and_then(|node| mount(Slot::GifPicker.name(), &node));
      match made {
         Ok(mounted) => Some(mounted),
         Err(err) => {
            toast(&format!("GIF Collections: no room for a button in the GIF picker ({})", err.name()));
            None
         },
      }
   } else {
      None
   };
   STATE.with_borrow_mut(|state| state.button = mounted);
}

async fn collection_menu(name: String) {
   let rows = vec![row("Collection Information", false), row("Rename", false), row("Delete Collection", true)];
   match choose(Some(logic::strip_prefix(&name).to_owned()), None, rows).await {
      Some(0) => {
         let Some((count, created, updated)) = STATE.with_borrow(|state| state.all.find(&name).map(|c| (c.gifs.len(), c.created_at, c.last_updated))) else { return };
         let text = format!("Name: {}\nGifs: {count}\nCreated At: {}\nLast Updated: {}", logic::strip_prefix(&name), when(created), when(updated));
         choose(Some("Collection Information".to_owned()), Some(text), vec![row("Close", false)]).await;
      },
      Some(1) => show(View::Name { renaming: Some(name), pending: None }),
      Some(2) => {
         if sure(format!("This will delete the collection {}", logic::strip_prefix(&name)), "Delete").await {
            change(|all, _, _| if all.delete(&name) { Ok(()) } else { Err("Collection not found") });
         }
      },
      _ => {},
   }
}

async fn gif_menu(id: String) {
   let Some((holder, gif)) = STATE.with_borrow(|state| {
      let holder = state.all.list.iter().find(|c| c.gifs.iter().any(|g| g.id == id))?;
      Some((holder.name.clone(), holder.gifs.iter().find(|g| g.id == id)?.clone()))
   }) else {
      return;
   };
   let image_link = Options::load().image_link;
   let mut labels = vec!["Copy URL"];
   if image_link {
      labels.push("Copy Image Link");
   }
   labels.extend(["Information", "Move To Collection", "Remove"]);
   let rows: Vec<Choice> = labels.iter().map(|label| row(label, *label == "Remove")).collect();
   let Some(picked) = choose(None, None, rows).await else { return };
   match labels.get(picked as usize).copied() {
      Some("Copy URL") => {
         copy(&gif.url);
         toast("URL copied");
      },
      Some("Copy Image Link") => {
         copy(&gif.src);
         toast("Image link copied");
      },
      Some("Information") => {
         let text = format!("Added At: {}\nWidth: {}\nHeight: {}", when(gif.added_at), gif.width, gif.height);
         choose(Some("Information".to_owned()), Some(text), vec![row("Close", false)]).await;
      },
      Some("Move To Collection") => {
         let names: Vec<String> = sorted_names().into_iter().filter(|name| *name != holder).collect();
         if names.is_empty() {
            toast("There is no other collection to move it to");
            return;
         }
         let rows = names.iter().map(|name| row(logic::strip_prefix(name), false)).collect();
         let Some(to) = choose(Some("Move To Collection".to_owned()), None, rows).await else { return };
         if let Some(to) = names.get(to as usize) {
            let to = to.clone();
            if change(|all, options, at| all.move_gif(&id, &holder, &to, &options.empty_image, at)).is_some() {
               toast(&format!("Moved to {}", logic::strip_prefix(&to)));
            }
         }
      },
      Some("Remove") => {
         if sure("This will remove the GIF from the collection".to_owned(), "Remove").await {
            change(|all, options, at| if all.remove(&id, &options.empty_image, at) { Ok(()) } else { Err("Gif not found") });
         }
      },
      _ => {},
   }
}

fn use_gif(id: &str) {
   let Some(url) = STATE.with_borrow(|state| state.all.list.iter().flat_map(|c| &c.gifs).find(|g| g.id == id).map(|g| g.url.clone())) else { return };
   match insert_composer(&format!("{url} ")) {
      Ok(()) => {
         if Options::load().close_on_pick {
            STATE.with_borrow_mut(|state| state.shown = None);
         }
      },
      Err(err) => toast(&format!("GIF Collections: could not reach the message box ({})", err.name())),
   }
}

/// The form's main button, or Enter in it.
async fn submit() {
   let Some((view, draft)) = STATE.with_borrow(|state| state.shown.as_ref().map(|s| (s.view.clone(), s.draft.clone()))) else { return };
   match view {
      View::Name { renaming: None, pending } => {
         if change(|all, options, at| all.create(&draft, &options.collection_prefix, pending.into_iter().collect(), &options.empty_image, at)).is_some() {
            toast("Collection created");
            show(View::List);
         }
      },
      View::Name { renaming: Some(old), .. } => {
         if change(|all, options, at| all.rename(&old, &draft, &options.collection_prefix, at)).is_some() {
            show(View::List);
         }
      },
      View::Import => {
         let Some(found) = parse(&draft) else {
            toast("Invalid collections format");
            return;
         };
         if !sure("Importing collections will overwrite your current collections.".to_owned(), "Import").await {
            return;
         }
         let count = found.list.len();
         change(|all, _, _| {
            *all = found;
            Ok(())
         });
         toast(&format!("Imported {count} {}", if count == 1 { "collection" } else { "collections" }));
         show(View::List);
      },
      _ => {},
   }
}

struct GifCollections;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [http],
   description: "Allows you to create collections of gifs",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
   warning: "Shows your saved GIFs by loading their pictures from the sites they came from, like Tenor",
)]
impl Plugin for GifCollections {
   async fn init() -> Result<(), String> {
      let all = load();
      let picker = add_gif_action(PICK, &Choice { label: "Add To Collection".to_owned(), icon: Some(Icon::Mana("Gif".to_owned())), danger: false })
         .map_err(|err| format!("the GIF picker has no menu here ({})", err.name()))?;
      STATE.with_borrow_mut(|state| {
         state.all = all;
         state.picker = Some(picker);
      });
      place_button(&Options::load());
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      match key {
         OptionsKey::PickerButton => place_button(&settings),
         OptionsKey::ItemPrefix | OptionsKey::CollectionPrefix | OptionsKey::NoDoubles | OptionsKey::StopWarnings | OptionsKey::ImageLink => {},
         _ => STATE.with_borrow_mut(redraw),
      }
   }

   async fn gif_action(_tag: u32, gif: PickedGif) {
      add_to_collection(new_gif(gif)).await;
   }

   async fn ui_event(tag: u32, event: UiEvent, _place: Place) {
      match (tag, event) {
         (TEXT, UiEvent::Input(text)) => STATE.with_borrow_mut(|state| {
            if let Some(shown) = state.shown.as_mut() {
               shown.draft = text;
            }
         }),
         (TEXT, UiEvent::Submit(text)) => {
            STATE.with_borrow_mut(|state| {
               if let Some(shown) = state.shown.as_mut() {
                  shown.draft = text;
               }
            });
            submit().await;
         },
         (SAVE, UiEvent::Press) => submit().await,
         (PICKER_BUTTON, UiEvent::Press) => show(View::List),
         (CLOSE, UiEvent::Press) | (DIALOG, UiEvent::Dismissed) => STATE.with_borrow_mut(|state| state.shown = None),
         (BACK | CANCEL, UiEvent::Press) => show(View::List),
         (NEW, UiEvent::Press) => show(View::Name { renaming: None, pending: None }),
         (IMPORT, UiEvent::Press) => show(View::Import),
         (EXPORT, UiEvent::Press) => {
            let text = STATE.with_borrow(|state| state.all.encode());
            copy(&Value::parse(&text).map_or(text, |json| json.to_pretty_text()));
            toast("Collections copied. Paste them into a file to keep them");
         },
         (RESET, UiEvent::Press) => {
            if sure("Resetting collections will remove all your collections.".to_owned(), "Reset").await {
               change(|all, _, _| {
                  all.list.clear();
                  Ok(())
               });
            }
         },
         (tag, UiEvent::Press) if (OPEN..MORE).contains(&tag) => {
            let name = STATE.with_borrow(|state| state.shown.as_ref()?.names.get((tag - OPEN) as usize).cloned());
            if let Some(name) = name {
               show(View::Open(name));
            }
         },
         (tag, UiEvent::Press) if (MORE..USE).contains(&tag) => {
            let name = STATE.with_borrow(|state| state.shown.as_ref()?.names.get((tag - MORE) as usize).cloned());
            if let Some(name) = name {
               collection_menu(name).await;
            }
         },
         (tag, UiEvent::Press) if (USE..GIF_MORE).contains(&tag) => {
            let id = STATE.with_borrow(|state| state.shown.as_ref()?.gifs.get((tag - USE) as usize).cloned());
            if let Some(id) = id {
               use_gif(&id);
            }
         },
         (tag, UiEvent::Press) if tag >= GIF_MORE => {
            let id = STATE.with_borrow(|state| state.shown.as_ref()?.gifs.get((tag - GIF_MORE) as usize).cloned());
            if let Some(id) = id {
               gif_menu(id).await;
            }
         },
         _ => {},
      }
   }
}
