//! Discord 2.0.101321 removed libdiscord's command layer, which plugins ran
//! as `command(name, args)`. Plugins built against that interface still load,
//! and the commands Sunbird can answer another way are answered here, in the
//! command's own reply shape (`{"ok": ..}`); the rest fail with why.
//!
//! - `voice_state` comes from the gateway ([`phoenix_runtime::voice_self`]).
//! - `toggle_self_mute`, `toggle_self_deaf` and `set_self_mute_deaf` press
//!   Discord's own Toggle Mute and Toggle Deafen keybinds. Discord registers
//!   each keybind the user set as a global shortcut with the desktop portal,
//!   so on Hyprland `hyprctl dispatch global <app>:<id>` runs it even while
//!   the window is hidden. The user sets them once in Discord's Keybinds
//!   settings (any keys); without them these fail and say so.
//! - `set_app_visible` has nothing left to do where the hidden-video patch
//!   keeps video running.

use std::{
   process::{
      Command,
      Stdio,
   },
   time::Duration,
};

use phoenix_runtime::{
   discord::DiscordError,
   voice_self,
};

/// The portal app id Discord registers its keybinds under.
const APP: &str = "com.discord.libdiscord";
/// How long a toggle waits for the client's own Voice State Update.
const TOGGLED: Duration = Duration::from_secs(2);

/// The commands answered here, for `hello`.
const ANSWERED: &[&str] = &[
   "hello",
   "voice_state",
   "toggle_self_mute",
   "toggle_self_deaf",
   "set_self_mute_deaf",
   "set_app_visible",
];

/// Runs `name` with `request` (`{"type": name, ...args}`) as the account in
/// front, or as the signed-in `account` when given, and never as another.
pub fn run(account: Option<&str>, name: &str, request: &str) -> Result<String, DiscordError> {
   let failed = |message: &str| {
      DiscordError::Command {
         name:    name.to_owned(),
         message: message.to_owned(),
      }
   };
   let user = match account {
      Some(account) => Some(account.parse::<u64>().map_err(|_| failed("bad account id"))?),
      None => None,
   };
   let args = serde_json::from_str::<serde_json::Value>(request).unwrap_or_default();
   let value = match name {
      "hello" => {
         serde_json::json!({
            "commands": ANSWERED,
            "library_version": "sunbird compat (no command layer)",
            "protocol_version": 0,
         })
      },
      "voice_state" => voice(user),
      "toggle_self_mute" => {
         acting_as_front(user).map_err(|err| failed(err))?;
         press("Toggle Mute").map_err(|err| failed(&err))?;
         voice(user)
      },
      "toggle_self_deaf" => {
         acting_as_front(user).map_err(|err| failed(err))?;
         press("Toggle Deafen").map_err(|err| failed(&err))?;
         voice(user)
      },
      "set_self_mute_deaf" => {
         acting_as_front(user).map_err(|err| failed(err))?;
         set_mute_deaf(&args).map_err(|err| failed(&err))?;
         voice(user)
      },
      "set_app_visible" if crate::hidden_video_on() => serde_json::Value::Null,
      _ => return Err(failed("not in this Discord build (it has no command layer)")),
   };
   Ok(serde_json::json!({ "ok": value }).to_string())
}

/// Whether commands are safe to run here: every command runs through this
/// layer, which answers it without Discord's runner or fails, and never
/// leaves a task half started.
pub const fn in_runtime() -> bool {
   true
}

fn voice(user: Option<u64>) -> serde_json::Value {
   serde_json::to_value(voice_self::state_of(user)).unwrap_or_default()
}

/// Keybinds act on the window's account, so only it may toggle.
fn acting_as_front(user: Option<u64>) -> Result<(), &'static str> {
   let front = match phoenix_runtime::platform().map(|platform| platform.front_account()) {
      Some(phoenix_runtime::account::FrontAccount::User(id)) => Some(id),
      _ => None,
   };
   match user {
      Some(user) if Some(user) != front => Err("only the account in front can toggle its voice"),
      _ => Ok(()),
   }
}

/// Sets self mute and deafen as `args` asks (`mute`, `deaf`, each optional),
/// pressing each keybind whose state differs. Deafen first: undeafening
/// also restores the mute Discord had before.
fn set_mute_deaf(args: &serde_json::Value) -> Result<(), String> {
   let want = |key: &str| args.get(key).and_then(serde_json::Value::as_bool);
   if let Some(deaf) = want("deaf")
      && voice_self::state_of(None).self_deaf != deaf
   {
      press("Toggle Deafen")?;
   }
   if let Some(mute) = want("mute")
      && voice_self::state_of(None).self_mute != mute
   {
      press("Toggle Mute")?;
   }
   Ok(())
}

/// Presses the keybind Discord registered with the portal as `label`, and
/// waits up to [`TOGGLED`] for the voice state it changes.
fn press(label: &str) -> Result<(), String> {
   let listed = hyprctl(&["globalshortcuts"])?;
   let id = shortcut_id(&listed, label).ok_or_else(|| {
      format!(
         "no \"{label}\" keybind: set one in Discord's Keybinds settings (any keys) so the \
          desktop can press it"
      )
   })?;
   let seen = voice_self::generation();
   let pressed = hyprctl(&["dispatch", "global", &format!("{APP}:{id}")])?;
   if pressed.trim() != "ok" {
      return Err(format!("hyprctl: {}", pressed.trim()));
   }
   if !voice_self::wait_change(seen, TOGGLED) {
      log::info!("compat: pressed {label}, no voice state change seen (not in a call?)");
   }
   Ok(())
}

/// The shortcut id of `label` in `hyprctl globalshortcuts` output, whose
/// lines read `<app>:<id> -> <label>`.
fn shortcut_id<'a>(listed: &'a str, label: &str) -> Option<&'a str> {
   listed.lines().find_map(|line| {
      let (name, description) = line.split_once(" -> ")?;
      let id = name.strip_prefix(APP)?.strip_prefix(':')?;
      (description.trim().eq_ignore_ascii_case(label) && !id.is_empty()).then_some(id)
   })
}

fn hyprctl(args: &[&str]) -> Result<String, String> {
   let output = Command::new("hyprctl")
      .args(args)
      .stdin(Stdio::null())
      .output()
      .map_err(|err| format!("hyprctl: {err} (global shortcuts need Hyprland)"))?;
   if !output.status.success() {
      return Err(format!("hyprctl {}: {}", args[0], output.status));
   }
   Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn finds_a_keybind_by_its_label() {
      let listed = "omarchy:menu.root -> Toggle the root menu\n\
                    com.discord.libdiscord:CTRL+grave -> Open Soundboard (Hold)\n\
                    com.discord.libdiscord:CTRL+SHIFT+ALT+M -> Toggle Mute\n\
                    other:CTRL+SHIFT+ALT+D -> Toggle Deafen\n";
      assert_eq!(shortcut_id(listed, "Toggle Mute"), Some("CTRL+SHIFT+ALT+M"));
      assert_eq!(shortcut_id(listed, "toggle mute"), Some("CTRL+SHIFT+ALT+M"));
      assert_eq!(shortcut_id(listed, "Toggle Deafen"), None);
      assert_eq!(shortcut_id(listed, "Open Soundboard (Hold)"), Some("CTRL+grave"));
   }
}
