//! The Stream Deck can read the two display switches and the real mic guard
//! in this process. Changes never need a trip through a Discord voice event.

use std::{
   collections::BTreeMap,
   sync::{
      Arc,
      Mutex,
      atomic::{
         AtomicU64,
         Ordering,
      },
   },
};

use super::{
   Chosen,
   Host,
   Lifecycle,
   Session,
   bindings::sunbird::plugin::settings,
   lock,
};

const VOICE: &str = "hc-fake-voice";
const MUTE: &str = "fakeMute";
const DEAF: &str = "fakeDeafen";
const CUT: &str = "cutMicTransmission";

// Use a distinct lifetime for each loaded copy. An old guest may finish
// a callback after reload, but can never acknowledge the new guest's mic.
static NEXT: AtomicU64 = AtomicU64::new(1);

fn serial() -> u64 {
   NEXT.fetch_add(1, Ordering::Relaxed)
}

pub(super) struct Switches {
   revisions:   [u64; 3],
   revision:    u64,
   guard:       u64,
   cut_pending: bool,
}

const CUT_INDEX: usize = 2;

fn index(key: &str) -> Option<usize> {
   match key {
      MUTE => Some(0),
      DEAF => Some(1),
      CUT => Some(CUT_INDEX),
      _ => None,
   }
}

impl Switches {
   fn new() -> Self {
      let start = serial();
      Self {
         revisions:   [start; 3],
         revision:    start,
         guard:       start,
         cut_pending: false,
      }
   }

   // Called while the plugin's chosen-value lock is held. Publish only
   // after queue admission. A failed queue keeps the previous choice.
   fn change(&mut self, slot: usize, applied: bool, enqueue: impl FnOnce(u64) -> bool) -> bool {
      let next = serial();
      if !enqueue(next) {
         return false;
      }
      self.revision = next;
      self.revisions[slot] = next;
      if slot == CUT_INDEX {
         self.guard = next;
         self.cut_pending = !applied;
      }
      true
   }

   fn confirm(&mut self, slot: usize, revision: u64) {
      if slot == CUT_INDEX && self.revisions[slot] == revision {
         self.cut_pending = false;
      }
   }

   fn apply_to(&self, view: &mut Snapshot) {
      view.cut_mic |= self.cut_pending;
      view.revision = self.revision;
      view.guard = self.guard;
   }
}

pub(super) type Local = Arc<Mutex<Switches>>;

pub(super) fn new_session(plugin: &str) -> Option<Local> {
   (plugin == VOICE).then(|| Arc::new(Mutex::new(Switches::new())))
}

pub(super) struct Ticket {
   state:    Local,
   slot:     usize,
   revision: u64,
}

impl Ticket {
   pub(super) fn current(&self) -> bool {
      lock(&self.state).revisions[self.slot] == self.revision
   }

   pub(super) fn confirm(self) {
      lock(&self.state).confirm(self.slot, self.revision);
   }
}

fn commit_guest(
   active: &Local,
   owner: &Local,
   values: &mut BTreeMap<String, Chosen>,
   key: String,
   change: Option<Chosen>,
) -> bool {
   let Some(slot) = index(&key) else {
      return false;
   };
   if !Arc::ptr_eq(active, owner) {
      return false;
   }
   // The guest changes its own switch before persisting it.
   lock(active).change(slot, true, |_| true);
   if let Some(value) = change {
      values.insert(key, value);
   } else {
      values.remove(&key);
   }
   true
}

pub(super) fn guest_write(
   session: &std::sync::Weak<Session>,
   key: String,
   value: Option<Chosen>,
) -> bool {
   let (Some(host), Some(owner)) = (super::host(), session.upgrade()) else {
      return false;
   };
   // A replacement shares the saved values, even while its guest is
   // starting. Match its live session and write under the same locks as
   // the panel, so a callback finishing during reload cannot overwrite it.
   let registry = lock(&host.plugins);
   let Some(plugin) = registry.get(VOICE) else {
      return false;
   };
   let lifecycle = lock(&plugin.state);
   let Lifecycle::Running {
      session: active, ..
   } = &*lifecycle
   else {
      return false;
   };
   let (Some(now), Some(caller)) = (&active.voice, &owner.voice) else {
      return false;
   };
   let mut chosen = lock(&plugin.shared.chosen);
   commit_guest(now, caller, &mut chosen, key, value)
}

fn enqueue(session: &Arc<Session>, key: &str, value: Chosen) -> bool {
   let (Some(state), Some(slot)) = (&session.voice, index(key)) else {
      return false;
   };
   lock(state).change(slot, false, |revision| {
      let ticket = Ticket {
         state: Arc::clone(state),
         slot,
         revision,
      };
      session.try_run(Host::setting_notification(
         key.to_owned(),
         value,
         Some(ticket),
      ))
   })
}

