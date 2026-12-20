//! Native Windows profile manager. Nothing on the frame path reads the disk
//! or enumerates processes. A worker replaces only the page that sent it.
use std::{
   ops::Range,
   sync::{
      Arc,
      atomic::{
         AtomicBool,
         Ordering,
      },
   },
};

use halocord_paths::second_client::{
   self,
   Client,
   ClientState,
   LocalPlan,
   ProfileKey,
};

use crate::{
   IconSpec,
   composer::buttons::Button,
   context_menu,
   icons,
   modal::{
      self,
      ModalButton,
      ModalSection,
      PageModalSpec,
   },
   title_bar,
};

// Reserved outside the sequential JS and Wasm button ID ranges.
const CLIENTS: u64 = 0x4843_434C_4945_4E54;
const PER_PAGE: usize = 6;
const PAGE_PICKER_CHOICES: usize = 8;
static BUSY: AtomicBool = AtomicBool::new(false);

static ADDING: AtomicBool = AtomicBool::new(false);
struct Pending(&'static AtomicBool);

impl Pending {
   fn take() -> Option<Self> {
      Self::claim(&BUSY)
   }
   fn claim(flag: &'static AtomicBool) -> Option<Self> {
      flag
         .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
         .ok()
         .map(|_| Self(flag))
   }
}
impl Drop for Pending {
   fn drop(&mut self) {
      self.0.store(false, Ordering::Release);
   }
}

pub(crate) fn install() {
   let owner = "halocord-clients".to_owned();
   title_bar::set(
      Button {
         id:         CLIENTS,
         tag:        0,
         disabled:   false,
         owner:      owner.clone(),
         label:      "Manage clients".to_owned(),
         tint:       None,
         background: None,
         icon:       icons::path(&IconSpec::Mana("Copy".into())),
         active:     false,
      },
      context_menu::map_icon(Some("copy")),
      owner,
   );
}

pub(crate) fn handle_button(id: u64) -> bool {
   if id != CLIENTS {
      return false;
   }
   show();
   true
}

fn button(label: &str, primary: bool, press: impl Fn() + Send + Sync + 'static) -> ModalButton {
   ModalButton {
      label: label.to_owned(),
      primary,
      danger: false,
      on_press: Arc::new(press),
   }
}

fn page(sections: Vec<ModalSection>) -> PageModalSpec {
   PageModalSpec {
      title: "Clients".into(),
      sections,
   }
}

fn text(message: &str) -> ModalSection {
   ModalSection::Text {
      title: None,
      text:  message.to_owned(),
   }
}

fn actions(title: Option<String>, buttons: Vec<ModalButton>) -> ModalSection {
   ModalSection::Buttons { title, buttons }
}

pub(super) fn show() {
   let Some(guard) = Pending::take() else {
      phoenix_ui_desktop::toast("HaloCord is still preparing a window.");
      return;
   };
   let id = modal::open_page(page(vec![text("Checking windows…")]));
   start(id, 0, Task::Refresh, guard);
}

enum Task {
   Refresh,
   RefreshAfter(Resume),
   Open(Option<ProfileKey>),
   Show(ProfileKey),
   Switch(ProfileKey),
   Rename(ProfileKey, String),
   CopyPanel(ProfileKey),
   CopyMissing(ProfileKey),
   ReviewLocal(ProfileKey),
   CopyLocal(ProfileKey, Arc<LocalPlan>),
}

enum Outcome {
   Refresh,
   Select(u32),
   Layout(u32),
   Packages(u32, usize, usize),
   Reviewed(ProfileKey, Arc<LocalPlan>),
   Local(u32, usize),
}

impl Outcome {
   fn selected(&self) -> Option<u32> {
      match self {
         Self::Refresh => None,
         Self::Select(n) | Self::Layout(n) | Self::Packages(n, ..) | Self::Local(n, _) => Some(*n),
         Self::Reviewed(key, _) => Some(key.number()),
      }
   }

   fn receipt(self) -> Option<String> {
      match self {
         Self::Refresh | Self::Select(_) | Self::Reviewed(..) => None,
         Self::Local(n, count) => {
            Some(format!(
               "Copied {count} local {} to client {n}. Open it to check the controls.",
               if count == 1 { "plugin" } else { "plugins" }
            ))
         },
         Self::Layout(n) => {
            Some(format!(
               "Client {n} has the main window’s panel layout. Open it to see the changes."
            ))
         },
         Self::Packages(n, 0, 0) => {
            Some(format!(
               "No missing catalog plugins or bundled themes found for client {n}. Use Review \
                local for your own builds."
            ))
         },
         Self::Packages(n, plugins, themes) => {
            Some(format!(
               "Added {plugins} {} and {themes} {} to client {n}. Open it to see the changes.",
               if plugins == 1 { "plugin" } else { "plugins" },
               if themes == 1 { "theme" } else { "themes" },
            ))
         },
      }
   }
}

impl Task {
   const fn target(&self) -> Option<ProfileKey> {
      match self {
         Self::Refresh | Self::RefreshAfter(_) | Self::Open(None) => None,
         Self::Open(Some(key))
         | Self::Show(key)
         | Self::Switch(key)
         | Self::Rename(key, _)
         | Self::CopyPanel(key)
         | Self::CopyMissing(key)
         | Self::ReviewLocal(key)
         | Self::CopyLocal(key, _) => Some(*key),
      }
   }

   const fn progress(&self) -> &'static str {
      match self {
         Self::Refresh | Self::RefreshAfter(_) => "Checking windows…",
         Self::Open(None) => "Preparing a new profile with your plugins and theme…",
         Self::Open(Some(_)) => "Opening this client…",
         Self::Show(_) => "Showing the open window…",
         Self::Switch(_) => "Switching windows…",
         Self::Rename(..) => "Saving the name…",
         Self::CopyPanel(_) => "Copying the main window’s panel layout…",
         Self::CopyMissing(_) => "Adding missing plugins and themes…",
         Self::ReviewLocal(_) => "Checking local plugins…",
         Self::CopyLocal(..) => "Checking your selection and copying local plugins…",
      }
   }

   fn execute(&self, reserved: &mut Option<ProfileKey>) -> Result<Outcome, &'static str> {
      // An old page must not create a new folder or change a different login.
      let _profile = self
         .target()
         .filter(|key| key.number() > 1)
         .map(ProfileKey::hold)
         .transpose()?;
      if matches!(
         self,
         Self::Open(_)
            | Self::CopyPanel(_)
            | Self::CopyMissing(_)
            | Self::ReviewLocal(_)
            | Self::CopyLocal(..)
      ) && !phoenix_runtime::flush_settings()
      {
         return Err("HaloCord is still saving your settings. Try again in a moment.");
      }
      match self {
         Self::Refresh => Ok(Outcome::Refresh),
         Self::RefreshAfter(previous) => {
            Ok(previous.focus.map_or(Outcome::Refresh, Outcome::Select))
         },
         Self::Open(n) => {
            second_client::open_tracked(n.map(ProfileKey::number), false, reserved)
               .map(Outcome::Select)
         },
         Self::Show(n) => {
            second_client::show_profile(n.number()).map(|()| Outcome::Select(n.number()))
         },
         Self::Switch(n) => {
            second_client::switch_profile(n.number()).map(|()| Outcome::Select(n.number()))
         },
         Self::Rename(n, label) => {
            second_client::rename(n.number(), label).map(|()| Outcome::Select(n.number()))
         },
         Self::CopyPanel(key) => {
            second_client::copy_panel(key.number()).map(|()| Outcome::Layout(key.number()))
         },
         Self::CopyMissing(key) => {
            second_client::copy_missing(key.number())
               .map(|(plugins, themes)| Outcome::Packages(key.number(), plugins, themes))
         },
         Self::ReviewLocal(n) => {
            second_client::review_local(n.number(), phoenix_runtime::wasm::local_plugin_default)
               .map(|plan| Outcome::Reviewed(*n, Arc::new(plan)))
         },
         Self::CopyLocal(key, plan) => {
            if key.number() != plan.number() {
               return Err("Choose the client again to review these plugins.");
            }
            second_client::copy_local(plan, phoenix_runtime::wasm::local_plugin_default)
               .map(|count| Outcome::Local(plan.number(), count))
         },
      }
   }
}

