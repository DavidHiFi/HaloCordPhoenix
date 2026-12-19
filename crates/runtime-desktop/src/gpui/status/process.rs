//! Process times use 100 ns ticks. Compare two explicit readings, without
//! sleeping on the UI thread or starting a permanent sampling thread.
use std::{ffi::c_void, sync::Mutex, time::Instant};

#[link(name = "kernel32")]
unsafe extern "system" {
   fn GetCurrentProcess() -> *mut c_void;
   fn GetProcessTimes(
      handle: *mut c_void,
      created: *mut u64,
      exited: *mut u64,
      kernel: *mut u64,
      user: *mut u64,
   ) -> i32;
   fn GetSystemTimeAsFileTime(now: *mut u64);
}

static LAST: Mutex<Option<(Instant, u64)>> = Mutex::new(None);

fn percent(cpu: u64, elapsed: u64, cpus: usize) -> Option<f64> {
   if elapsed == 0 || cpus == 0 {
      return None;
   }
   Some((100.0 * cpu as f64 / elapsed as f64 / cpus as f64).min(100.0))
}

pub(super) fn summary() -> String {
   let (mut created, mut exited, mut kernel, mut user, mut now) = (0, 0, 0, 0, 0);
   // SAFETY: FILETIME is two 32-bit words. A u64 has sufficient alignment
   // and the same byte order on Windows. These live outputs never overlap.
   let ok = unsafe {
      GetSystemTimeAsFileTime(&raw mut now);
      GetProcessTimes(
         GetCurrentProcess(),
         &raw mut created,
         &raw mut exited,
         &raw mut kernel,
         &raw mut user,
      )
   };
   if ok == 0 || now <= created {
      return "CPU and uptime unavailable".to_owned();
   }
   let age = now - created;
   let seconds = age / 10_000_000;
   let uptime = format!("Up {} h {} min", seconds / 3600, (seconds / 60) % 60);
   let ticks = kernel.saturating_add(user);
   let stamp = Instant::now();
   let mut last = LAST
      .lock()
      .unwrap_or_else(std::sync::PoisonError::into_inner);
   let mut window = "since launch".to_owned();
   let mut sample = (ticks, age);
   if let Some((previous, used)) = *last {
      let elapsed = stamp.saturating_duration_since(previous);
      if elapsed.as_secs() >= 1 && ticks >= used {
         sample = (
            ticks - used,
            u64::try_from(elapsed.as_nanos() / 100).unwrap_or(u64::MAX),
         );
         window = format!("over {} s", elapsed.as_secs());
      }
   }
   *last = Some((stamp, ticks));
   drop(last);
   let cpus = std::thread::available_parallelism().map_or(0, std::num::NonZeroUsize::get);
   percent(sample.0, sample.1, cpus).map_or_else(
      || format!("{uptime} · CPU unavailable"),
      |cpu| format!("{uptime} · {cpu:.2}% CPU {window}"),
   )
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn accounts_for_logical_cores_and_zero_duration() {
      assert_eq!(percent(100, 100, 4), Some(25.0));
      assert_eq!(percent(100, 0, 4), None);
      assert_eq!(percent(100, 100, 0), None);
      assert_eq!(percent(500, 100, 4), Some(100.0));
   }

   #[test]
   fn windows_process_has_a_readable_start_time() {
      assert!(summary().starts_with("Up "));
   }
}