pub(super) fn is_switch(name: &str, key: &str) -> bool {
   name == VOICE && index(key).is_some()
}

pub(super) fn panel(host: &Host, key: &str, value: Chosen) -> bool {
   if !matches!(value, Chosen::Switch(_)) {
      return false;
   }
   let registry = lock(&host.plugins);
   let Some(plugin) = registry.get(VOICE) else {
      return false;
   };
   let state = lock(&plugin.state);
   let mut chosen = lock(&plugin.shared.chosen);
   if let Lifecycle::Running { session, ready, .. } = &*state
      && (!ready.load(Ordering::Acquire) || !enqueue(session, key, value.clone()))
   {
      return false;
   }
   // An inactive guest reads the choice from this map during init.
   chosen.insert(key.to_owned(), value);
   true
}

pub(crate) struct Snapshot {
   pub(crate) status:   &'static str,
   pub(crate) mute:     bool,
   pub(crate) deafen:   bool,
   pub(crate) cut_mic:  bool,
   pub(crate) guard:    u64,
   pub(crate) revision: u64,
}

impl Snapshot {
   fn inactive(status: &'static str) -> Self {
      Self {
         status,
         mute: false,
         deafen: false,
         cut_mic: false,
         guard: NEXT.load(Ordering::Relaxed),
         revision: 0,
      }
   }

   fn read(
      values: &BTreeMap<String, Chosen>,
      mut default: impl FnMut(&str) -> Option<bool>,
   ) -> Option<Self> {
      let mut switch = |key| {
         let fallback = default(key)?;
         match values.get(key) {
            None => Some(fallback),
            Some(Chosen::Switch(value)) => Some(*value),
            _ => None,
         }
      };
      Some(Self {
         mute: switch(MUTE)?,
         deafen: switch(DEAF)?,
         cut_mic: switch(CUT)?,
         ..Self::inactive("ready")
      })
   }

   fn requested_key(&self, kind: &str, revision: &str) -> Option<&'static str> {
      if self.status != "ready" || revision.parse::<u64>().ok() != Some(self.revision) {
         return None;
      }
      match kind {
         "mute" => Some(MUTE),
         "deafen" => Some(DEAF),
         _ => None,
      }
   }
}

fn access(request: Option<(&str, bool, &str)>) -> Option<Snapshot> {
   let host = super::host()?;
   // Lock in the host's existing registration order. Do not let a replaced
   // plugin accept a request for the session that superseded it.
   let registry = lock(&host.plugins);
   let Some(plugin) = registry.get(VOICE) else {
      return request.is_none().then(|| Snapshot::inactive("off"));
   };
   if plugin.user_path.is_some() {
      return None;
   }
   let state = lock(&plugin.state);
   let session = match &*state {
      Lifecycle::Running { session, ready, .. } if ready.load(Ordering::Acquire) => session,
      Lifecycle::Off if request.is_none() => return Some(Snapshot::inactive("off")),
      _ => return None,
   };
   let mut values = lock(&plugin.shared.chosen);
   let specs = lock(&plugin.shared.specs);
   let mut snapshot = Snapshot::read(&values, |key| {
      match &specs.iter().find(|spec| spec.key == key)?.kind {
         settings::Kind::Switch(switch) => Some(switch.default),
         _ => None,
      }
   })?;
   drop(specs);
   lock(session.voice.as_ref()?).apply_to(&mut snapshot);
   if let Some((kind, enabled, expected)) = request {
      let key = snapshot.requested_key(kind, expected)?;
      let next = Chosen::Switch(enabled);
      if !enqueue(session, key, next.clone()) {
         return None;
      }
      values.insert(key.to_owned(), next);
   }
   Some(snapshot)
}

pub(crate) fn read() -> Snapshot {
   access(None).unwrap_or_else(|| Snapshot::inactive("unavailable"))
}