// Preserve the user's outcome if a profile scan fails afterwards. Refresh
// repeats only the scan. A failed operation is never replayed implicitly.
#[derive(Clone, Default)]
struct Resume {
   focus:   Option<u32>,
   error:   Option<&'static str>,
   retry:   Option<ProfileKey>,
   draft:   Option<(ProfileKey, String)>,
   receipt: Option<String>,
}

impl Resume {
   fn from_task(
      task: &Task,
      outcome: Result<Outcome, &'static str>,
      reserved: Option<ProfileKey>,
   ) -> Self {
      if let Task::RefreshAfter(previous) = task {
         return previous.clone();
      }
      let target = task.target();
      let error = outcome.as_ref().err().copied();
      let focus = outcome
         .as_ref()
         .ok()
         .and_then(Outcome::selected)
         .or_else(|| reserved.or(target).map(ProfileKey::number));
      Self {
         focus,
         error,
         retry: reserved.filter(|key| {
            error.is_some()
               && matches!(task, Task::Open(_))
               && target.is_none_or(|original| original == *key)
         }),
         draft: match task {
            Task::Rename(key, label) if error.is_some() => Some((*key, label.clone())),
            _ => None,
         },
         receipt: outcome.ok().and_then(Outcome::receipt),
      }
   }

   fn retry_key(&self, rows: &[Client]) -> Option<ProfileKey> {
      self.retry.filter(|key| {
         rows
            .iter()
            .any(|row| row.key() == *key && !row.current && row.state == ClientState::Closed)
      })
   }

