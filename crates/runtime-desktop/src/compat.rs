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
   sync::{
      Mutex,
      TryLockError,
   },
   time::{
      Duration,
      Instant,
   },
};

use phoenix_runtime::{
   discord::DiscordError,
   voice_self,
};

/// The portal app id Discord registers its keybinds under.
const APP: &str = "com.discord.libdiscord";
/// How long a toggle may take in all, when its caller set no shorter wait.
const TOGGLED: Duration = Duration::from_secs(2);

/// Held for a whole toggle (read the state, press, see the change), so two
/// requests for the same state never press twice.
static PRESSING: Mutex<()> = Mutex::new(());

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
      Some(account) => {
         let id = account.parse::<u64>().map_err(|_| failed("bad account id"))?;
         // Only a login Discord still holds: a signed-out account answers nothing.
         if crate::clients::signed_in_credentials_of(account).is_empty() {
            return Err(failed("that account is not signed in here"));
         }
         Some(id)
      },
      None => None,
   };
   let deadline = Instant::now()
      + phoenix_runtime::discord::command_wait().map_or(TOGGLED, |wait| wait.min(TOGGLED));
   let args = serde_json::from_str::<serde_json::Value>(request).unwrap_or_default();
   let value = match name {
      "hello" => {
         serde_json::json!({
            "commands": ANSWERED,
            "library_version": "sunbird compat (no command layer)",
            "protocol_version": 0,
         })
      },
      "voice_state" => voice_self::state_of(user).reply(),
      "toggle_self_mute" | "toggle_self_deaf" | "set_self_mute_deaf" => {
         let _pressing = pressing(deadline).map_err(|err| failed(err))?;
         let acting = match name {
            "toggle_self_mute" => press(user, "Toggle Mute", deadline).map(|(who, _)| who),
            "toggle_self_deaf" => press(user, "Toggle Deafen", deadline).map(|(who, _)| who),
            _ => set_mute_deaf(user, &args, deadline),
         }
         .map_err(|err| failed(&err))?;
         voice_self::state_of(Some(acting)).reply()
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

/// Until when toggles wait: a press in a call that Discord had not confirmed
/// by its deadline may still land, and a second press read from the old state
/// would undo it.
static UNCONFIRMED_UNTIL: Mutex<Option<Instant>> = Mutex::new(None);
/// How long an unconfirmed press holds the next one back.
const UNCONFIRMED_HOLD: Duration = Duration::from_secs(3);

fn pressing(deadline: Instant) -> Result<std::sync::MutexGuard<'static, ()>, &'static str> {
   loop {
      let held = UNCONFIRMED_UNTIL
         .lock()
         .unwrap_or_else(std::sync::PoisonError::into_inner)
         .is_some_and(|until| Instant::now() < until);
      if !held {
         match PRESSING.try_lock() {
            Ok(guard) => return Ok(guard),
            Err(TryLockError::Poisoned(poisoned)) => return Ok(poisoned.into_inner()),
            Err(TryLockError::WouldBlock) => {},
         }
      }
      if Instant::now() >= deadline {
         return Err(if held {
            "Discord has not confirmed the last toggle yet"
         } else {
            "another toggle is still running"
         });
      }
      std::thread::sleep(Duration::from_millis(10));
   }
}

/// The account in front right now.
fn front() -> Option<u64> {
   match phoenix_runtime::platform().map(|platform| platform.front_account()) {
      Some(phoenix_runtime::account::FrontAccount::User(id)) => Some(id),
      _ => None,
   }
}

/// Sets self mute and deafen as `args` asks (`mute`, `deaf`, each optional),
/// pressing each keybind whose state differs, deafen first (undeafening also
/// restores the mute Discord had before). Only in a call, where the state is
/// known from the gateway, and each press must be confirmed by the account's
/// own voice state; returns the account that was in front.
fn set_mute_deaf(user: Option<u64>, args: &serde_json::Value, deadline: Instant) -> Result<u64, String> {
   let want = |key: &str| args.get(key).and_then(serde_json::Value::as_bool);
   let mut acting = user.or_else(front).ok_or("no account in front")?;
   let state = voice_self::state_of(Some(acting));
   if state.channel_id.is_none() {
      return Err("not in a call, so the mute state can't be read".to_owned());
   }
   let unconfirmed = |label: &str| format!("Discord did not confirm {label} in time");
   if let Some(deaf) = want("deaf")
      && state.self_deaf != deaf
   {
      let (who, now) = press(Some(acting), "Toggle Deafen", deadline)?;
      acting = who;
      if now.is_none_or(|now| now.self_deaf != deaf) {
         return Err(unconfirmed("Toggle Deafen"));
      }
   }
   if let Some(mute) = want("mute")
      && voice_self::state_of(Some(acting)).self_mute != mute
   {
      let (who, now) = press(Some(acting), "Toggle Mute", deadline)?;
      acting = who;
      if now.is_none_or(|now| now.self_mute != mute) {
         return Err(unconfirmed("Toggle Mute"));
      }
   }
   Ok(acting)
}

/// Presses the keybind Discord registered with the portal as `label`, and
/// waits until `deadline` for the acting account's own voice state to change.
/// Keybinds act on the window's account: the account in front is read right
/// before the press, and when `user` is given it must be that one. Returns
/// who was in front and their state once it changed (`None`: not seen in
/// time, and in a call further toggles wait [`UNCONFIRMED_HOLD`]).
fn press(
   user: Option<u64>,
   label: &str,
   deadline: Instant,
) -> Result<(u64, Option<voice_self::OwnVoice>), String> {
   let listed = hyprctl(&["globalshortcuts"], deadline)?;
   let id = shortcut_id(&listed, label).ok_or_else(|| {
      format!(
         "no \"{label}\" keybind: set one in Discord's Keybinds settings (any keys) so the \
          desktop can press it"
      )
   })?;
   let acting = front().ok_or("no account in front")?;
   if user.is_some_and(|user| user != acting) {
      return Err("only the account in front can toggle its voice".to_owned());
   }
   let before = voice_self::state_of(Some(acting));
   let pressed = hyprctl(&["dispatch", "global", &format!("{APP}:{id}")], deadline)?;
   if pressed.trim() != "ok" {
      return Err(format!("hyprctl: {}", pressed.trim()));
   }
   let now = voice_self::wait_user_change(acting, &before, deadline);
   if now.is_none() {
      log::info!("compat: pressed {label}, no change to the account's voice state seen in time");
      if before.channel_id.is_some() {
         *UNCONFIRMED_UNTIL
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(Instant::now() + UNCONFIRMED_HOLD);
      }
   }
   Ok((acting, now))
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

/// Runs `hyprctl` with `args` (no shell), killed at `deadline`. Its output
/// is read on its own thread meanwhile, so a long listing never fills the
/// pipe and stalls it.
fn hyprctl(args: &[&str], deadline: Instant) -> Result<String, String> {
   use std::io::Read as _;
   let mut child = Command::new("hyprctl")
      .args(args)
      .stdin(Stdio::null())
      .stdout(Stdio::piped())
      .stderr(Stdio::null())
      .spawn()
      .map_err(|err| format!("hyprctl: {err} (global shortcuts need Hyprland)"))?;
   let mut stdout = child.stdout.take().ok_or("hyprctl: no output pipe")?;
   let reader = std::thread::spawn(move || {
      let mut bytes = Vec::new();
      // At most 1 MiB: a listing is a few kilobytes.
      let _ = stdout.by_ref().take(1 << 20).read_to_end(&mut bytes);
      bytes
   });
   let status = loop {
      match child.try_wait() {
         Ok(Some(status)) => break status,
         Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(5)),
         Ok(None) | Err(_) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("hyprctl {} took too long", args[0]));
         },
      }
   };
   let bytes = reader.join().unwrap_or_default();
   if !status.success() {
      return Err(format!("hyprctl {}: {status}", args[0]));
   }
   Ok(String::from_utf8_lossy(&bytes).into_owned())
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
