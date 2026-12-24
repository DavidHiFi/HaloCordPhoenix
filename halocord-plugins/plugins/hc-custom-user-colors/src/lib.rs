mod logic;

use std::{
   cell::RefCell,
   collections::BTreeMap,
};

use exports::sunbird::plugin::ui_handler::Event as UiEvent;
use logic::Shape;
use sunbird::plugin::{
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
      Decorator,
      Dialog,
      DialogSize,
      Glyph,
      GlyphArt,
      Input,
      InputStyle,
      MenuAction,
      MenuTarget,
      Mounted,
      Node,
      Piece,
      Rendered,
      Space,
      Stack,
      Text,
      TextStyle,
      UiError,
      add_menu_action,
      current_place,
      decorate,
      open_dialog,
      toast,
   },
};
use sunbird_sdk::Decoration;

const KEY: &str = "colors";

/// The brush on the menu row, from Equicord's CustomUserColors.
const BRUSH_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="currentColor" d="m9.17 12.67 2.16 2.16a1 1 0 0 0 .99.25l2.57-.75A3 3 0 0 0 16.6 13l4.91-8.05a1.8 1.8 0 0 0-2.47-2.47L11 7.39a3 3 0 0 0-1.32 1.72l-.75 2.57a1 1 0 0 0 .25.99ZM8.03 13.14c.27.07.51.23.7.43l1.7 1.7c.2.19.36.43.43.7A4 4 0 0 1 7 21H2a1 1 0 1 1 0-2c.68 0 1.13-.77 1.04-1.44a4 4 0 0 1 5-4.42Z"/></svg>"#;

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum ShapeChoice {
   #[choice(value = "dot", label = "Dot")]
   Dot,
   #[choice(value = "square", label = "Square")]
   Square,
   #[choice(value = "bar", label = "Bar")]
   Bar,
   #[choice(value = "name", label = "Colour the name")]
   Name,
}

impl ShapeChoice {
   /// What is drawn after a name where the name itself takes no colour: the member and DM lists.
   fn shape(self) -> Shape {
      match self {
         Self::Dot | Self::Name => Shape::Dot,
         Self::Square => Shape::Square,
         Self::Bar => Shape::Bar,
      }
   }
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "dmList",
      title = "In the member and DM lists",
      description = "Draw the colour after names in the member list and your DM list",
      default = true
   )]
   lists:   bool,
   #[setting(
      key = "inChat",
      title = "In chat",
      description = "Colour names above messages, or draw the shape after them",
      default = true
   )]
   chat:    bool,
   #[setting(
      key = "colorInServers",
      title = "Inside servers",
      description = "Draw the colour in servers too. Off keeps it to DMs and group chats",
      default = true
   )]
   servers: bool,
   #[setting(
      key = "shape",
      title = "Shape",
      description = "What marks the person. Colour the name colours their name above messages, and draws a dot in the lists",
      default = ShapeChoice::Name
   )]
   shape:   ShapeChoice,
   #[setting(
      key = "presets",
      title = "Quick colours",
      description = "Hex colours offered on the menu, split by commas. Up to 10",
      default = "#f38ba8, #fab387, #f9e2af, #a6e3a1, #89dceb, #89b4fa, #cba6f7, #f5c2e7, #cdd6f4"
   )]
   presets: String,
   #[setting(
      key = "label",
      title = "Menu row label",
      description = "The text of the row on a person's right-click menu",
      default = "Set Color"
   )]
   label:   String,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Row,
   DrawList,
   DrawChat,
   Dialog,
   Hex,
   Save,
   Cancel,
}

/// The open "pick a colour" box.
struct Open {
   _dialog: Mounted,
   user:    u64,
   typed:   String,
   preview: Node,
   save:    Node,
}

#[derive(Default)]
struct State {
   colors:  BTreeMap<u64, u32>,
   presets: Vec<u32>,
   row:     Option<Action>,
   list:    Option<Decorator>,
   chat:    Option<Decorator>,
   open:    Option<Open>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

impl State {
   fn redraw(&self, user: Option<u64>) {
      for decorator in [&self.list, &self.chat].into_iter().flatten() {
         decorator.invalidate(user);
      }
   }

   fn store(&self) {
      if let Err(err) = storage::set(KEY, &logic::encode(&self.colors)) {
         toast(&format!("Custom User Colors: could not save ({})", err.name()));
      }
   }

   fn set(&mut self, user: u64, rgb: Option<u32>) {
      match rgb {
         Some(rgb) => {
            if !logic::put(&mut self.colors, user, rgb) {
               toast(&format!("Custom User Colors: {} people already have a colour", logic::MOST_PEOPLE));
               return;
            }
         },
         None => {
            if self.colors.remove(&user).is_none() {
               return;
            }
         },
      }
      self.store();
      self.redraw(Some(user));
   }

