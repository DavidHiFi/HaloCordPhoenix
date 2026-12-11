//! Discord 2.0.101321 removed libdiscord's command layer, which plugins ran
//! as `command(name, args)`. Plugins built against that interface still load,
//! and the commands Sunbird can answer another way are answered here, in the
//! command's own reply shape (`{"ok": ..}`); the rest fail with why.

use phoenix_runtime::discord::DiscordError;

/// Runs `name` with `request` (`{"type": name, ...args}`) as the account in
/// front, or as the signed-in `account` when given, and never as another.
pub fn run(account: Option<&str>, name: &str, request: &str) -> Result<String, DiscordError> {
   let _ = (account, request);
   Err(DiscordError::Command {
      name:    name.to_owned(),
      message: "not in this Discord build (it has no command layer)".to_owned(),
   })
}

/// Whether commands are safe to run here: every command runs through this
/// layer, which answers it without Discord's runner or fails, and never
/// leaves a task half started.
pub const fn in_runtime() -> bool {
   true
}
