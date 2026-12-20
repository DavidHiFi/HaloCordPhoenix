//! One writer per running client. Both window and plugin edits participate in
//! the same restart barrier. No engine callbacks run under the queue lock.
use std::{
   io,
   sync::{
      Arc,
      Condvar,
      Mutex,
      MutexGuard,
      PoisonError,
   },
   time::Duration,
};

#[derive(Default)]
struct Queue {
   wanted:  u64,
   saved:   u64,
   running: bool,
   batches: usize,
   refresh: bool,
   warned:  bool,
   plugins: bool,
   window:  Option<Arc<str>>,
   #[cfg(windows)]
   signal:  Option<(std::fs::File, bool)>,
}

impl Queue {
   fn signal_pending(&mut self) {
      #[cfg(windows)]
      {
         let pending = self.dirty() || self.batches != 0;
         if let Some((file, held)) = &mut self.signal
            && pending != *held
         {
            // Readers only probe the file. Never stall a slider or button.
            let result = if pending {
               file.try_lock_shared().map_err(io::Error::from)
            } else {
               file.unlock()
            };
            match result {
               Ok(()) => *held = pending,
               Err(error) => log::warn!("Cannot signal profile settings activity: {error}"),
            }
         }
      }
   }

   fn dirty(&self) -> bool {
      self.wanted != self.saved
   }

   fn draining(&self) -> bool {
      self.batches != 0 || self.dirty() && self.running
   }

   fn request(&mut self, refresh: bool) {
      self.plugins = true;
      self.refresh |= refresh;
      self.wanted = self.wanted.wrapping_add(1);
      self.signal_pending();
   }

   fn window(&mut self, text: String) {
      self.window = Some(text.into());
      self.wanted = self.wanted.wrapping_add(1);
      self.signal_pending();
   }

   fn start(&mut self) -> bool {
      self.signal_pending();
      if self.running || self.batches != 0 || !self.dirty() {
         return false;
      }
      self.running = true;
      true
   }

   // A write is allowed to overtake neither another request nor the middle
   // of a layout Save (including its rollback).
   fn current(&self, generation: u64) -> bool {
      self.batches == 0 && self.wanted == generation
   }

   fn finish(&mut self, generation: u64, success: bool) -> bool {
      if success {
         self.saved = generation;
         self.warned = false;
         if self.wanted == generation {
            self.window = None;
            self.plugins = false;
         }
      }
      if self.wanted == generation || self.batches != 0 {
         self.running = false;
      }
      self.signal_pending();
      !success && !std::mem::replace(&mut self.warned, true)
   }
}

static QUEUE: std::sync::LazyLock<Mutex<Queue>> = std::sync::LazyLock::new(Mutex::default);
static CHANGED: Condvar = Condvar::new();

fn queue() -> MutexGuard<'static, Queue> {
   QUEUE.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(super) struct Batch;

#[cfg(windows)]
pub(super) fn watch_main(home: &std::path::Path) {
   if halocord_paths::second_client::is_secondary() {
      return;
   }
   match halocord_paths::second_client::save_signal(home) {
      Ok(file) => {
         let mut q = queue();
         q.signal = Some((file, false));
         q.signal_pending();
      },
      Err(reason) => log::warn!("Cannot share pending settings state: {reason}"),
   }
}

pub(super) fn batch() -> Batch {
   let mut q = queue();
   q.batches += 1;
   q.signal_pending();
   Batch
}

impl Drop for Batch {
   fn drop(&mut self) {
      queue().batches -= 1;
      start();
      CHANGED.notify_all();
   }
}

pub(super) fn request(refresh: bool) {
   // Saving safe mode's temporary switches would disable plugins permanently.
   if crate::safe_mode() || crate::state().is_none() {
      return;
   }
   queue().request(refresh);
   start();
}

pub(super) fn window(text: String) -> Batch {
   let batch = batch();
   queue().window(text);
   batch
}

fn report() {
   crate::toast("HaloCord couldn’t save your settings. Check disk space and file permissions.");
}

fn start() {
   if !queue().start() {
      return;
   }
   let spawned = std::thread::Builder::new()
      .name("halocord-settings".to_owned())
      .spawn(run);
   if let Err(error) = spawned {
      let warn = {
         let mut q = queue();
         q.running = false;
         !std::mem::replace(&mut q.warned, true)
      };
      CHANGED.notify_all();
      log::error!("Cannot start settings writer: {error}");
      if warn {
         report();
      }
   }
}

fn save_plugins(generation: u64) -> io::Result<bool> {
   // Drop the JS guard before serialisation, file I/O or callbacks.
   let snapshot = crate::engine()
      .ok_or_else(|| io::Error::other("no settings engine"))?
      .choices_snapshot();
   if !queue().current(generation) {
      return Ok(false);
   }
   let bytes = serde_json::to_vec(&snapshot)?;
   let path = crate::state()
      .ok_or_else(|| io::Error::other("no settings home"))?
      .choices_path();
   if !queue().current(generation) {
      return Ok(false);
   }
   crate::atomic_file::write_if_changed(&path, &bytes)?;
   Ok(true)
}

fn save(generation: u64, plugins: bool, window: Option<&str>) -> io::Result<bool> {
   let window_result = if let Some(text) = window {
      if !queue().current(generation) {
         return Ok(false);
      }
      let state = crate::state().ok_or_else(|| io::Error::other("no settings home"))?;
      crate::atomic_file::write_if_changed(&state.home.join("window.conf"), text.as_bytes())
   } else {
      Ok(())
   };
   // A read-only window file must not prevent saving unrelated plugin edits.
   if plugins && !save_plugins(generation)? {
      return Ok(false);
   }
   window_result.map(|()| true)
}

