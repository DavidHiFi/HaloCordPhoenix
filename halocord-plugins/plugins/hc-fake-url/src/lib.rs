mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler;
use sunbird::plugin::{
   commands::{
      Argument,
      Command,
      Outcome,
      Parameter,
      ParameterKind,
      Value as CommandValue,
      declare,
   },
   host::now,
   log::{
      Level,
      write,
   },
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
      Input,
      InputStyle,
      Mounted,
      Node,
      Space,
      Stack,
      Text,
      TextStyle,
      Toggle,
      UiError,
      insert_composer,
      mount,
      open_dialog,
      toast,
   },
};
use sunbird_sdk::Slot;

const CHAT_BUTTON: u32 = 1;
const DIALOG: u32 = 2;
const SHOWN: u32 = 3;
const REAL: u32 = 4;
const HIDE: u32 = 5;
const INSERT: u32 = 6;
const PREVIEW: u32 = 7;

const ICON: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="currentColor" d="M3.9 12c0-1.71 1.39-3.1 3.1-3.1h4V7H7c-2.76 0-5 2.24-5 5s2.24 5 5 5h4v-1.9H7c-1.71 0-3.1-1.39-3.1-3.1zM8 13h8v-2H8v2zm9-6h-4v1.9h4c1.71 0 3.1 1.39 3.1 3.1s-1.39 3.1-3.1 3.1h-4V17h4c2.76 0 5-2.24 5-5s-2.24-5-5-5z"/></svg>"#;
const EMPTY_PREVIEW: &str = "Enter display text and a destination URL above to preview the masked link.";

/// The Insert Fake URL dialog while it is open: what is typed, and the nodes that follow it.
struct Form {
   shown:   String,
   real:    String,
   hide:    bool,
   /// Fixed while the dialog is open so the preview shows the exact text Insert puts in.
   seed:    u64,
   preview: Node,
   insert:  Node,
   _dialog: Mounted,
}

impl Form {
   fn markdown(&self) -> Option<String> {
      logic::masked(&self.shown, &self.real, self.hide, self.seed)
   }

   fn redraw(&self) {
      let markdown = self.markdown();
      let _ = self.preview.update(&preview(markdown.as_deref()));
      let _ = self.insert.update(&insert_button(markdown.is_some()));
   }
}

