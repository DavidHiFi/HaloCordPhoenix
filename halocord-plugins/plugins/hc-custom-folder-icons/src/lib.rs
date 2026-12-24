mod logic;

use std::{
   cell::RefCell,
   collections::{
      BTreeMap,
      BTreeSet,
   },
};

use exports::sunbird::plugin::ui_handler::Event as UiEvent;
use logic::Icon;
use sunbird::plugin::{
   gateway::{
      Filter,
      GatewayError,
      Payload,
      Subscription,
      subscribe,
   },
   json::Value,
   storage,
   types::Place,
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
      open_dialog,
      set_folder_icon,
      toast,
   },
};
use sunbird_sdk::Event;

const KEY: &str = "icons";

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "menuRow",
      title = "Change Folder Icon row",
      description = "Adds Change Folder Icon to the right-click menu of a server that sits in a folder",
      default = true
   )]
   row:   bool,
   #[setting(key = "menuLabel", title = "Row label", description = "The words on that row", default = "Change Folder Icon")]
   label: String,
   #[setting(
      key = "folderIcons",
      title = "Folder pictures by id",
      description = "One folder per line as folder id = picture address. These win over pictures set from the menu",
      default = "",
      multiline
   )]
   typed: String,
   #[setting(
      key = "solidIcon",
      title = "Solid background",
      description = "Shows a solid background on folders with custom icons. Waits on HaloCord drawing a backdrop behind folder pictures",
      default = false
   )]
   #[allow(dead_code)]
   solid: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Ready,
   Settings,
   Row,
   Dialog,
   Url,
   Size,
   Save,
   Unset,
   Cancel,
}

/// The open box: which folder, what has been typed and dragged so far.
struct Open {
   _dialog: Mounted,
   folder:  u64,
   url:     String,
   size:    u32,
   size_at: Node,
   save:    Node,
}

