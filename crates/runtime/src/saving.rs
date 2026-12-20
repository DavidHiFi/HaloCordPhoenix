//! One writer per running client. Neither the UI nor a plugin holds a disk
//! lock. The writer never holds its own lock while asking the engines for data.
use std::{
   io,
   sync::{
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
}

impl Queue {
   fn dirty(&self) -> bool {
      self.wanted != self.saved
   }

   fn draining(&self) -> bool {
      self.batches != 0 || self.dirty() && self.running
   }

   fn request(&mut self, refresh: bool) {
      self.wanted = self.wanted.wrapping_add(1);
      self.refresh |= refresh;
   }

   fn start(&mut self) -> bool {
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
      }
      if self.wanted == generation || self.batches != 0 {
         self.running = false;
      }
      !success && !std::mem::replace(&mut self.warned, true)
   }
}

static QUEUE: std::sync::LazyLock<Mutex<Queue>> = std::sync::LazyLock::new(Mutex::default);
static CHANGED: Condvar = Condvar::new();

fn queue() -> MutexGuard<'static, Queue> {
   QUEUE.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(super) struct Batch;

pub(super) fn batch() -> Batch {
   queue().batches += 1;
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

fn save(generation: u64) -> io::Result<bool> {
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

fn run() {
   loop {
      let generation = {
         let mut q = queue();
         if q.batches != 0 || crate::safe_mode() {
            q.running = false;
            CHANGED.notify_all();
            return;
         }
         q.wanted
      };
      let result = save(generation);
      if matches!(result, Ok(false)) {
         continue;
      }
      if let Err(error) = &result {
         log::error!("Cannot save plugin settings: {error}");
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