#[derive(Default)]
struct State {
   _command: Option<Command>,
   _button:  Option<(Node, Mounted)>,
   form:     Option<Form>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn parameter(name: &str, description: &str, kind: ParameterKind, required: bool) -> Parameter {
   Parameter {
      name: name.to_owned(),
      description: description.to_owned(),
      kind,
      required,
   }
}

fn preview(markdown: Option<&str>) -> Component {
   Component::Text(Text {
      value: markdown.unwrap_or(EMPTY_PREVIEW).to_owned(),
      style: if markdown.is_some() { TextStyle::Code } else { TextStyle::Muted },
      color: None,
   })
}

fn insert_button(ready: bool) -> Component {
   Component::Button(Button { label: "Insert".to_owned(), icon: None, style: ButtonStyle::Primary, active: false, disabled: !ready })
}

fn heading(text: &str) -> Result<Node, UiError> {
   Node::create(DIALOG, &Component::Text(Text { value: text.to_owned(), style: TextStyle::Label, color: None }))
}

fn input(tag: u32, placeholder: &str) -> Result<Node, UiError> {
   Node::create(
      tag,
      &Component::Input(Input { initial: String::new(), placeholder: placeholder.to_owned(), style: InputStyle::Plain, multiline: false }),
   )
}

fn open_form() {
   if STATE.with_borrow(|state| state.form.is_some()) {
      return;
   }
   let built = (|| -> Result<Form, UiError> {
      let root = Node::create(DIALOG, &Component::Column(Stack { gap: Space::Sm, align: Align::Stretch, wrap: false }))?;
      root.insert(&heading("Display Text / Masked URL")?, None);
      root.insert(&input(SHOWN, "e.g. https://discord.com or Click Here")?, None);
      root.insert(&heading("Destination URL")?, None);
      root.insert(&input(REAL, "e.g. https://example.com")?, None);
      root.insert(&Node::create(HIDE, &Component::Toggle(Toggle { label: "Hide Embed".to_owned(), on: false }))?, None);
      root.insert(&heading("Preview")?, None);
      let preview_node = Node::create(PREVIEW, &preview(None))?;
      root.insert(&preview_node, None);
      let footer = Node::create(DIALOG, &Component::Row(Stack { gap: Space::Sm, align: Align::End, wrap: false }))?;
      let insert = Node::create(INSERT, &insert_button(false))?;
      footer.insert(&insert, None);
      let dialog = Dialog { title: "Insert Fake URL".to_owned(), subtitle: None, size: DialogSize::Small };
      let mounted = open_dialog(&dialog, &root, Some(&footer))?;
      Ok(Form {
         shown: String::new(),
         real: String::new(),
         hide: false,
         seed: now(),
         preview: preview_node,
         insert,
         _dialog: mounted,
      })
   })();
   match built {
      Ok(form) => STATE.with_borrow_mut(|state| state.form = Some(form)),
      Err(err) => toast(&format!("Fake URL: could not open ({})", err.name())),
   }
}

/// Puts the masked link and a space into the message box and closes the dialog, as the original's Insert did.
fn insert() {
   let markdown = STATE.with_borrow(|state| state.form.as_ref().and_then(Form::markdown));
   let Some(markdown) = markdown else { return };
   if let Err(err) = insert_composer(&format!("{markdown} ")) {
      toast(&format!("Fake URL: could not insert ({})", err.name()));
      return;
   }
   STATE.with_borrow_mut(|state| state.form = None);
}

fn edit(change: impl FnOnce(&mut Form)) {
   STATE.with_borrow_mut(|state| {
      if let Some(form) = state.form.as_mut() {
         change(form);
         form.redraw();
      }
   });
}

struct FakeUrl;

#[sunbird_sdk::plugin(
   platform: "desktop",
   enabled: false,
   warning: "Sends links whose text shows a different place than they open. Clicking one still shows the real link in Discord's leaving-Discord box",
   description: "Sends fake links that open a different website than they show",
   version: "0.2.0",
   author: "HaloCord (from TestCord's FakeUrl)",
)]
impl Plugin for FakeUrl {
   async fn init() -> Result<(), String> {
      let command = declare(0, "fakeurl", "Send a masked link that shows one link but opens another.", None, &[
         parameter("fake-link", "Link text shown in chat.", ParameterKind::Text, true),
         parameter("real-link", "Link actually opened on click.", ParameterKind::Text, true),
         parameter("hide-embed", "Suppress the link embed.", ParameterKind::Boolean, false),
      ])
      .map_err(|err| format!("/fakeurl: {err:?}"))?;
      let button = Node::create(
         CHAT_BUTTON,
         &Component::Button(Button {
            label:    "Insert Fake URL".to_owned(),
            icon:     Some(Icon::Svg(ICON.to_owned())),
            style:    ButtonStyle::Icon,
            active:   false,
            disabled: false,
         }),
      )
      .and_then(|node| mount(Slot::ComposerActions.name(), &node).map(|mounted| (node, mounted)));
      let button = match button {
         Ok(held) => Some(held),
         Err(err) => {
            write(Level::Info, &format!("hc-fake-url: no chat bar button: {}", err.name()));
            None
         },
      };
      STATE.with_borrow_mut(|state| {
         state._command = Some(command);
         state._button = button;
      });
      Ok(())
   }

   async fn command_with(_tag: u32, arguments: Vec<Argument>, _place: Place) -> Outcome {
      let (mut shown, mut real, mut hide) = (String::new(), String::new(), false);
      for argument in arguments {
         match (argument.name.as_str(), argument.value) {
            ("fake-link", CommandValue::Text(text)) => shown = text,
            ("real-link", CommandValue::Text(text)) => real = text,
            ("hide-embed", CommandValue::Boolean(on)) => hide = on,
            _ => {},
         }
      }
      logic::masked(&shown, &real, hide, now()).map_or(Outcome::None, Outcome::Send)
   }

   async fn ui_event(tag: u32, event: ui_handler::Event, _place: Place) {
      match (tag, event) {
         (CHAT_BUTTON, ui_handler::Event::Press) => open_form(),
         (SHOWN, ui_handler::Event::Input(text)) => edit(|form| form.shown = text),
         (REAL, ui_handler::Event::Input(text)) => edit(|form| form.real = text),
         (HIDE, ui_handler::Event::Toggled(on)) => edit(|form| form.hide = on),
         (SHOWN | REAL, ui_handler::Event::Submit(_)) | (INSERT, ui_handler::Event::Press) => insert(),
         (DIALOG, ui_handler::Event::Dismissed) => STATE.with_borrow_mut(|state| state.form = None),
         _ => {},
      }
   }
}