#[derive(Default)]
struct State {
   /// Which folder each server sits in.
   folders: BTreeMap<u64, u64>,
   /// Pictures set from the menu, kept between starts.
   saved:   BTreeMap<u64, Icon>,
   /// What is drawn now, by folder. Dropping a mount takes the picture away.
   drawn:   BTreeMap<u64, (String, Mounted)>,
   hooks:   Vec<Subscription>,
   row:     Option<Action>,
   open:    Option<Open>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn load_saved() -> BTreeMap<u64, Icon> {
   let Some(json) = storage::get(KEY).and_then(|text| Value::parse(&text)) else { return BTreeMap::new() };
   json
      .entries()
      .into_iter()
      .filter_map(|(id, icon)| {
         let url = logic::web_url(&icon.get("url")?.text()?)?;
         let size = icon.get("size").and_then(|s| s.unsigned()).map_or(logic::SIZES.2, |s| logic::clamp_size(s as u32));
         Some((id.parse().ok()?, Icon { url, size }))
      })
      .take(logic::MOST_ICONS)
      .collect()
}

fn store(saved: &BTreeMap<u64, Icon>) {
   if let Err(err) = storage::set(KEY, &logic::encode(saved)) {
      toast(&format!("Custom Folder Icons: could not save ({})", err.name()));
   }
}

/// Draws what should be drawn: the menu's pictures, with the typed lines on
/// top. Only folders that still hold a server get a call: the host's picture
/// layer crashes on an empty or vanished folder tile, so a picture waits until
/// the folder list shows its folder again.
fn draw(state: &mut State, options: &Options) {
   let live: BTreeSet<u64> = state.folders.values().copied().collect();
   let mut wanted: BTreeMap<u64, String> =
      state.saved.iter().filter(|(id, _)| live.contains(id)).map(|(id, icon)| (*id, icon.url.clone())).collect();
   wanted.extend(
      logic::parse_lines(&options.typed)
         .into_iter()
         .filter(|(id, _)| live.contains(id))
         .map(|(id, icon)| (id, icon.url)),
   );
   state.drawn.retain(|folder, (url, _)| wanted.get(folder) == Some(url));
   let mut failed = None;
   for (folder, url) in wanted.into_iter().take(logic::MOST_ICONS) {
      if state.drawn.contains_key(&folder) {
         continue;
      }
      match set_folder_icon(folder, &url) {
         Ok(mounted) => {
            state.drawn.insert(folder, (url, mounted));
         },
         Err(err) => failed = Some(err),
      }
   }
   if let Some(err) = failed {
      toast(&format!("Custom Folder Icons: a folder picture could not be drawn ({})", err.name()));
   }
}

fn place_row(options: &Options) {
   let placed = if options.row {
      let row = MenuAction {
         row:         Choice { label: options.label.clone(), icon: None, danger: false },
         priority:    0,
         conditional: true,
         children:    Vec::new(),
      };
      match add_menu_action(Hook::Row.into(), MenuTarget::Guild, &row) {
         Ok(placed) => Some(placed),
         Err(err) => {
            toast(&format!("Custom Folder Icons: no server menu row here ({})", err.name()));
            None
         },
      }
   } else {
      None
   };
   STATE.with_borrow_mut(|state| state.row = placed);
}

fn line(value: &str, style: TextStyle) -> Component {
   Component::Text(Text { value: value.to_owned(), style, color: None })
}

fn button(label: &str, style: ButtonStyle, disabled: bool) -> Component {
   Component::Button(Button { label: label.to_owned(), icon: None, style, active: false, disabled })
}

fn slider(size: u32) -> Slider {
   let (min, max, start) = logic::SIZES;
   Slider {
      min:   min as f32,
      max:   max as f32,
      step:  1.0,
      value: size as f32,
      marks: [min, start, max].iter().map(|&v| SliderMark { value: v as f32, label: Some(format!("{v}%")) }).collect(),
   }
}

fn open_box(folder: u64, icon: Option<&Icon>) -> Result<Open, UiError> {
   let url = icon.map(|i| i.url.clone()).unwrap_or_default();
   let size = icon.map_or(logic::SIZES.2, |i| i.size);
   let root = Node::create(Hook::Dialog.into(), &Component::Column(Stack { gap: Space::Md, align: Align::Stretch, wrap: false }))?;
   root.insert(&Node::create(Hook::Dialog.into(), &line("Icon URL", TextStyle::Label))?, None);
   root.insert(
      &Node::create(
         Hook::Url.into(),
         &Component::Input(Input {
            initial:     url.clone(),
            placeholder: "https://example.com/image.png".to_owned(),
            style:       InputStyle::Plain,
            multiline:   false,
         }),
      )?,
      None,
   );
   let size_at = Node::create(Hook::Dialog.into(), &line(&format!("Size {size}%"), TextStyle::Label))?;
   root.insert(&size_at, None);
   root.insert(&Node::create_slider(Hook::Size.into(), &slider(size))?, None);
   root.insert(
      &Node::create(
         Hook::Dialog.into(),
         &line("You might have to hover the folder after setting in order for it to refresh.", TextStyle::Muted),
      )?,
      None,
   );
   let footer = Node::create(Hook::Dialog.into(), &Component::Row(Stack { gap: Space::Sm, align: Align::End, wrap: false }))?;
   footer.insert(&Node::create(Hook::Unset.into(), &button("Unset Icon", ButtonStyle::Danger, icon.is_none()))?, None);
   footer.insert(&Node::create(Hook::Cancel.into(), &button("Cancel", ButtonStyle::Secondary, false))?, None);
   let save = Node::create(Hook::Save.into(), &button("Save", ButtonStyle::Primary, logic::web_url(&url).is_none()))?;
   footer.insert(&save, None);
   let dialog = open_dialog(&Dialog { title: "Change Folder Icon".to_owned(), subtitle: None, size: DialogSize::Small }, &root, Some(&footer))?;
   Ok(Open { _dialog: dialog, folder, url, size, size_at, save })
}

fn save() {
   STATE.with_borrow_mut(|state| {
      let Some(open) = state.open.take() else { return };
      let Some(url) = logic::web_url(&open.url) else {
         toast("Custom Folder Icons: that is not a web picture address");
         state.open = Some(open);
         return;
      };
      if state.saved.len() >= logic::MOST_ICONS && !state.saved.contains_key(&open.folder) {
         toast(&format!("Custom Folder Icons: {} folders already have a picture", logic::MOST_ICONS));
         state.open = Some(open);
         return;
      }
      state.saved.insert(open.folder, Icon { url, size: open.size });
      store(&state.saved);
      draw(state, &Options::load());
   });
}

fn unset() {
   STATE.with_borrow_mut(|state| {
      let Some(open) = state.open.take() else { return };
      state.saved.remove(&open.folder);
      store(&state.saved);
      draw(state, &Options::load());
   });
}

struct CustomFolderIcons;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway, http],
   description: "Sets a custom picture on any server folder from the right-click menu of a server inside it",
   version: "0.1.0",
   author: "DavidHiFi",
   tags: Hook,
)]
impl Plugin for CustomFolderIcons {
   async fn init() -> Result<(), String> {
      let all = || Filter { channel: None, guild: None, author: None };
      let gateway = |err: GatewayError| err.name().to_owned();
      let hooks = vec![
         subscribe(Hook::Ready.into(), Event::Ready.name(), all()).map_err(gateway)?,
         subscribe(Hook::Settings.into(), Event::UserSettingsProtoUpdate.name(), all()).map_err(gateway)?,
      ];
      let options = Options::load();
      STATE.with_borrow_mut(|state| {
         state.hooks = hooks;
         state.saved = load_saved();
         draw(state, &options);
      });
      place_row(&options);
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      match key {
         OptionsKey::Row | OptionsKey::Label => {
            STATE.with_borrow_mut(|state| state.row = None);
            place_row(&settings);
         },
         OptionsKey::Typed => STATE.with_borrow_mut(|state| draw(state, &settings)),
         OptionsKey::Solid => {},
      }
   }

