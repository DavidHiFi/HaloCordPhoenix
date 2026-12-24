//! The Go Live shortcut edits the same two settings as the Stream Settings page.

use std::cell::{Cell, RefCell};

use crate::sunbird::plugin::{
   host::current_user,
   log::{Level, write},
   native::call,
   settings::{self, Value},
   types::Icon,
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
      TextStyle,
      Toggle,
      UiError,
      mount,
      open_dialog,
      toast,
   },
};
use sunbird_sdk::Slot;

use crate::{
   button, library, line, Hook, Options, UiEvent,
   logic::{OwnStream, PreviewDraft, PreviewEdit},
};

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Control {
   Root,
   Path,
   Toggle,
   Save,
   Cancel,
}

const DIALOG_TAG: u32 = 1 << 31;
const CONTROL_BITS: u32 = 3;
const MAX_DIALOG_ID: u32 = (DIALOG_TAG - 1) >> CONTROL_BITS;

impl Control {
   fn tag(self, id: u32) -> u32 {
      DIALOG_TAG | (id << CONTROL_BITS) | u32::from(self)
   }
}

/// The SDK delivers queued events by tag, so each opening gets its own range of tags.
pub(super) struct DialogEvent {
   id: u32,
   control: Control,
}

impl TryFrom<u32> for DialogEvent {
   type Error = u32;

   fn try_from(raw: u32) -> Result<Self, Self::Error> {
      if raw & DIALOG_TAG == 0 {
         return Err(raw);
      }
      let id = (raw & !DIALOG_TAG) >> CONTROL_BITS;
      let control = Control::try_from(raw & ((1 << CONTROL_BITS) - 1)).map_err(|_| raw)?;
      Ok(Self { id, control })
   }
}

struct Editor {
   _mount: Mounted,
   edit: PreviewEdit,
   toggle: Node,
   status: Node,
}

#[derive(Default)]
struct Preview {
   stream: OwnStream,
   shortcut: Option<(Mounted, Node)>,
   editor: Option<Editor>,
}

thread_local! {
   static PREVIEW: RefCell<Preview> = RefCell::new(Preview::default());
   static NEXT_DIALOG_ID: Cell<u32> = const { Cell::new(1) };
}

fn mount_shortcut() -> Result<(Mounted, Node), UiError> {
   let node = Node::create(Hook::PreviewShortcut.into(), &Component::Button(Button {
      label: "Custom Stream Preview".to_owned(),
      icon: Some(Icon::Mana("Images".to_owned())),
      style: ButtonStyle::Icon,
      active: false,
      disabled: false,
   }))?;
   Ok((mount(Slot::AccountActions.name(), &node)?, node))
}

pub(super) fn created(key: &str) {
   let changed = PREVIEW.with_borrow_mut(|preview| {
      let changed = preview.stream.create(current_user(), key);
      if changed {
         preview.editor = None;
      }
      changed
   });
   if changed {
      show_button(Options::load().show_preview_button);
   }
}

pub(super) fn show_button(show: bool) {
   PREVIEW.with_borrow_mut(|preview| {
      if !show || !preview.stream.active(current_user()) {
         preview.shortcut = None;
         preview.editor = None;
         return;
      }
      if preview.shortcut.is_none() {
         match mount_shortcut() {
            Ok(shortcut) => preview.shortcut = Some(shortcut),
            Err(err) => write(Level::Warn, &format!("stream: no preview shortcut ({})", err.name())),
         }
      }
   });
}

pub(super) fn deleted(key: &str) {
   PREVIEW.with_borrow_mut(|preview| {
      if preview.stream.delete(key) {
         preview.editor = None;
         preview.shortcut = None;
      }
   });
}

pub(super) fn voice_changed(channel: Option<u64>, streaming: Option<bool>) {
   PREVIEW.with_borrow_mut(|preview| {
      if preview.stream.voice_changed(channel, streaming) {
         preview.editor = None;
         preview.shortcut = None;
      }
   });
}

pub(super) fn reset() {
   PREVIEW.with_borrow_mut(|preview| {
      preview.stream.clear();
      preview.editor = None;
      preview.shortcut = None;
   });
}

fn current_settings() -> PreviewDraft {
   let options = Options::load();
   PreviewDraft { path: options.preview_path, enabled: options.custom_preview }
}

fn toggle(on: bool) -> Component {
   Component::Toggle(Toggle { label: "Use custom stream preview".to_owned(), on })
}

