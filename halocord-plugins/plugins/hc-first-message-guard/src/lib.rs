mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::messages_handler::Verdict;
use logic::{
   Guard,
   Step,
};
use sunbird::plugin::{
   host::now,
   messages::{
      SendHook,
      hook_send,
   },
   types::Place,
   ui::{
      insert_composer,
      toast,
   },
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "sameText",
      title = "Same text only",
      description = "Only a second send of the same text goes out. Off lets any second send through",
      default = true
   )]
   same_text: bool,
   #[setting(
      key = "window",
      title = "Seconds to confirm",
      description = "How long the second send has before the message is held again. 0 waits forever",
      default = 60.0
   )]
   window:    f64,
   #[setting(
      key = "servers",
      title = "Guard server channels",
      description = "Hold the first message in server channels",
      default = true
   )]
   servers:   bool,
   #[setting(
      key = "dms",
      title = "Guard DMs",
      description = "Hold the first message in direct and group messages",
      default = true
   )]
   dms:       bool,
   #[setting(
      key = "restore",
      title = "Put the text back",
      description = "Put the held message back in the message box so one Enter sends it",
      default = true
   )]
   restore:   bool,
   #[setting(
      key = "note",
      title = "Note",
      description = "What the toast says when a first message is held. Empty for no toast",
      default = "First message in this channel. Send it again to confirm."
   )]
   note:      String,
}

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {
   Send,
}

thread_local! {
   static HOOK: RefCell<Option<SendHook>> = const { RefCell::new(None) };
   static GUARD: RefCell<Guard> = RefCell::new(Guard::default());
}

#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped to a day first")]
fn window_ms(seconds: f64) -> u64 {
   if !seconds.is_finite() || seconds <= 0.0 {
      return 0;
   }
   (seconds.min(86_400.0) * 1000.0) as u64
}

struct FirstMessageGuard;

#[sunbird_sdk::plugin(
   tags: Hook,
   settings: Options,
   grants: [messages],
   description: "Holds your first message in a new channel until you send it a second time",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for FirstMessageGuard {
   async fn init() -> Result<(), String> {
      HOOK.set(Some(hook_send(Hook::Send.into())));
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, _settings: Options) {
      GUARD.with_borrow_mut(Guard::reset);
   }

   fn send(_tag: Hook, text: String, place: Place) -> Verdict {
      let Some(channel) = place.channel else {
         return Verdict::Keep;
      };
      let options = Options::load();
      let guarded = if place.guild.is_some() { options.servers } else { options.dms };
      if !guarded || text.trim().is_empty() {
         return Verdict::Keep;
      }
      let window = window_ms(options.window);
      let step = GUARD.with_borrow_mut(|guard| guard.decide(channel, &text, options.same_text, now(), window));
      match step {
         Step::Send => Verdict::Keep,
         Step::Hold => {
            if !options.note.trim().is_empty() {
               toast(&options.note);
            }
            if options.restore {
               let _ = insert_composer(&text);
            }
            Verdict::Drop
         },
      }
   }
}