   async fn gateway_event(tag: Hook, payload: &Payload) {
      let json = payload.json();
      let proto = match tag {
         Hook::Ready => json.get("user_settings_proto").and_then(|p| p.text()),
         Hook::Settings => {
            let settings = json.get("settings");
            let general = settings.as_ref().and_then(|s| s.get("type")).and_then(|t| t.integer()) == Some(1);
            settings.filter(|_| general).and_then(|s| s.get("proto")?.text())
         },
         _ => None,
      };
      if let Some(found) = proto.and_then(|p| logic::folders(&p)) {
         // The folder list only arrives here, after the first draw, so draw
         // again with it: this is what turns a saved picture on once its
         // folder is live.
         STATE.with_borrow_mut(|state| {
            state.folders = found;
            draw(state, &Options::load());
         });
      }
   }

   fn menu_action_visible(_tag: Hook, target: MenuTarget, server: u64) -> bool {
      target == MenuTarget::Guild && STATE.with_borrow(|state| state.folders.contains_key(&server))
   }

   fn menu_children(_tag: Hook, _target: MenuTarget, _id: u64) -> Vec<Choice> {
      Vec::new()
   }

   async fn menu_action(_tag: Hook, _child: Option<u32>, target: MenuTarget, server: u64) {
      if target != MenuTarget::Guild {
         return;
      }
      STATE.with_borrow_mut(|state| {
         let Some(folder) = state.folders.get(&server).copied() else {
            toast("Custom Folder Icons: this server is not in a folder");
            return;
         };
         state.open = None;
         match open_box(folder, state.saved.get(&folder)) {
            Ok(open) => state.open = Some(open),
            Err(err) => toast(&format!("Custom Folder Icons: no box here ({})", err.name())),
         }
      });
   }

   async fn ui_event(tag: Hook, event: UiEvent, _place: Place) {
      match (tag, event) {
         (Hook::Url, UiEvent::Input(text)) => STATE.with_borrow_mut(|state| {
            if let Some(open) = state.open.as_mut() {
               let _ = open.save.update(&button("Save", ButtonStyle::Primary, logic::web_url(&text).is_none()));
               open.url = text;
            }
         }),
         (Hook::Url, UiEvent::Submit(text)) => {
            STATE.with_borrow_mut(|state| {
               if let Some(open) = state.open.as_mut() {
                  open.url = text;
               }
            });
            save();
         },
         (Hook::Size, UiEvent::Input(value)) => STATE.with_borrow_mut(|state| {
            let Some(open) = state.open.as_mut() else { return };
            let Ok(value) = value.trim().parse::<f32>() else { return };
            open.size = logic::clamp_size(value.round().max(0.0) as u32);
            let _ = open.size_at.update(&line(&format!("Size {}%", open.size), TextStyle::Label));
         }),
         (Hook::Save, UiEvent::Press) => save(),
         (Hook::Unset, UiEvent::Press) => unset(),
         (Hook::Cancel, UiEvent::Press) | (Hook::Dialog, UiEvent::Dismissed) => STATE.with_borrow_mut(|state| state.open = None),
         _ => {},
      }
   }
}
