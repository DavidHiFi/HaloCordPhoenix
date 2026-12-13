//! `messages.hook-notifications`: the text of Discord's desktop notifications,
//! for wasm plugins.

use std::{
   sync::{
      Mutex,
      Weak,
      mpsc,
   },
   time::{
      Duration,
      Instant,
   },
};

use wasmtime::component::Resource;

use crate::{
   NotificationText,
   wasm::{
      Guest,
      bindings::{
         exports::sunbird::plugin::notification_handler,
         sunbird::plugin::messages,
      },
      imports::next_id,
      lock,
      session::Session,
   },
};

struct Hook {
   id:      u64,
   session: Weak<Session>,
   tag:     u32,
}

static HOOKS: Mutex<Vec<Hook>> = Mutex::new(Vec::new());

/// A `messages.notification-hook`, which stops its calls once dropped.
pub struct NotificationHook(u64);

impl Drop for NotificationHook {
   fn drop(&mut self) {
      lock(&HOOKS).retain(|hook| hook.id != self.0);
   }
}

impl Guest {
   pub(crate) fn hook_notification_text(
      &mut self,
      tag: u32,
   ) -> wasmtime::Result<Resource<NotificationHook>> {
      let id = next_id();
      lock(&HOOKS).push(Hook {
         id,
         session: self.session.clone(),
         tag,
      });
      let hook = self.table.push(NotificationHook(id))?;
      if let Some(platform) = crate::platform() {
         platform.hook_notifications();
      }
      Ok(hook)
   }
}

impl messages::HostNotificationHook for Guest {
   fn drop(&mut self, hook: Resource<NotificationHook>) -> wasmtime::Result<()> {
      self.table.delete(hook)?;
      Ok(())
   }
}

/// Whether a plugin asks about notifications.
#[must_use]
pub fn hooked() -> bool {
   !lock(&HOOKS).is_empty()
}

/// What a plugin shows in place of `text`, the first one hooked before the
/// others. The plugins are asked together and have `wait` between them, so a
/// slow one costs no more than that.
#[must_use]
#[expect(
   clippy::needless_collect,
   reason = "the lock is let go first, and every plugin is asked before the first answer"
)]
pub fn rewrite(text: &NotificationText, ids: &[u64], wait: Duration) -> Option<NotificationText> {
   let until = Instant::now() + wait;
   let hooks = lock(&HOOKS)
      .iter()
      .map(|hook| (hook.session.clone(), hook.tag))
      .collect::<Vec<_>>();
   let asked = hooks
      .into_iter()
      .filter_map(|(session, tag)| {
         let (answer, answered) = mpsc::channel();
         let text = notification_handler::NotificationText {
            title: text.title.clone(),
            body:  text.body.clone(),
         };
         let ids = ids.to_vec();
         session.upgrade()?.run(Box::new(move |accessor, exports| {
            Box::pin(async move {
               if let Some(handler) = exports.notifications.as_ref() {
                  let text = handler
                     .call_on_notification(accessor, tag, text, ids)
                     .await?;
                  // Fails once the wait is over, and the answer is too late.
                  let _ = answer.send(text);
               }
               Ok(())
            })
         }));
         Some(answered)
      })
      .collect::<Vec<_>>();
   asked.into_iter().find_map(|answered| {
      let left = until.saturating_duration_since(Instant::now());
      let text = answered.recv_timeout(left).ok()??;
      Some(NotificationText {
         title: text.title,
         body:  text.body,
      })
   })
}