   /// The menu's children: each preset, then the picker and Remove.
   fn children(&self, current: Option<u32>) -> Vec<Choice> {
      let mut rows: Vec<Choice> = self
         .presets
         .iter()
         .map(|&rgb| Choice {
            label:  if current == Some(rgb) { format!("{} (now)", logic::hex(rgb)) } else { logic::hex(rgb) },
            icon:   Some(Icon::Svg(logic::swatch_svg(rgb))),
            danger: false,
         })
         .collect();
      let other = match current {
         Some(rgb) if !self.presets.contains(&rgb) => format!("Pick a colour… ({} now)", logic::hex(rgb)),
         _ => "Pick a colour…".to_owned(),
      };
      rows.push(Choice { label: other, icon: None, danger: false });
      rows.push(Choice { label: "Remove colour".to_owned(), icon: None, danger: true });
      rows
   }
}

fn load_colors() -> BTreeMap<u64, u32> {
   let Some(json) = storage::get(KEY).and_then(|text| Value::parse(&text)) else {
      return BTreeMap::new();
   };
   json
      .entries()
      .into_iter()
      .filter_map(|(id, rgb)| Some((id.parse().ok()?, logic::parse_hex(&rgb.text()?)?)))
      .take(logic::MOST_PEOPLE)
      .collect()
}

fn place_row(options: &Options) {
   STATE.with_borrow_mut(|state| {
      state.row = None;
      state.presets = logic::presets(&options.presets);
      let row = MenuAction {
         row:         Choice {
            label:  options.label.clone(),
            icon:   Some(Icon::Svg(BRUSH_SVG.to_owned())),
            danger: false,
         },
         priority:    0,
         conditional: false,
         children:    state.children(None),
      };
      match add_menu_action(Hook::Row.into(), MenuTarget::User, &row) {
         Ok(placed) => state.row = Some(placed),
         Err(err) => toast(&format!("Custom User Colors: no menu row here ({})", err.name())),
      }
   });
}

fn place_decorators(options: &Options) -> Result<(), String> {
   let list = if options.lists {
      Some(decorate(Hook::DrawList.into(), Decoration::MemberName.name(), 0).map_err(|err| format!("member-name: {}", err.name()))?)
   } else {
      None
   };
   let chat = if options.chat {
      Some(decorate(Hook::DrawChat.into(), Decoration::AuthorName.name(), 0).map_err(|err| format!("author-name: {}", err.name()))?)
   } else {
      None
   };
   STATE.with_borrow_mut(|state| {
      state.list = list;
      state.chat = chat;
   });
   Ok(())
}

fn line(value: &str, style: TextStyle, color: Option<u32>) -> Component {
   Component::Text(Text { value: value.to_owned(), style, color })
}

fn button(label: &str, style: ButtonStyle, disabled: bool) -> Component {
   Component::Button(Button { label: label.to_owned(), icon: None, style, active: false, disabled })
}

fn preview(typed: &str) -> Component {
   match logic::parse_hex(typed) {
      Some(rgb) => line(&format!("Their name will show in {}", logic::hex(rgb)), TextStyle::Body, Some(rgb)),
      None => line("Type a hex colour like #ff8800 or #f80", TextStyle::Muted, None),
   }
}

fn open_box(user: u64, current: Option<u32>) -> Result<Open, UiError> {
   let typed = current.map(logic::hex).unwrap_or_default();
   let column = Component::Column(Stack { gap: Space::Md, align: Align::Stretch, wrap: false });
   let root = Node::create(Hook::Dialog.into(), &column)?;
   root.insert(&Node::create(Hook::Dialog.into(), &line("Hex colour", TextStyle::Label, None))?, None);
   let input = Input { initial: typed.clone(), placeholder: "#ff8800".to_owned(), style: InputStyle::Plain, multiline: false };
   root.insert(&Node::create(Hook::Hex.into(), &Component::Input(input))?, None);
   let preview_at = Node::create(Hook::Dialog.into(), &preview(&typed))?;
   root.insert(&preview_at, None);
   let footer = Node::create(Hook::Dialog.into(), &Component::Row(Stack { gap: Space::Sm, align: Align::End, wrap: false }))?;
   footer.insert(&Node::create(Hook::Cancel.into(), &button("Cancel", ButtonStyle::Secondary, false))?, None);
   let save = Node::create(Hook::Save.into(), &button("Save", ButtonStyle::Primary, logic::parse_hex(&typed).is_none()))?;
   footer.insert(&save, None);
   let dialog = Dialog { title: "Set Color".to_owned(), subtitle: Some("Only you see this colour".to_owned()), size: DialogSize::Small };
   let dialog = open_dialog(&dialog, &root, Some(&footer))?;
   Ok(Open { _dialog: dialog, user, typed, preview: preview_at, save })
}

fn save() {
   STATE.with_borrow_mut(|state| {
      let Some(open) = state.open.take() else {
         return;
      };
      match logic::parse_hex(&open.typed) {
         Some(rgb) => state.set(open.user, Some(rgb)),
         None => {
            toast("Custom User Colors: that is not a hex colour");
            state.open = Some(open);
         },
      }
   });
}

struct CustomUserColors;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [],
   description: "Gives anyone a colour of your choice from their right-click menu: their name above messages takes it, and the lists mark it after their name. Only you see it",
   version: "0.1.2",
   author: "HaloCord (from Equicord's CustomUserColors)",
   tags: Hook,
)]
impl Plugin for CustomUserColors {
   async fn init() -> Result<(), String> {
      let options = Options::load();
      STATE.with_borrow_mut(|state| state.colors = load_colors());
      place_decorators(&options)?;
      place_row(&options);
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      match key {
         OptionsKey::Lists | OptionsKey::Chat => {
            if let Err(err) = place_decorators(&settings) {
               toast(&format!("Custom User Colors: {err}"));
            }
         },
         OptionsKey::Presets | OptionsKey::Label => place_row(&settings),
         OptionsKey::Servers | OptionsKey::Shape => STATE.with_borrow(|state| state.redraw(None)),
      }
   }