pub(crate) fn set(kind: &str, enabled: bool, expected: &str) -> bool {
   if access(Some((kind, enabled, expected))).is_none() {
      return false;
   }
   crate::saving::request(true);
   true
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn reads_only_switches_with_known_defaults_and_never_writes_the_real_mic() {
      let values = BTreeMap::from([(MUTE.to_owned(), Chosen::Switch(true))]);
      let view = Snapshot::read(&values, |key| Some(key == CUT)).unwrap();
      let revision = view.revision.to_string();
      assert!(view.mute && view.cut_mic && !view.deafen);
      assert_eq!(view.requested_key("deafen", &revision), Some(DEAF));
      assert_eq!(view.requested_key("mute", &revision), Some(MUTE));
      for key in ["cutmic", CUT, "camera", "game", ""] {
         assert_eq!(view.requested_key(key, &revision), None);
      }
      assert_eq!(view.requested_key("mute", "invalid"), None);
      assert_eq!(
         view.requested_key("mute", &view.revision.wrapping_add(1).to_string()),
         None
      );
      assert!(Snapshot::read(&values, |key| (key != CUT).then_some(false)).is_none());
      assert!(
         Snapshot::read(
            &BTreeMap::from([(CUT.to_owned(), Chosen::Number(1.0))]),
            |_| Some(false)
         )
         .is_none()
      );
      assert!(
         Snapshot::inactive("off")
            .requested_key("mute", &revision)
            .is_none()
      );
   }

   #[test]
   fn release_waits_for_the_exact_cut_callback_and_ignores_display_changes() {
      let mut state = Switches::new();
      let initial = state.guard;
      assert!(state.change(0, false, |_| true));
      assert_eq!(state.guard, initial);
      assert!(state.change(CUT_INDEX, false, |_| true));
      let on = state.guard;
      assert!(state.change(CUT_INDEX, false, |_| true));
      let off = state.guard;
      assert_ne!(initial, off);
      assert_ne!(on, off);
      state.confirm(CUT_INDEX, on);
      let mut view = Snapshot::inactive("ready");
      state.apply_to(&mut view);
      assert!(view.cut_mic);
      state.change(1, false, |_| true);
      state.confirm(1, state.revision);
      assert!(state.cut_pending);
      state.confirm(CUT_INDEX, off);
      let mut view = Snapshot::inactive("ready");
      state.apply_to(&mut view);
      assert!(!view.cut_mic);
      assert_eq!(view.guard, off);
      view.cut_mic = true;
      state.apply_to(&mut view);
      assert!(view.cut_mic);
   }

   #[test]
   fn retired_guest_cannot_set_or_clear_the_new_guests_guard() {
      let old = new_session(VOICE).unwrap();
      let active = new_session(VOICE).unwrap();
      let mut settings = BTreeMap::from([(CUT.to_owned(), Chosen::Switch(false))]);
      let guard = lock(&active).guard;
      for change in [Some(Chosen::Switch(true)), None] {
         assert!(!commit_guest(
            &active,
            &old,
            &mut settings,
            CUT.into(),
            change
         ));
         assert_eq!(settings.get(CUT), Some(&Chosen::Switch(false)));
         assert_eq!(lock(&active).guard, guard);
      }
      assert!(commit_guest(
         &active,
         &active,
         &mut settings,
         CUT.into(),
         Some(Chosen::Switch(true))
      ));
      assert_eq!(settings.get(CUT), Some(&Chosen::Switch(true)));
      assert_ne!(lock(&active).guard, guard);
   }

   #[test]
   fn full_queue_preserves_the_previous_choice_and_guard() {
      let mut state = Switches::new();
      state.change(CUT_INDEX, true, |_| true);
      let before = state.guard;
      assert!(!state.change(CUT_INDEX, false, |_| false));
      assert_eq!(state.revision, before);
      assert_eq!(state.guard, before);
      assert!(!state.cut_pending);
      state.change(CUT_INDEX, false, |_| true);
      assert!(state.cut_pending);
      assert!(!state.change(CUT_INDEX, false, |_| false));
      assert!(state.cut_pending);
   }

   #[test]
   fn same_key_aba_invalidates_old_jobs_even_when_the_value_matches() {
      assert!(new_session("other").is_none());
      let state = new_session(VOICE).unwrap();
      let ticket = |slot| {
         let mut switches = lock(&state);
         switches.change(slot, false, |_| true);
         Ticket {
            state: Arc::clone(&state),
            slot,
            revision: switches.revision,
         }
      };
      let old = ticket(0);
      let deaf = ticket(1);
      assert!(old.current());
      ticket(0);
      let last = ticket(0);
      assert!(!old.current());
      assert!(last.current() && deaf.current());
      let cut = ticket(CUT_INDEX);
      let replacement = new_session(VOICE).unwrap();
      lock(&replacement).change(CUT_INDEX, false, |_| true);
      cut.confirm();
      assert!(!lock(&state).cut_pending);
      assert!(lock(&replacement).cut_pending);
      let other = ticket(CUT_INDEX);
      lock(&state).change(CUT_INDEX, true, |_| true);
      assert!(!other.current());
      assert!(!lock(&state).cut_pending);
   }
}