   fn waiting(&self, rows: &[Client]) -> Option<&'static str> {
      let key = self.draft.as_ref().map(|(key, _)| *key).or(self.retry)?;
      match rows
         .iter()
         .find(|row| row.key() == key)
         .map(|row| row.state)
      {
         None | Some(ClientState::Unavailable) => {
            Some("Can't confirm this profile yet. Refresh to check again.")
         },
         Some(ClientState::Starting) => {
            Some("This profile is still starting. Refresh to check again.")
         },
         _ => None,
      }
   }

   fn render(self, id: u64, requested: usize, rows: Vec<Client>) -> PageModalSpec {
      let index = page_for(&rows, self.focus, requested);
      if let Some(reason) = self.waiting(&rows) {
         return retry(id, index, self, reason);
      }
      if let (Some((key, label)), Some(why)) = (&self.draft, self.error)
         && rows.iter().any(|row| row.key() == *key)
      {
         return editor(id, index, *key, label, Some(why));
      }
      let retry_key = self.retry_key(&rows);
      let mut result = snapshot(id, index, rows.into(), self.error);
      if let Some(key) = retry_key {
         let n = key.number();
         result.sections.insert(
            0,
            actions(Some(format!("Client {n}")), vec![button(
               "Retry",
               true,
               move || run(id, index, Task::Open(Some(key))),
            )]),
         );
      }
      if let Some(message) = self.receipt {
         result.sections.insert(0, text(&message));
      }
      result
   }
}

fn retry(id: u64, index: usize, resume: Resume, reason: &str) -> PageModalSpec {
   let mut sections = vec![text(reason)];
   if let Some(error) = resume.error
      && error != reason
   {
      sections.insert(0, text(error));
   }
   let mut buttons = Vec::new();
   if resume.draft.is_some() || resume.retry.is_some() {
      buttons.push(button("Dismiss", false, move || {
         run(id, index, Task::Refresh)
      }));
   }
   buttons.push(button("Refresh", true, move || {
      run(id, index, Task::RefreshAfter(resume.clone()))
   }));
   sections.push(actions(None, buttons));
   page(sections)
}

fn run(id: u64, index: usize, task: Task) {
   if let Some(guard) = Pending::take() {
      start(id, index, task, guard);
   }
}

fn page_for(rows: &[Client], opened: Option<u32>, requested: usize) -> usize {
   opened
      .and_then(|number| rows.iter().position(|row| row.number == number))
      .map_or(requested, |position| position / PER_PAGE)
}

fn start(id: u64, index: usize, task: Task, guard: Pending) {
   // Serialise only New window until launch completes. Showing, paging
   // and refreshing the manager must remain responsive during startup.
   let adding = if matches!(task, Task::Open(None)) {
      let Some(token) = Pending::claim(&ADDING) else {
         phoenix_ui_desktop::toast("A new client is still starting. Check the list with Refresh.");
         return;
      };
      Some(token)
   } else {
      None
   };
   let retry_context = match &task {
      Task::RefreshAfter(previous) => previous.clone(),
      _ => {
         Resume {
            focus: task.target().map(ProfileKey::number),
            ..Resume::default()
         }
      },
   };
   let Some(progress) = modal::advance_page(id, |_| page(vec![text(task.progress())])) else {
      return;
   };
   // The old page no longer accepts another click. Per-profile locks
   // protect the operation, so a slow launch needn't block other windows.
   drop(guard);
   let failed_spawn = retry_context.clone();
   if std::thread::Builder::new()
      .name("halocord-clients".into())
      .spawn(move || {
         let _adding = adding;
         if !modal::page_present(progress) {
            return;
         }
         let result = std::panic::catch_unwind(|| {
            let mut reserved = None;
            let outcome = task.execute(&mut reserved);
            if !modal::page_present(progress) {
               if let Err(message) = outcome {
                  phoenix_ui_desktop::toast(message);
               }
               return;
            }
            let _ = modal::finish_page(progress, |id| {
               if let Ok(Outcome::Reviewed(key, plan)) = &outcome {
                  return local_page(id, index, *key, plan, 0);
               }
               let resume = Resume::from_task(&task, outcome, reserved);
               match second_client::list() {
                  Ok(rows) => resume.render(id, index, rows),
                  Err(reason) => retry(id, index, resume, reason),
               }
            });
         });
         if result.is_err() {
            let _ = modal::finish_page(progress, |id| {
               retry(id, index, retry_context, "Couldn't check the open windows.")
            });
         }
      })
      .is_err()
   {
      let _ = modal::finish_page(progress, |id| {
         retry(
            id,
            index,
            failed_spawn,
            "Couldn't start the client manager.",
         )
      });
   }
}

