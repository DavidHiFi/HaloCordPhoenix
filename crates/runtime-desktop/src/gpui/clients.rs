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

struct Pending;

impl Pending {
   fn take() -> Option<Self> {
      BUSY
         .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
         .ok()
         .map(|_| Self)
   }
}
impl Drop for Pending {
   fn drop(&mut self) {
      BUSY.store(false, Ordering::Release);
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
   RefreshAfterOpen(u32),
   Open(Option<u32>),
   Show(u32),
   Rename(u32, String),
   CopyPanel(u32),
   CopyMissing(u32),
   ReviewLocal(u32),
   CopyLocal(Arc<LocalPlan>),
}

enum Outcome {
   Refresh,
   Select(u32),
   Layout(u32),
   Packages(u32, usize, usize),
   Reviewed(Arc<LocalPlan>),
   Local(u32, usize),
}

impl Outcome {
   fn selected(&self) -> Option<u32> {
      match self {
         Self::Refresh => None,
         Self::Select(n) | Self::Layout(n) | Self::Packages(n, ..) | Self::Local(n, _) => Some(*n),
         Self::Reviewed(plan) => Some(plan.number()),
      }
   }

   fn receipt(self) -> Option<String> {
      match self {
         Self::Refresh | Self::Select(_) | Self::Reviewed(_) => None,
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

// Read the effective switches on the worker so default-on packages need
// no saved override. Do not copy a failed startup or a user plugin override.
fn running_plugins() -> std::collections::BTreeSet<String> {
   phoenix_runtime::plugins()
      .into_iter()
      .filter(|plugin| {
         plugin.installed
            && matches!(plugin.state, phoenix_runtime::PluginState::On)
            && !phoenix_runtime::is_user_plugin(&plugin.name)
      })
      .map(|plugin| plugin.name)
      .collect()
}

impl Task {
   const fn progress(&self) -> &'static str {
      match self {
         Self::Refresh | Self::RefreshAfterOpen(_) => "Checking windows…",
         Self::Open(None) => "Preparing a new profile with your plugins and theme…",
         Self::Open(Some(_)) => "Opening this client…",
         Self::Show(_) => "Showing the open window…",
         Self::Rename(..) => "Saving the name…",
         Self::CopyPanel(_) => "Copying the main window’s panel layout…",
         Self::CopyMissing(_) => "Adding missing plugins and themes…",
         Self::ReviewLocal(_) => "Checking local plugins…",
         Self::CopyLocal(_) => "Checking your selection and copying local plugins…",
      }
   }

   fn execute(&self, reserved: &mut Option<u32>) -> Result<Outcome, &'static str> {
      if matches!(
         self,
         Self::Open(_)
            | Self::CopyPanel(_)
            | Self::CopyMissing(_)
            | Self::ReviewLocal(_)
            | Self::CopyLocal(_)
      ) && !phoenix_runtime::flush_settings()
      {
         return Err("HaloCord is still saving your settings. Try again in a moment.");
      }
      match self {
         Self::Refresh => Ok(Outcome::Refresh),
         Self::RefreshAfterOpen(number) => Ok(Outcome::Select(*number)),
         Self::Open(n) => second_client::open_tracked(*n, false, reserved).map(Outcome::Select),
         Self::Show(n) => second_client::show_profile(*n).map(|()| Outcome::Select(*n)),
         Self::Rename(n, label) => second_client::rename(*n, label).map(|()| Outcome::Select(*n)),
         Self::CopyPanel(n) | Self::CopyMissing(n) => {
            if matches!(self, Self::CopyPanel(_)) {
               second_client::copy_panel(*n).map(|()| Outcome::Layout(*n))
            } else {
               second_client::copy_missing_running(*n, &running_plugins())
                  .map(|(plugins, themes)| Outcome::Packages(*n, plugins, themes))
            }
         },
         Self::ReviewLocal(n) => {
            second_client::review_local(*n, &running_plugins())
               .map(|plan| Outcome::Reviewed(Arc::new(plan)))
         },
         Self::CopyLocal(plan) => {
            second_client::copy_local(plan, &running_plugins())
               .map(|count| Outcome::Local(plan.number(), count))
         },
      }
   }
}

fn retry(id: u64, index: usize, opened: Option<u32>, reason: &str) -> PageModalSpec {
   page(vec![
      text(reason),
      actions(None, vec![button("Refresh", false, move || {
         run(
            id,
            index,
            opened.map_or(Task::Refresh, Task::RefreshAfterOpen),
         )
      })]),
   ])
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
   let retry_opened = match task {
      Task::RefreshAfterOpen(number) => Some(number),
      _ => None,
   };
   let Some(progress) = modal::advance_page(id, |_| page(vec![text(task.progress())])) else {
      return;
   };
   // The old page no longer accepts another click. Per-profile locks
   // protect the operation, so a slow launch needn't block other windows.
   drop(guard);
   if std::thread::Builder::new()
      .name("halocord-clients".into())
      .spawn(move || {
         if !modal::page_present(progress) {
            return;
         }
         let result = std::panic::catch_unwind(|| {
            let mut reserved = None;
            let outcome = task.execute(&mut reserved);
            let target = outcome
               .as_ref()
               .ok()
               .and_then(Outcome::selected)
               .or(reserved);
            if !modal::page_present(progress) {
               if let Err(message) = outcome {
                  phoenix_ui_desktop::toast(message);
               }
               return;
            }
            let _ = modal::finish_page(progress, |id| {
               if let Ok(Outcome::Reviewed(plan)) = &outcome {
                  return local_page(id, index, plan, 0);
               }
               let error = outcome.as_ref().err().copied();
               if let (Task::Rename(n, label), Some(why)) = (&task, error) {
                  return editor(id, index, *n, label, Some(why));
               }
               match second_client::list() {
                  Ok(rows) => {
                     let index = page_for(&rows, target, index);
                     let retry_number = reserved.filter(|n| {
                        error.is_some()
                           && rows.iter().any(|r| {
                              r.number == *n && !r.current && r.state == ClientState::Closed
                           })
                     });
                     let mut result = snapshot(id, index, rows.into(), error);
                     if let Some(n) = retry_number {
                        result.sections.insert(
                           0,
                           actions(Some(format!("Client {n}")), vec![button(
                              "Retry",
                              true,
                              move || run(id, index, Task::Open(Some(n))),
                           )]),
                        );
                     }
                     if let Some(message) = outcome.ok().and_then(Outcome::receipt) {
                        result.sections.insert(0, text(&message));
                     }
                     result
                  },
                  Err(reason) => retry(id, index, target, error.unwrap_or(reason)),
               }
            });
         });
         if result.is_err() {
            let _ = modal::finish_page(progress, |id| {
               retry(id, index, retry_opened, "Couldn't check the open windows.")
            });
         }
      })
      .is_err()
   {
      let _ = modal::finish_page(progress, |id| {
         retry(
            id,
            index,
            retry_opened,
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
      let n = row.number;
      let mut buttons = Vec::new();
      if n > 1 && row.state != ClientState::Unavailable {
         if !row.current && matches!(row.state, ClientState::Closed | ClientState::Hidden) {
            let tray = row.state == ClientState::Hidden;
            let action = if tray { "Show" } else { "Open" };
            buttons.push(button(action, false, move || {
               run(
                  id,
                  index,
                  if tray {
                     Task::Show(n)
                  } else {
                     Task::Open(Some(n))
                  },
               )
            }));
         }
         if can_rename {
            let label = row.label.clone();
            buttons.push(button("Rename", false, move || edit(id, index, n, &label)));
         }
         if main && row.state == ClientState::Closed && !row.current {
            buttons.push(button("Copy from main", false, move || {
               if let Some(_guard) = Pending::take() {
                  let _ = modal::advance_page(id, |next| confirm_copy(next, index, n));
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

fn confirm_copy(id: u64, index: usize, number: u32) -> PageModalSpec {
   page(vec![
      text(&format!("What do you want to copy to client {number}?")),
      text(
         "Copy layout replaces the panel layout and button settings. It keeps your plugin \
          switches and active theme.",
      ),
      actions(None, vec![button("Copy layout", false, move || {
         run(id, index, Task::CopyPanel(number))
      })]),
      text(
         "Add missing copies catalog plugins and bundled themes. It can restore files you \
          removed. New plugins follow the main window’s switches unless this client has its own \
          choice. Existing files stay untouched.",
      ),
      actions(None, vec![button("Add missing", false, move || {
         run(id, index, Task::CopyMissing(number))
      })]),
      text("Use Review local to check missing plugins you built or installed yourself."),
      actions(None, vec![
         button("Review local", false, move || {
            run(id, index, Task::ReviewLocal(number))
         }),
         button("Cancel", false, move || run(id, index, Task::Refresh)),
      ]),
   ])
}

fn local_page(id: u64, index: usize, plan: &Arc<LocalPlan>, requested: usize) -> PageModalSpec {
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
                  let _ = modal::advance_page(id, |next| local_page(next, index, &plan, target));
               }
            }));
         }
      }
      let plan = Arc::clone(plan);
      if !controls.is_empty() {
         sections.push(actions(None, controls));
      }
      controls = vec![button(&format!("Copy all {count}"), false, move || {
         run(id, index, Task::CopyLocal(Arc::clone(&plan)))
      })];
   }
   controls.push(button("Back", false, move || {
      if let Some(_guard) = Pending::take() {
         let _ = modal::advance_page(id, |next| confirm_copy(next, index, client));
      }
   }));
   sections.push(actions(None, controls));
   page(sections)
}

fn edit(id: u64, index: usize, number: u32, initial: &str) {
   let Some(_guard) = Pending::take() else {
      return;
   };
   let _ = modal::advance_page(id, |next| editor(next, index, number, initial, None));
}

fn editor(id: u64, index: usize, number: u32, initial: &str, error: Option<&str>) -> PageModalSpec {
   const FIELD: &str = "halocord-profile-name";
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
         submit:   Arc::new(move |label| run(id, index, Task::Rename(number, label))),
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
      let page = editor(1, 0, 2, "draft", Some("too long"));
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
         label: String::new(),
         state,
         current: n == 2,
      }
   }

   #[test]
   fn only_closed_and_hidden_profiles_have_launch_controls() {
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
         "Rename",
         "Rename",
         "Show",
         "Rename",
         "Open",
         "Rename"
      ]);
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
      assert_eq!(labels(&confirm_copy(1, 0, 2)), [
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
      assert_eq!(labels(&page), ["New window", "Refresh", "Open"]);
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
   fn refresh_after_open_follows_the_profile_by_number() {
      let rows = [1, 2, 3, 40, 70, 90, 100, 120, 220].map(|n| client(n, ClientState::Open));
      let opened = Task::RefreshAfterOpen(3)
         .execute(&mut None)
         .unwrap()
         .selected();
      assert_eq!(page_for(&rows, opened, 1), 0);
      let opened = Task::RefreshAfterOpen(120)
         .execute(&mut None)
         .unwrap()
         .selected();
      assert_eq!(page_for(&rows, opened, 0), 1);
      let opened = Task::RefreshAfterOpen(999)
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
