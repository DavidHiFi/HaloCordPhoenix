//! Plugin `command` and `command-as` requests. Discord 2.0.101321 dropped
//! libdiscord's named-command runner, so only HaloCord's own asks answer
//! here: a video source pick ([`crate::video_source`]) and an announced
//! stream ([`crate::announced_stream`]). Anything else is
//! [`Error::Unavailable`], which plugins see as "no commands".

#[derive(Debug)]
pub enum Error {
   /// Discord has no command runner for this ask.
   Unavailable,
   /// No client is signed in as the account asked for.
   NoAccount,
}

/// Whether Discord's own command runner takes plugin commands. Its command
/// layer is gone, so never.
pub const fn in_runtime() -> bool {
   false
}

/// HaloCord's own asks, which need no Discord command runner.
fn own(request: &str) -> Option<Result<String, Error>> {
   if let Some(asked) = crate::video_source::parse(request) {
      return Some(asked.and_then(|asked| crate::video_source::set(&asked)));
   }
   crate::announced_stream::parse(request).map(|asked| asked.and_then(crate::announced_stream::set))
}

/// Runs `request` (`{"type": name, ...args}`) as the account in front.
pub fn run(request: &str) -> Result<String, Error> {
   own(request).unwrap_or(Err(Error::Unavailable))
}

/// Runs `request` as the signed-in account `user`, and never another's or a
/// login signed out.
pub fn run_as(user: &str, request: &str) -> Result<String, Error> {
   if let Some(answer) = own(request) {
      return answer;
   }
   if crate::clients::signed_in_credentials_of(user).is_empty() {
      return Err(Error::NoAccount);
   }
   Err(Error::Unavailable)
}