fn title(row: &Client) -> String {
   let name = match (row.number, row.label.is_empty()) {
      (1, _) => "Main".to_owned(),
      (n, true) => format!("Client {n}"),
      (n, false) => format!("{} · Client {n}", row.label),
   };
   let status = if row.current {
      "This window"
   } else {
      match row.state {
         ClientState::Closed => "Closed",
         ClientState::Starting => "Starting",
         ClientState::Hidden => "In tray",
         ClientState::Minimized => "Minimised",
         ClientState::Open => "Open",
         ClientState::Unavailable => "Profile unavailable",
      }
   };
   format!("{name} · {status}")
}

#[cfg(test)]
fn overview(id: u64, requested: usize, rows: &[Client], error: Option<&str>) -> PageModalSpec {
   inventory(id, requested, rows.into(), error, true)
}

fn navigate(id: u64, index: usize, rows: &Arc<[Client]>) {
   if let Some(_guard) = Pending::take() {
      let _ = modal::advance_page(id, |next| snapshot(next, index, Arc::clone(rows), None));
   }
}

fn page_ranges(pages: Range<usize>) -> impl Iterator<Item = Range<usize>> {
   let end = pages.end;
   let size = pages.len().div_ceil(PAGE_PICKER_CHOICES).max(1);
   pages
      .step_by(size)
      .map(move |start| start..(start + size).min(end))
}

fn choose_page(id: u64, index: usize, pages: Range<usize>, rows: &Arc<[Client]>) {
   if let Some(_guard) = Pending::take() {
      let _ = modal::advance_page(id, |next| page_picker(next, index, pages, rows));
   }
}

fn page_picker(id: u64, index: usize, pages: Range<usize>, rows: &Arc<[Client]>) -> PageModalSpec {
   let buttons = page_ranges(pages)
      .map(|range| {
         let label = if range.len() == 1 {
            (range.start + 1).to_string()
         } else {
            format!("{}–{}", range.start + 1, range.end)
         };
         let rows = Arc::clone(rows);
         button(&label, range.contains(&index), move || {
            if range.len() == 1 {
               navigate(id, range.start, &rows);
            } else {
               choose_page(id, index, range.clone(), &rows);
            }
         })
      })
      .collect();
   let back = Arc::clone(rows);
   page(vec![
      actions(Some("Go to page".into()), buttons),
      actions(None, vec![button("Back to clients", false, move || {
         navigate(id, index, &back)
      })]),
   ])
}

fn snapshot(id: u64, requested: usize, rows: Arc<[Client]>, error: Option<&str>) -> PageModalSpec {
   inventory(id, requested, rows, error, modal::has_entities())
}