fn run() {
   loop {
      let (generation, plugins, window) = {
         let mut q = queue();
         if q.batches != 0 || (q.plugins && crate::safe_mode()) {
            q.running = false;
            CHANGED.notify_all();
            return;
         }
         (q.wanted, q.plugins, q.window.clone())
      };
      let result = save(generation, plugins, window.as_deref());
      if matches!(result, Ok(false)) {
         continue;
      }
      if let Err(error) = &result {
         log::error!("Cannot save HaloCord settings: {error}");
      }
      let (warn, refresh, again) = {
         let mut q = queue();
         let warn = q.finish(generation, result.is_ok());
         let refresh = !q.running && q.batches == 0 && std::mem::take(&mut q.refresh);
         (warn, refresh, q.running)
      };
      CHANGED.notify_all();
      if warn {
         report();
      }
      if refresh {
         crate::refresh_settings();
      }
      if !again {
         return;
      }
   }
}

pub(super) fn flush(wait: Duration) -> bool {
   // A previous disk failure is retryable even without another edit.
   start();
   let (q, _) = CHANGED
      .wait_timeout_while(queue(), wait, |q| q.draining())
      .unwrap_or_else(PoisonError::into_inner);
   !q.dirty() && q.batches == 0
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn an_accepted_edit_blocks_restart_even_before_its_first_setter() {
      let mut q = Queue {
         batches: 1,
         ..Queue::default()
      };
      assert!(q.draining());
      assert!(!q.start());
      q.request(true);
      assert!(q.draining());
      q.batches -= 1;
      assert!(q.start());
      assert!(q.draining());
      assert!(!q.finish(q.wanted, true));
      assert!(!q.dirty() && !q.draining());
   }

   #[test]
   fn a_burst_has_one_writer_and_only_the_latest_snapshot_wins() {
      let mut q = Queue::default();
      q.request(false);
      assert!(q.start());
      let stale = q.wanted;
      for _ in 0..125 {
         q.request(true);
         assert!(!q.start());
      }
      assert!(!q.current(stale));
      assert!(!q.finish(stale, true));
      assert!(q.running && q.dirty() && q.refresh);
      assert!(!q.finish(q.wanted, true));
      assert!(!q.running && !q.dirty());
   }

   #[test]
   fn no_snapshot_taken_during_a_panel_save_can_commit() {
      let mut q = Queue::default();
      q.request(false);
      assert!(q.start());
      let older = q.wanted;
      q.batches += 1;
      assert!(!q.current(older));
      for _ in 0..18 {
         q.request(true);
         assert!(!q.current(q.wanted));
      }
      assert!(!q.finish(older, true));
      assert!(!q.start());
      q.batches -= 1;
      assert!(q.start());
      assert!(q.current(q.wanted));
   }

   #[test]
   fn window_edits_use_the_same_restart_barrier_without_requiring_plugins() {
      let mut q = Queue::default();
      assert!(!q.start());
      q.window("shade=10".into());
      assert!(!q.plugins && q.start() && q.draining());
      let early = q.wanted;
      for i in 11..=100 {
         q.window(format!("shade={i}"));
         assert!(!q.start());
      }
      assert!(!q.finish(early, true));
      assert!(q.running && q.draining());
      assert_eq!(q.window.as_deref(), Some("shade=100"));
      q.request(false);
      let current = q.wanted;
      assert!(q.plugins && q.finish(current, false));
      assert_eq!(q.window.as_deref(), Some("shade=100"));
      assert!(q.dirty() && q.start());
      assert!(!q.finish(current, true));
      assert!(!q.draining() && !q.dirty() && !q.plugins && q.window.is_none());
   }

   #[test]
   fn a_plugin_edit_during_a_window_write_and_the_reverse_cannot_clear_the_newer_edit() {
      for window_first in [true, false] {
         let mut q = Queue::default();
         for is_window in [window_first, !window_first] {
            if is_window {
               q.window("strength=45".into());
            } else {
               q.request(true);
            }
            if is_window == window_first {
               assert!(q.start());
            }
         }
         assert!(!q.finish(1, true));
         assert!(q.draining() && q.plugins && q.refresh);
         assert_eq!(q.window.as_deref(), Some("strength=45"));
         assert!(!q.finish(q.wanted, true));
         assert!(!q.dirty() && q.window.is_none());
      }
   }

   #[test]
   #[cfg(windows)]
   fn a_failed_or_incomplete_write_keeps_signalling_busy_to_the_other_clients() {
      let file = std::env::temp_dir().join(format!("hc-pending-{}.lock", std::process::id()));
      let open = || {
         std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&file)
            .unwrap()
      };
      let mut q = Queue {
         signal: Some((open(), false)),
         ..Queue::default()
      };
      let probe = open();
      q.window("shade=67".to_owned());
      assert!(probe.try_lock().is_err());
      assert!(q.start());
      assert!(q.finish(q.wanted, false));
      assert!(probe.try_lock().is_err());
      assert!(q.start());
      assert!(!q.finish(q.wanted, true));
      probe.try_lock().unwrap();
      drop((q, probe));
      std::fs::remove_file(file).unwrap();
   }

   #[test]
   fn a_failed_save_stays_dirty_and_warns_once_until_a_success() {
      let mut q = Queue::default();
      q.request(true);
      assert!(q.start());
      assert!(q.finish(q.wanted, false));
      assert!(q.dirty());
      assert!(q.start());
      assert!(!q.finish(q.wanted, false));
      assert!(q.start());
      assert!(!q.finish(q.wanted, true));
      assert!(!q.dirty());
      q.request(false);
      assert!(q.start());
      assert!(q.finish(q.wanted, false));
   }
}
