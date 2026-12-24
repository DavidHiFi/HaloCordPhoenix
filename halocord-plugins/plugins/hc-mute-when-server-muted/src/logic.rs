//! Spots the moment a server mute starts, with no Sunbird calls, so it tests on the host.

/// Whether the account was server muted at the last look.
#[derive(Default)]
pub struct Watch {
   muted: bool,
}

impl Watch {
   /// Records `muted` and says whether it has just started, so unmuting yourself on purpose
   /// during a server mute is left alone.
   pub fn muted_now(&mut self, muted: bool) -> bool {
      !std::mem::replace(&mut self.muted, muted) && muted
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn fires_once_for_each_mute() {
      let mut watch = Watch::default();
      assert!(!watch.muted_now(false));
      assert!(watch.muted_now(true));
      assert!(!watch.muted_now(true));
      assert!(!watch.muted_now(false));
      assert!(watch.muted_now(true));
   }
}