fn inventory(
   id: u64,
   requested: usize,
   rows: Arc<[Client]>,
   error: Option<&str>,
   can_rename: bool,
) -> PageModalSpec {
   let main = rows.iter().any(|row| row.current && row.number == 1);
   let page_count = rows.len().div_ceil(PER_PAGE).max(1);
   let index = requested.min(page_count - 1);
   let mut sections = vec![
      text(
         "New windows start with your installed plugins, theme and button layout. Sign in once \
          per profile. Login details, Quick CSS, plugin data and permissions stay separate.",
      ),
      actions(None, vec![
         button("New window", true, move || run(id, index, Task::Open(None))),
         button("Refresh", false, move || run(id, index, Task::Refresh)),
      ]),
   ];
   if let Some(why) = error {
      sections.push(ModalSection::Notice {
         title:  "Couldn't finish".into(),
         text:   why.into(),
         danger: true,
      });
   }
   if page_count > 1 {
      let mut buttons = Vec::new();
      if index > 0 {
         let previous = Arc::clone(&rows);
         buttons.push(button("Previous", false, move || {
            navigate(id, index - 1, &previous)
         }));
      }
      if page_count > 2 {
         let picker = Arc::clone(&rows);
         buttons.push(button("Go to page", false, move || {
            choose_page(id, index, 0..page_count, &picker)
         }));
      }
      if index + 1 < page_count {
         let next = Arc::clone(&rows);
         buttons.push(button("Next", false, move || {
            navigate(id, index + 1, &next)
         }));
      }
      sections.push(actions(
         Some(format!("Page {} of {page_count}", index + 1)),
         buttons,
      ));
   }
   if !can_rename {
      sections.push(text(
         "Rename is unavailable because this Discord build can’t display the name field.",
      ));
   }
   for row in rows.iter().skip(index * PER_PAGE).take(PER_PAGE) {
      let key = row.key();
      let n = row.number;
      let mut buttons = Vec::new();
      if !row.current && row.state == ClientState::Open {
         buttons.push(button("Switch", false, move || {
            run(id, index, Task::Switch(key))
         }));
      }
      if !row.current && matches!(row.state, ClientState::Hidden | ClientState::Minimized) {
         buttons.push(button("Show", false, move || {
            run(id, index, Task::Show(key))
         }));
      }
      if n > 1 && row.state != ClientState::Unavailable {
         if !row.current && row.state == ClientState::Closed {
            buttons.push(button("Open", false, move || {
               run(id, index, Task::Open(Some(key)))
            }));
         }
         if can_rename {
            let label = row.label.clone();
            buttons.push(button("Rename", false, move || {
               edit(id, index, key, &label)
            }));
         }
         if main && row.state == ClientState::Closed && !row.current {
            buttons.push(button("Copy from main", false, move || {
               if let Some(_guard) = Pending::take() {
                  let _ = modal::advance_page(id, |next| confirm_copy(next, index, key));
               }
            }));
         }
      }
      if buttons.is_empty() {
         sections.push(text(&title(row)));
      } else {
         sections.push(actions(Some(title(row)), buttons));
      }
   }
   page(sections)
}

fn confirm_copy(id: u64, index: usize, key: ProfileKey) -> PageModalSpec {
   let number = key.number();
   page(vec![
      text(&format!("What do you want to copy to client {number}?")),
      text(
         "Copy layout replaces the panel layout and button settings. It keeps your plugin \
          switches and active theme.",
      ),
      actions(None, vec![button("Copy layout", false, move || {
         run(id, index, Task::CopyPanel(key))
      })]),
      text(
         "Add missing copies catalog plugins and bundled themes. It can restore files you \
          removed. New plugins follow the main window’s switches unless this client has its own \
          choice. Existing files stay untouched.",
      ),
      actions(None, vec![button("Add missing", false, move || {
         run(id, index, Task::CopyMissing(key))
      })]),
      text(
         "Review local checks plugin files in the main plugins folder. It skips the userplugins \
          folder.",
      ),
      actions(None, vec![
         button("Review local", false, move || {
            run(id, index, Task::ReviewLocal(key))
         }),
         button("Cancel", false, move || run(id, index, Task::Refresh)),
      ]),
   ])
}

fn local_page(
   id: u64,
   index: usize,
   key: ProfileKey,
   plan: &Arc<LocalPlan>,
   requested: usize,
) -> PageModalSpec {
   let client = plan.number();
   let count = plan.files().len();
   let pages = count.div_ceil(PER_PAGE).max(1);
   let current = requested.min(pages - 1);
   let mut sections = Vec::new();
   let mut controls = Vec::new();
   if count == 0 {
      sections.push(text(&format!(
         "Client {client} has no missing local plugins. Use Add missing for catalog plugins."
      )));
   } else {
      let enabled = plan.files().filter(|(_, on)| *on).count();
      sections.push(text(&format!(
         "Client {client} · {count} local files · {enabled} on · Page {} of {pages}",
         current + 1
      )));
      sections.push(text(
         "Only copy code you trust. Plugins marked On can run in this account the next time you \
          open it. Local builds won’t get catalog updates.",
      ));
      for (file, on) in plan.files().skip(current * PER_PAGE).take(PER_PAGE) {
         sections.push(text(&format!("{}   {file}", if on { "On" } else { "Off" })));
      }
      for (label, target) in [
         ("Previous", current.checked_sub(1)),
         ("Next", (current + 1 < pages).then_some(current + 1)),
      ] {
         if let Some(target) = target {
            let plan = Arc::clone(plan);
            controls.push(button(label, false, move || {
               if let Some(_guard) = Pending::take() {
                  let _ =
                     modal::advance_page(id, |next| local_page(next, index, key, &plan, target));
               }
            }));
         }
      }
      if current + 1 == pages {
         let plan = Arc::clone(plan);
         controls.push(button(&format!("Copy all {count}"), false, move || {
            run(id, index, Task::CopyLocal(key, Arc::clone(&plan)))
         }));
      } else {
         sections.push(text("Review the remaining files before copying."));
      }
      sections.push(actions(None, controls));
      controls = Vec::new();
   }
   controls.push(button("Back", false, move || {
      if let Some(_guard) = Pending::take() {
         let _ = modal::advance_page(id, |next| confirm_copy(next, index, key));
      }
   }));
   sections.push(actions(None, controls));
   page(sections)
}

