//! Stereo Mode switches only the Phoenix input profile. The encoder has its own cog switch.

use std::cell::{Cell, RefCell};

use sunbird_sdk::Slot;

use crate::logic::{ProfileChange, ProfileHost, STUDIO, toggle_profile, valid_profile};
use crate::sunbird::plugin::{
   discord_write::command_as,
   host::current_user,
   json::Value,
   log::{Level, write},
   storage,
   types::Icon,
   ui::{Button, ButtonStyle, Component, Mounted, Node, UiError, mount, toast},
};

pub(crate) const BUTTON_TAG: u32 = 1;

thread_local! {
   static BUTTON: RefCell<Option<(Node, Mounted)>> = const { RefCell::new(None) };
   static BUSY: Cell<bool> = const { Cell::new(false) };
   static READ: Cell<u32> = const { Cell::new(0) };
}

struct Phoenix {
   account: u64,
   key:     String,
}

impl Phoenix {
   fn new(account: u64) -> Self {
      Self { account, key: format!("stereo-mode-previous-{account}") }
   }
}

impl ProfileHost for Phoenix {
   fn saved(&self) -> Result<Option<String>, String> {
      let Some(raw) = storage::get(&self.key) else {
         return Ok(None);
      };
      if raw == "null" {
         return Ok(None);
      }
      Value::parse(&raw)
         .and_then(|value| value.text())
         .filter(|name| valid_profile(name) && name != STUDIO)
         .map(Some)
         .ok_or_else(|| "the saved input profile could not be read".to_owned())
   }

   fn save(&self, profile: Option<&str>) -> Result<(), String> {
      let value = profile.map_or_else(|| "null".to_owned(), |name| format!("\"{name}\""));
      storage::set(&self.key, &value).map_err(|err| format!("previous input profile: {}", err.name()))
   }

   async fn current(&self) -> Result<String, String> {
      let json = command_as(self.account, "voice_input_profile".into(), "{}".into()).await?;
      Value::parse(&json)
         .and_then(|value| value.get("profile"))
         .and_then(|profile| profile.text())
         .filter(|name| valid_profile(name))
         .ok_or_else(|| "Phoenix did not return an input profile".to_owned())
   }

   async fn select(&self, profile: &str) -> Result<(), String> {
      let args = format!(r#"{{"profile":"{profile}"}}"#);
      command_as(self.account, "set_voice_input_profile".into(), args).await.map(|_| ())
   }
}

#[derive(Clone, Copy)]
enum Display {
   Check,
   Off,
   On,
   RestorePending,
   ProfileChanged,
   AlreadyStudio,
   Unavailable,
   Busy,
}

impl Display {
   fn component(self) -> Component {
      let (label, style, active) = match self {
         Self::Check => ("Stereo Mode", ButtonStyle::Icon, false),
         Self::Off => ("Enable Stereo Mode", ButtonStyle::Danger, false),
         Self::On => ("Disable Stereo Mode and restore previous profile", ButtonStyle::Icon, true),
         Self::RestorePending => ("Retry restoring previous profile", ButtonStyle::Icon, false),
         Self::ProfileChanged => ("Keep the current input profile", ButtonStyle::Icon, false),
         Self::AlreadyStudio => ("Studio input profile is already selected", ButtonStyle::Icon, true),
         Self::Unavailable => ("Stereo Mode could not read the input profile", ButtonStyle::Icon, false),
         Self::Busy => ("Changing input profile", ButtonStyle::Icon, false),
      };
      Component::Button(Button {
         label: label.into(),
         icon: Some(Icon::Mana("Headphones".into())),
         style,
         active,
         disabled: matches!(self, Self::Busy),
      })
   }
}

fn redraw(display: Display) {
   BUTTON.with_borrow(|button| {
      if let Some((node, _mounted)) = button {
         let _ = node.update(&display.component());
      }
   });
}

fn mount_button() -> Result<(), UiError> {
   let node = Node::create(BUTTON_TAG, &Display::Check.component())?;
   let mounted = mount(Slot::AccountActions.name(), &node)?;
   BUTTON.set(Some((node, mounted)));
   Ok(())
}

async fn display(account: u64) -> Display {
   let phoenix = Phoenix::new(account);
   match (phoenix.saved(), phoenix.current().await) {
      (Ok(Some(_)), Ok(current)) if current == STUDIO => Display::On,
      (Ok(Some(_)), Ok(_)) => Display::ProfileChanged,
      (Ok(Some(_)), Err(_)) => Display::RestorePending,
      (Ok(None), Ok(current)) if current == STUDIO => Display::AlreadyStudio,
      (Ok(None), Ok(_)) => Display::Off,
      _ => Display::Unavailable,
   }
}

async fn refresh() {
   if BUSY.get() || BUTTON.with_borrow(Option::is_none) {
      return;
   }
   let revision = READ.get().wrapping_add(1);
   READ.set(revision);
   let account = current_user();
   let display = match account {
      Some(account) => display(account).await,
      None => Display::Check,
   };
   if READ.get() == revision && current_user() == account && !BUSY.get() {
      redraw(display);
   }
}

pub(crate) async fn show(visible: bool) {
   if !visible {
      BUTTON.set(None);
      return;
   }
   if BUTTON.with_borrow(Option::is_none)
      && let Err(err) = mount_button()
   {
      write(Level::Warn, &format!("Stereo Mode button unavailable: {}", err.name()));
      return;
   }
   refresh().await;
}

pub(crate) async fn account_switched() {
   redraw(Display::Check);
   refresh().await;
}

pub(crate) async fn press() {
   if BUSY.get() || BUTTON.with_borrow(Option::is_none) {
      return;
   }
   let Some(account) = current_user() else {
      toast("Stereo Mode needs you to be signed in.");
      return;
   };
   READ.set(READ.get().wrapping_add(1));
   BUSY.set(true);
   redraw(Display::Busy);
   let phoenix = Phoenix::new(account);
   let result = toggle_profile(&phoenix).await;
   BUSY.set(false);

   if let Err(err) = &result {
      write(Level::Warn, &format!("Stereo Mode: {err}"));
   }
   if current_user() == Some(account) {
      toast(match result {
         Ok(ProfileChange::Enabled) => "Studio input profile selected.",
         Ok(ProfileChange::Restored) => "Previous input profile restored.",
         Ok(ProfileChange::AlreadyStudio) => "Studio is already your input profile.",
         Ok(ProfileChange::ChangedElsewhere) => "Keeping the input profile you selected in Discord.",
         Err(_) if phoenix.saved().is_ok_and(|profile| profile.is_some()) => {
            "Could not finish switching profiles. Press Stereo Mode again to retry the restore."
         },
         Err(_) => "Stereo Mode could not change the input profile.",
      });
   }
   refresh().await;
}