   async fn place_changed(_place: Place) {
      // Decorations are kept per person, so ones that hang on the chat being a DM are asked again.
      if !Options::load().servers {
         STATE.with_borrow(|state| state.redraw(None));
      }
   }

   fn render(tag: Hook, user: u64) -> Option<Rendered> {
      let rgb = STATE.with_borrow(|state| state.colors.get(&user).copied())?;
      let options = Options::load();
      if !options.servers && current_place().guild.is_some() {
         return None;
      }
      let color = logic::argb(rgb);
      if tag == Hook::DrawChat && options.shape == ShapeChoice::Name {
         // Sunbird colours the name with an author-name tint; nothing is drawn after it.
         return Some(Rendered { pieces: Vec::new(), tint: Some(color) });
      }
      let art = GlyphArt::Svg(logic::shape_svg(options.shape.shape()).to_owned());
      let icon = Glyph { art, color: Some(color), uri: None };
      Some(Rendered { pieces: vec![Piece { text: String::new(), color: Some(color), icons: vec![icon] }], tint: None })
   }

   fn menu_children(_tag: Hook, target: MenuTarget, user: u64) -> Vec<Choice> {
      if target != MenuTarget::User {
         return Vec::new();
      }
      STATE.with_borrow(|state| state.children(state.colors.get(&user).copied()))
   }

   async fn menu_action(_tag: Hook, child: Option<u32>, target: MenuTarget, user: u64) {
      if target != MenuTarget::User {
         return;
      }
      STATE.with_borrow_mut(|state| {
         let presets = state.presets.len();
         let current = state.colors.get(&user).copied();
         match child.map(|at| at as usize) {
            Some(at) if at < presets => state.set(user, Some(state.presets[at])),
            Some(at) if at == presets + 1 => state.set(user, None),
            _ => {
               state.open = None;
               match open_box(user, current) {
                  Ok(open) => state.open = Some(open),
                  Err(err) => toast(&format!("Custom User Colors: no box here ({})", err.name())),
               }
            },
         }
      });
   }

   async fn ui_event(tag: Hook, event: UiEvent, _place: Place) {
      match (tag, event) {
         (Hook::Hex, UiEvent::Input(text)) => STATE.with_borrow_mut(|state| {
            if let Some(open) = state.open.as_mut() {
               let _ = open.preview.update(&preview(&text));
               let _ = open.save.update(&button("Save", ButtonStyle::Primary, logic::parse_hex(&text).is_none()));
               open.typed = text;
            }
         }),
         (Hook::Hex, UiEvent::Submit(text)) => {
            STATE.with_borrow_mut(|state| {
               if let Some(open) = state.open.as_mut() {
                  open.typed = text;
               }
            });
            save();
         },
         (Hook::Save, UiEvent::Press) => save(),
         (Hook::Cancel, UiEvent::Press) | (Hook::Dialog, UiEvent::Dismissed) => STATE.with_borrow_mut(|state| state.open = None),
         _ => {},
      }
   }
}