fn edit(id: u64, index: usize, key: ProfileKey, initial: &str) {
   let Some(_guard) = Pending::take() else {
      return;
   };
   let _ = modal::advance_page(id, |next| editor(next, index, key, initial, None));
}

fn editor(
   id: u64,
   index: usize,
   key: ProfileKey,
   initial: &str,
   error: Option<&str>,
) -> PageModalSpec {
   const FIELD: &str = "halocord-profile-name";
   let number = key.number();
   let mut sections = vec![
      ModalSection::Field {
         id:          FIELD.into(),
         label:       format!("Name for client {number}"),
         description: Some(
            "Only you see this name. Leave it blank to use the number. Up to 32 characters.".into(),
         ),
         initial:     initial.to_owned(),
         multiline:   false,
         on_change:   Arc::new(|_| {}),
      },
      ModalSection::FieldActions {
         field:    FIELD.into(),
         revision: id,
         submit:   Arc::new(move |label| run(id, index, Task::Rename(key, label))),
         cancel:   Arc::new(move || run(id, index, Task::Refresh)),
      },
   ];
   if let Some(reason) = error {
      sections.insert(1, ModalSection::Notice {
         title:  "Couldn’t save this name".into(),
         text:   reason.to_owned(),
         danger: true,
      });
   }
   page(sections)
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn double_open_cannot_replace_the_pending_page() {
      let busy = Pending::take().unwrap();
      assert!(Pending::take().is_none());
      drop(busy);
      assert!(Pending::take().is_some());
   }

   #[test]
   fn invalid_names_keep_the_draft_and_show_the_reason() {
      let page = editor(
         1,
         0,
         client(2, ClientState::Closed).key(),
         "draft",
         Some("too long"),
      );
      assert!(matches!(&page.sections[0],ModalSection::Field{initial,..} if initial=="draft"));
      assert!(
         matches!(&page.sections[1],ModalSection::Notice{text,danger:true,..} if text=="too long")
      );
      assert!(
         matches!(&page.sections[2],ModalSection::FieldActions{field,..} if field=="halocord-profile-name")
      );
   }

   fn labels(spec: &PageModalSpec) -> Vec<&str> {
      spec
         .sections
         .iter()
         .filter_map(|s| {
            match s {
               ModalSection::Buttons { buttons, .. } => {
                  Some(buttons.iter().map(|b| b.label.as_str()))
               },
               _ => None,
            }
         })
         .flatten()
         .collect()
   }

   fn client(n: u32, state: ClientState) -> Client {
      Client {
         number: n,
         identity: None,
         label: String::new(),
         state,
         current: n == 2,
      }
   }

   #[test]
   fn only_a_closed_profile_can_open_an_additional_process() {
      let rows = [
         client(1, ClientState::Open),
         client(2, ClientState::Open),
         client(3, ClientState::Starting),
         client(4, ClientState::Hidden),
         client(5, ClientState::Closed),
         client(6, ClientState::Unavailable),
      ];
      assert_eq!(title(&rows[1]), "Client 2 · This window");
      assert_eq!(labels(&overview(1, 0, &rows, None)), [
         "New window",
         "Refresh",
         "Switch",
         "Rename",
         "Rename",
         "Show",
         "Rename",
         "Open",
         "Rename"
      ]);
   }

   #[test]
   fn minimized_and_tray_peers_include_the_main_window_without_creating_profiles() {
      let rows = [
         client(1, ClientState::Minimized),
         client(2, ClientState::Open),
         client(3, ClientState::Minimized),
         client(4, ClientState::Hidden),
      ];
      assert_eq!(title(&rows[0]), "Main · Minimised");
      let page = overview(1, 0, &rows, None);
      let actions = labels(&page);
      assert_eq!(actions.iter().filter(|&&label| label == "Show").count(), 3);
      assert!(!actions.contains(&"Open"));
      assert!(!actions.contains(&"Copy from main"));
   }

   #[test]
   fn new_window_guard_blocks_duplicate_launches_but_never_read_only_refresh() {
      static READ: AtomicBool = AtomicBool::new(false);
      let adding = Pending::claim(&ADDING).unwrap();
      assert!(Pending::claim(&ADDING).is_none());
      assert!(Pending::claim(&READ).is_some());
      drop(adding);
      assert!(Pending::claim(&ADDING).is_some());
   }

   #[test]
   fn only_main_can_copy_to_a_closed_client_and_must_confirm() {
      let mut rows = [
         client(1, ClientState::Open),
         client(2, ClientState::Closed),
         client(3, ClientState::Hidden),
      ];
      assert!(!labels(&overview(1, 0, &rows, None)).contains(&"Copy from main"));
      rows[0].current = true;
      rows[1].current = false;
      assert_eq!(labels(&overview(1, 0, &rows, None)), [
         "New window",
         "Refresh",
         "Open",
         "Rename",
         "Copy from main",
         "Show",
         "Rename"
      ]);
      assert_eq!(labels(&confirm_copy(1, 0, rows[1].key())), [
         "Copy layout",
         "Add missing",
         "Review local",
         "Cancel"
      ]);
   }

   #[test]
   fn sparse_profile_numbers_follow_the_new_window_not_the_last_page() {
      let mut rows: Vec<_> = [1, 2, 3, 40, 70, 90, 100, 120, 220]
         .map(|n| client(n, ClientState::Open))
         .into();
      assert_eq!(page_for(&rows, Some(3), 1), 0);
      assert_eq!(page_for(&rows, Some(220), 0), 1);
      rows.remove(2);
      assert_eq!(page_for(&rows, Some(3), 1), 1);
      assert_eq!(page_for(&rows, None, 0), 0);
      let first = overview(1, 0, &rows, None);
      assert_eq!(&labels(&first)[..3], ["New window", "Refresh", "Next"]);
      assert!(!labels(&first).contains(&"Go to page"));
   }

   #[test]
   fn missing_fields_keep_other_controls_and_explain_rename() {
      let rows = [client(1, ClientState::Open), client(3, ClientState::Closed)];
      let page = inventory(1, 0, rows.into(), None, false);
      assert_eq!(labels(&page), ["New window", "Refresh", "Switch", "Open"]);
      assert!(page.sections.iter().any(|section|matches!(section,ModalSection::Text{text,..} if text.contains("Rename is unavailable"))));
   }

   #[test]
   fn picker_shows_each_page_directly_for_thirty_clients() {
      let rows = (1..=30)
         .map(|n| client(n, ClientState::Open))
         .collect::<Arc<[_]>>();
      let picker = page_picker(1, 2, 0..5, &rows);
      assert_eq!(labels(&picker), [
         "1",
         "2",
         "3",
         "4",
         "5",
         "Back to clients"
      ]);
      let ModalSection::Buttons { buttons, .. } = &picker.sections[0] else {
         panic!("expected page options");
      };
      assert_eq!(buttons.iter().filter(|button| button.primary).count(), 1);
      assert!(buttons[2].primary);
   }

   #[test]
   fn large_page_ranges_cover_every_page_with_bounded_choices() {
      for (count, selections) in [(9, 2), (20, 2), (64, 2), (513, 4)] {
         let ranges = page_ranges(0..count).collect::<Vec<_>>();
         assert!(ranges.len() <= PAGE_PICKER_CHOICES);
         assert_eq!(
            ranges.into_iter().flatten().collect::<Vec<_>>(),
            (0..count).collect::<Vec<_>>()
         );
         for chosen in 0..count {
            let mut pages = 0..count;
            for _ in 0..selections {
               let options = page_ranges(pages).collect::<Vec<_>>();
               assert!(options.len() <= PAGE_PICKER_CHOICES);
               pages = options
                  .into_iter()
                  .find(|range| range.contains(&chosen))
                  .unwrap();
            }
            assert_eq!(pages.len(), 1);
            assert_eq!(pages.start, chosen);
         }
      }
   }

   #[test]
   fn refresh_never_repeats_a_failed_action_or_loses_its_context() {
      let target = client(7, ClientState::Closed);
      let key = target.key();
      let reason = "Client failed to start.";
      let mut state = Resume::from_task(&Task::Open(None), Err(reason), Some(key));
      for _ in 0..3 {
         let task = Task::RefreshAfter(state);
         let mut reservation = None;
         let result = task.execute(&mut reservation);
         assert_eq!(reservation, None);
         state = Resume::from_task(&task, result, reservation);
         assert_eq!(state.focus, Some(7));
         assert_eq!(state.error, Some(reason));
         assert_eq!(state.retry_key(std::slice::from_ref(&target)), Some(key));
         assert!(
            state
               .retry_key(&[client(7, ClientState::Starting)])
               .is_none()
         );
         assert!(state.retry_key(&[client(8, ClientState::Closed)]).is_none());
      }
      let draft = Resume::from_task(
         &Task::Rename(key, "Other name".into()),
         Err("Name refused."),
         None,
      );
      let refresh = Task::RefreshAfter(draft);
      let restored = Resume::from_task(&refresh, refresh.execute(&mut None), None);
      assert_eq!(restored.draft, Some((key, "Other name".into())));
      assert_eq!(restored.retry, None);
      let copy = Resume::from_task(&Task::CopyPanel(key), Ok(Outcome::Layout(7)), None);
      let refresh = Task::RefreshAfter(copy);
      let saved = Resume::from_task(&refresh, refresh.execute(&mut None), None);
      assert!(saved.receipt.as_deref().unwrap().contains("Client 7"));
      assert_eq!(saved.error, None);
   }

   #[test]
   fn partial_inventory_preserves_a_retry_or_a_name_until_the_original_row_returns() {
      let key = client(7, ClientState::Closed).key();
      for initial in [
         Resume::from_task(&Task::Open(None), Err("Opening failed."), Some(key)),
         Resume::from_task(&Task::Rename(key, "New name".into()), Err("Busy."), None),
      ] {
         let mut saved = initial.clone();
         for partial in [
            vec![],
            vec![client(7, ClientState::Unavailable)],
            vec![client(7, ClientState::Starting)],
            vec![client(8, ClientState::Closed)],
         ] {
            assert!(saved.waiting(&partial).is_some());
            let task = Task::RefreshAfter(saved);
            saved = Resume::from_task(&task, task.execute(&mut None), None);
         }
         assert_eq!(saved.waiting(&[client(7, ClientState::Closed)]), None);
         assert_eq!(saved.retry, initial.retry);
         assert_eq!(saved.draft, initial.draft);
         assert_eq!(saved.error, initial.error);
      }
   }

   #[test]
   fn refresh_after_open_follows_the_profile_by_number() {
      let rows = [1, 2, 3, 40, 70, 90, 100, 120, 220].map(|n| client(n, ClientState::Open));
      let opened = Task::RefreshAfter(Resume {
         focus: Some(3),
         ..Resume::default()
      })
      .execute(&mut None)
      .unwrap()
      .selected();
      assert_eq!(page_for(&rows, opened, 1), 0);
      let opened = Task::RefreshAfter(Resume {
         focus: Some(120),
         ..Resume::default()
      })
      .execute(&mut None)
      .unwrap()
      .selected();
      assert_eq!(page_for(&rows, opened, 0), 1);
      let opened = Task::RefreshAfter(Resume {
         focus: Some(999),
         ..Resume::default()
      })
      .execute(&mut None)
      .unwrap()
      .selected();
      assert_eq!(page_for(&rows, opened, 1), 1);
   }

   #[test]
   fn long_lists_paginate_and_stay_in_range_after_refresh() {
      let rows = (1..=120)
         .map(|n| client(n, ClientState::Open))
         .collect::<Vec<_>>();
      let first = overview(1, 0, &rows, None);
      assert!(labels(&first).contains(&"Go to page"));
      assert!(labels(&first).contains(&"Next"));
      let last = overview(1, usize::MAX, &rows, None);
      assert!(labels(&last).contains(&"Previous"));
      assert!(!labels(&last).contains(&"Next"));
      let shrunk = overview(1, 5, &rows[..7], None);
      assert!(shrunk.sections.iter().any(|section| {
         matches!(
            section, ModalSection::Buttons { title: Some(title), .. } if title == "Page 2 of 2"
         )
      }));
      let single = overview(1, 5, &rows[..PER_PAGE], None);
      assert!(!labels(&single).contains(&"Go to page"));
      assert!(!handle_button(5));
   }
}