fn open_editor(id: u32) -> Result<Editor, UiError> {
   let settings = current_settings();
   let layout = |align| Stack { gap: Space::Sm, align, wrap: false };
   let root = Node::create(Control::Root.tag(id), &Component::Column(layout(Align::Stretch)))?;
   let field_label = Node::create(
      Control::Root.tag(id), &line("Preview picture path", TextStyle::Label),
   )?;
   let field = Node::create(Control::Path.tag(id), &Component::Input(Input {
      initial: settings.path.clone(),
      placeholder: "~/Pictures/preview.jpg".to_owned(),
      style: InputStyle::Plain,
      multiline: false,
   }))?;
   let toggle = Node::create(Control::Toggle.tag(id), &toggle(settings.enabled))?;
   let status = Node::create(Control::Root.tag(id), &line("", TextStyle::Muted))?;
   for node in [&field_label, &field, &toggle, &status] {
      root.insert(node, None);
   }

   let footer = Node::create(Control::Root.tag(id), &Component::Row(layout(Align::End)))?;
   footer.insert(
      &Node::create(Control::Cancel.tag(id), &button("Cancel", ButtonStyle::Secondary))?,
      None,
   );
   footer.insert(
      &Node::create(Control::Save.tag(id), &button("Save", ButtonStyle::Primary))?,
      None,
   );
   let mount = open_dialog(
      &Dialog { title: "Custom Stream Preview".to_owned(), subtitle: None, size: DialogSize::Small },
      &root,
      Some(&footer),
   )?;
   Ok(Editor { _mount: mount, edit: PreviewEdit::new(id, settings), toggle, status })
}

pub(super) fn open() {
   PREVIEW.with_borrow_mut(|preview| {
      if preview.shortcut.is_none() || !preview.stream.active(current_user()) || preview.editor.is_some() {
         return;
      }
      let id = NEXT_DIALOG_ID.get();
      if id > MAX_DIALOG_ID {
         toast("Could not open Custom Stream Preview.");
         return;
      }
      NEXT_DIALOG_ID.set(id + 1);
      match open_editor(id) {
         Ok(editor) => preview.editor = Some(editor),
         Err(err) => toast(&format!("Could not open Custom Stream Preview ({})", err.name())),
      }
   });
}

fn status(editor: &Editor, message: &str) {
   let _ = editor.status.update(&line(message, TextStyle::Muted));
}

fn write_settings(before: &PreviewDraft, draft: &PreviewDraft) -> Result<(), &'static str> {
   let path = draft.path.trim();
   let path_changed = path != before.path.trim();
   if path_changed && !settings::set("previewPath", &Value::Text(path.to_owned())) {
      return Err("Could not save the picture path.");
   }
   if draft.enabled != before.enabled
      && !settings::set("customPreview", &Value::Switch(draft.enabled))
   {
      if path_changed
         && !settings::set("previewPath", &Value::Text(before.path.clone()))
      {
         return Err("Could not restore the previous picture path. Check Stream Settings.");
      }
      return Err("Could not save the preview switch.");
   }
   Ok(())
}

async fn save(id: u32) {
   let pending = PREVIEW.with_borrow_mut(|preview| {
      if !preview.stream.active(current_user()) {
         return None;
      }
      let editor = preview.editor.as_mut().filter(|editor| editor.edit.id == id)?;
      let draft = editor.edit.begin_save()?;
      status(editor, "Checking picture…");
      Some((editor.edit.original.clone(), draft))
   });
   let Some((original, draft)) = pending else {
      return;
   };
   let check = if draft == original {
      Ok(None)
   } else {
      match draft.picture_to_check(&original) {
         Ok(Some(path)) => library()
            .await
            .map(|library| Some((library, path)))
            .ok_or("Could not open the picture reader. Try again."),
         Ok(None) => Ok(None),
         Err(message) => Err(message),
      }
   };
   PREVIEW.with_borrow_mut(|preview| {
      if !preview.stream.active(current_user()) {
         return;
      }
      let Some(editor) = preview.editor.as_mut().filter(|editor| editor.edit.id == id) else {
         return;
      };
      if !editor.edit.finish_save(id, &draft) {
         return;
      }
      let result = check.and_then(|check| {
         if let Some((library, path)) = check
            && !matches!(
               call(library, "hc_stream_preview_check", path.as_bytes()),
               Ok(Some(answer)) if answer.starts_with(b"ok: "),
            )
         {
            return Err("Could not read that picture. Check the file path and format.");
         }
         if current_settings() != original {
            return Err("Stream Settings changed. Cancel and reopen this dialog.");
         }
         write_settings(&original, &draft)
      });
      match result {
         Ok(()) => preview.editor = None,
         Err(message) => status(editor, message),
      }
   });
}

pub(super) async fn ui_event(tag: DialogEvent, event: UiEvent) {
   if matches!((&tag.control, &event), (Control::Save, UiEvent::Press)) {
      save(tag.id).await;
      return;
   }
   PREVIEW.with_borrow_mut(|preview| {
      if !preview.stream.active(current_user()) {
         return;
      }
      let Some(editor) = preview.editor.as_mut().filter(|editor| editor.edit.id == tag.id) else {
         return;
      };
      match (tag.control, event) {
         (Control::Path, UiEvent::Input(path)) => {
            editor.edit.draft.path = path;
            status(editor, "");
         },
         (Control::Toggle, UiEvent::Toggled(on)) => {
            editor.edit.draft.enabled = on;
            let _ = editor.toggle.update(&toggle(on));
            status(editor, "");
         },
         (Control::Cancel, UiEvent::Press) | (Control::Root, UiEvent::Dismissed) => {
            preview.editor = None;
         },
         _ => {},
      }
   });
}
