//! Streamer Mode's own setter and getter, for the `streamer-mode` tweak.
//!
//! Streamer Mode is a local setting of the desktop app (a GPUI global saved
//! under `desktop.streamer_mode`), not one of the synced user settings, so no
//! libdiscord command changes it. Every change goes through one app-level
//! setter, `set(enabled: bool, automatic: bool, cx: &mut App)`: the Toggle
//! Streamer Mode key calls it as `set(!get(cx), false, cx)`, and Auto Streamer
//! Mode as `set(on, true, cx)`. The setter reads the old value, stores the new
//! one, shows the notice, saves it and ends by reporting the
//! `streamer_mode_toggle` analytics event through a small wrapper. A window
//! variant of the setter reports through the same wrapper and is called by
//! the setter itself, which tells the two apart.

use crate::{
   Found,
   index::{
      Index,
      op::{
         Native,
         Op,
         Step,
      },
   },
};

/// Whether `step` is the `xor` that negates a bool a call returned.
fn negates(step: &Step) -> bool {
   matches!(step.native, Native::X86(iced_x86::Mnemonic::Xor))
}

/// Streamer Mode's app-level setter and getter.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StreamerMode {
   /// `set(enabled, automatic, cx)`.
   pub set: usize,
   /// `get(cx) -> bool`.
   pub get: usize,
}

/// Finds the setter through the analytics event it reports, and the getter
/// through the Toggle Streamer Mode key's `set(!get(cx), ..)`.
pub fn streamer_mode(ix: &Index<'_>) -> Found<StreamerMode> {
   let event = ix
      .literal(b"streamer_mode_toggle")
      .one("the streamer_mode_toggle event")?;
   let wrapper = event
      .callers()
      .one("the streamer_mode_toggle event's caller")?;
   let reporters = wrapper.callers();
   let starts = reporters.iter().map(|func| func.start).collect::<Vec<_>>();
   // The app-level setter calls the window variant; the variant calls neither.
   let setters = reporters
      .iter()
      .filter(|func| {
         func
            .calls()
            .iter()
            .any(|callee| *callee != func.start && starts.contains(callee))
      })
      .collect::<Vec<_>>();
   let [setter] = setters[..] else {
      return Err(format!(
         "{} of the {} streamer_mode_toggle reporters call another one",
         setters.len(),
         starts.len()
      ));
   };
   let setter_calls = setter.calls();
   // The getter: the Toggle Streamer Mode key calls it, negates its bool
   // (`xor al, 1`) and calls the setter next, `set(!get(cx), false, cx)`; the
   // setter calls it too, to read the old value. (Auto Streamer Mode calls a
   // flag accessor just before the setter instead, whose pointer it writes
   // through rather than negates.)
   let mut getters = Vec::new();
   for caller in ix.funcs(ix.call_sites(setter.start)).iter() {
      let steps = caller.steps();
      for (at, step) in steps.iter().enumerate() {
         let Op::Call(candidate) = step.op else {
            continue;
         };
         if candidate == setter.start || !setter_calls.contains(&candidate) {
            continue;
         }
         let negated = steps
            .get(at + 1)
            .is_some_and(|next| negates(next));
         let then_set = steps[at + 1..]
            .iter()
            .find_map(|later| if let Op::Call(callee) = later.op { Some(callee) } else { None })
            == Some(setter.start);
         if negated && then_set && !getters.contains(&candidate) {
            getters.push(candidate);
         }
      }
   }
   let [get] = getters[..] else {
      return Err(format!(
         "{:#x}: {} candidate Streamer Mode getters",
         setter.start,
         getters.len()
      ));
   };
   // A getter is small: it reads one global.
   let getter = ix.func(get)?;
   if getter.end - getter.start > 0x200 {
      return Err(format!("{get:#x} is too large to be Streamer Mode's getter"));
   }
   Ok(StreamerMode {
      set: setter.start,
      get,
   })
}
