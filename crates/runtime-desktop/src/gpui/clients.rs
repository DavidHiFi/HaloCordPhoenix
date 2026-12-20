//! Native Windows profile manager. Nothing on the frame path reads the disk
//! or enumerates processes. A worker replaces only the page that sent it.
use std::sync::{
   Arc,
   Mutex,
   PoisonError,
   atomic::{
      AtomicBool,
      Ordering,
   },
};

use halocord_paths::second_client::{
   self,
   Client,
   ClientState,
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
   Open(Option<u32>),
   Rename(u32, String),
   CopyPanel(u32),
}

impl Task {
   const fn progress(&self) -> &'static str {
      match self {
         Self::Refresh => "Checking windows…",
         Self::Open(None) => "Preparing a new profile with your plugins and theme…",
         Self::Open(Some(_)) => "Opening this client…",
         Self::Rename(..) => "Saving the name…",
         Self::CopyPanel(_) => "Copying the main window’s panel layout…",
      }
   }

   fn execute(&self) -> Result<(), &'static str> {
      match self {
         Self::Refresh => Ok(()),
         Self::Open(n) => second_client::open_profile(*n, false),
         Self::Rename(n, label) => second_client::rename(*n, label),
         Self::CopyPanel(n) => second_client::copy_panel(*n),
      }
   }
}

fn retry(id: u64, reason: &str) -> PageModalSpec {
   page(vec![
      text(reason),
      actions(None, vec![button("Refresh", false, move || {
         run(id, 0, Task::Refresh)
      })]),
   ])
}

fn run(id: u64, index: usize, task: Task) {
   if let Some(guard) = Pending::take() {
      start(id, index, task, guard);
   }
}

fn start(id: u64, index: usize, task: Task, guard: Pending) {
   if !modal::replace_page(id, page(vec![text(task.progress())])) {
      return;
   }
   if std::thread::Builder::new()
      .name("halocord-clients".into())
      .spawn(move || {
         let _guard = guard;
         let result = std::panic::catch_unwind(|| {
            let error = task.execute().err();
            if let (Task::Rename(n, label), Some(why)) = (&task, error) {
               modal::refill_page_fields();
               return editor(id, index, *n, label, Some(why));
            }
            match second_client::list() {
               Ok(rows) => {
                  let index = if matches!(task, Task::Open(None)) && error.is_none() {
                     rows.len().saturating_sub(1) / PER_PAGE
                  } else {
                     index
                  };
                  let mut result = overview(id, index, &rows, error);
                  if let (Task::CopyPanel(n), None) = (&task, error) {
                     result.sections.insert(
                        0,
                        text(&format!(
                           "Client {n} has the main window’s panel settings. Open it to see the \
                            changes."
                        )),
                     );
                  }
                  result
               },
               Err(reason) => retry(id, error.unwrap_or(reason)),
            }
         });
         let spec = result.unwrap_or_else(|_| retry(id, "Couldn't check the open windows."));
         modal::replace_page(id, spec);
      })
      .is_err()
   {
      modal::replace_page(id, retry(id, "Couldn't start the client manager."));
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

fn overview(id: u64, requested: usize, rows: &[Client], error: Option<&str>) -> PageModalSpec {
   let main = rows.iter().any(|row| row.current && row.number == 1);
   let last = rows.len().saturating_sub(1) / PER_PAGE;
   let index = requested.min(last);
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
   for row in rows.iter().skip(index * PER_PAGE).take(PER_PAGE) {
      let n = row.number;
      let mut buttons = Vec::new();
      if n > 1 && row.state != ClientState::Unavailable {
         if !row.current && matches!(row.state, ClientState::Closed | ClientState::Hidden) {
            let action = if row.state == ClientState::Closed {
               "Open"
            } else {
               "Show"
            };
            buttons.push(button(action, false, move || {
               run(id, index, Task::Open(Some(n)))
            }));
         }
         let label = row.label.clone();
         buttons.push(button("Rename", false, move || edit(id, index, n, &label)));
         if main && row.state == ClientState::Closed && !row.current {
            buttons.push(button("Copy layout", false, move || {
               if let Some(_guard) = Pending::take() {
                  modal::replace_page(id, confirm_copy(id, index, n));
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
   if last > 0 {
      let mut buttons = Vec::new();
      if index > 0 {
         buttons.push(button("Previous", false, move || {
            run(id, index - 1, Task::Refresh)
         }));
      }
      if index < last {
         buttons.push(button("Next", false, move || {
            run(id, index + 1, Task::Refresh)
         }));
      }
      sections.push(actions(
         Some(format!("Page {} of {}", index + 1, last + 1)),
         buttons,
      ));
   }
   page(sections)
}

fn confirm_copy(id: u64, index: usize, number: u32) -> PageModalSpec {
   page(vec![
      text(&format!(
         "Copy the main window’s panel layout to client {number}?"
      )),
      text(
         "This replaces matching layout and button settings. The client keeps its own sign-in, \
          plugin choices, theme and voice state.",
      ),
      actions(None, vec![
         button("Copy layout", true, move || {
            run(id, index, Task::CopyPanel(number))
         }),
         button("Cancel", false, move || run(id, index, Task::Refresh)),
      ]),
   ])
}

fn edit(id: u64, index: usize, number: u32, initial: &str) {
   let Some(_guard) = Pending::take() else {
      return;
   };
   modal::refill_page_fields();
   modal::replace_page(id, editor(id, index, number, initial, None));
}

fn editor(id: u64, index: usize, number: u32, initial: &str, error: Option<&str>) -> PageModalSpec {
   let value = Arc::new(Mutex::new(initial.to_owned()));
   let change = Arc::clone(&value);
   let mut sections = vec![
      ModalSection::Field {
         id:          format!("halocord-profile-{number}"),
         label:       format!("Name for client {number}"),
         description: Some(
            "Only you see this name. Leave it blank to use the number. Up to 32 characters.".into(),
         ),
         initial:     initial.to_owned(),
         multiline:   false,
         on_change:   Arc::new(move |input| {
            *change.lock().unwrap_or_else(PoisonError::into_inner) = input;
         }),
      },
      actions(None, vec![
         button("Save", true, move || {
            let label = value.lock().unwrap_or_else(PoisonError::into_inner).clone();
            run(id, index, Task::Rename(number, label));
         }),
         button("Cancel", false, move || run(id, index, Task::Refresh)),
      ]),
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
      assert_eq!(labels(&page), ["Save", "Cancel"]);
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
      assert!(!labels(&overview(1, 0, &rows, None)).contains(&"Copy layout"));
      rows[0].current = true;
      rows[1].current = false;
      assert_eq!(labels(&overview(1, 0, &rows, None)), [
         "New window",
         "Refresh",
         "Open",
         "Rename",
         "Copy layout",
         "Show",
         "Rename"
      ]);
      assert_eq!(labels(&confirm_copy(1, 0, 2)), ["Copy layout", "Cancel"]);
   }

   #[test]
   fn long_lists_paginate_and_stay_in_range_after_refresh() {
      let rows = (1..=120)
         .map(|n| client(n, ClientState::Open))
         .collect::<Vec<_>>();
      assert!(labels(&overview(1, 0, &rows, None)).contains(&"Next"));
      let last = overview(1, usize::MAX, &rows, None);
      assert!(labels(&last).contains(&"Previous"));
      assert!(!labels(&last).contains(&"Next"));
      assert!(!handle_button(5));
   }
}
