use std::{
   collections::BTreeSet,
   error::Error,
   ffi::c_void,
   fs,
   hint::black_box,
   mem::size_of,
   path::PathBuf,
   time::Instant,
};

use phoenix_runtime::{self as runtime, ComposerText, PluginState};
use serde_json::json;

use crate::{Host, Message, Paths, Session};

const WARMUP_EVENTS: usize = 20;

#[repr(C)]
#[derive(Default)]
struct MemoryCounters {
   size: u32,
   page_faults: u32,
   peak_working_set: usize,
   working_set: usize,
   peak_paged_pool: usize,
   paged_pool: usize,
   peak_nonpaged_pool: usize,
   nonpaged_pool: usize,
   pagefile: usize,
   peak_pagefile: usize,
   private_usage: usize,
}

#[link(name = "kernel32")]
unsafe extern "system" {
   fn GetCurrentProcess() -> *mut c_void;
   fn K32GetProcessMemoryInfo(process: *mut c_void, output: *mut MemoryCounters, size: u32) -> i32;
}

fn memory() -> Result<serde_json::Value, std::io::Error> {
   let size = size_of::<MemoryCounters>() as u32;
   let mut counters = MemoryCounters { size, ..Default::default() };
   // The pseudo-handle refers to this process. The buffer matches PROCESS_MEMORY_COUNTERS_EX.
   let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &raw mut counters, size) };
   if ok == 0 {
      return Err(std::io::Error::last_os_error());
   }
   Ok(json!({
      "working_set_bytes": counters.working_set,
      "peak_working_set_bytes": counters.peak_working_set,
      "private_bytes": counters.private_usage
   }))
}

fn sample(
   iterations: usize, mut event: impl FnMut(usize) -> Result<f64, Box<dyn Error>>,
) -> Result<serde_json::Value, Box<dyn Error>> {
   let mut elapsed = Vec::with_capacity(iterations);
   for index in 0..(iterations + WARMUP_EVENTS) {
      let us = event(index)?;
      if index >= WARMUP_EVENTS {
         elapsed.push(us);
      }
   }
   Ok(summary(&mut elapsed))
}

fn summary(elapsed: &mut [f64]) -> serde_json::Value {
   elapsed.sort_by(f64::total_cmp);
   let iterations = elapsed.len();
   let percentile = |n: usize| elapsed[(iterations * n).div_ceil(100) - 1];
   json!({
      "samples": iterations, "p50_us": percentile(50), "p95_us": percentile(95),
      "p99_us": percentile(99), "max_us": elapsed[iterations - 1]
   })
}

pub fn run() -> Result<(), Box<dyn Error>> {
   let [stand_in, events, plugins, samples] = std::env::args_os()
      .skip(1)
      .collect::<Vec<_>>()
      .try_into()
      .map_err(|_| "expected stand-in, events, plugin directory and sample count")?;
   let samples: usize = samples.to_str().ok_or("invalid sample count")?.parse()?;
   if samples == 0 {
      return Err("sample count must be positive".into());
   }
   let paths = Paths { stand_in: stand_in.into(), events: events.into(), plugins: plugins.into() };
   let mut files = fs::read_dir(&paths.plugins)?
      .map(|entry| entry.map(|entry| entry.path()))
      .collect::<Result<Vec<PathBuf>, _>>()?;
   files.retain(|path| path.extension().is_some_and(|ext| ext == "wasm"));
   files.sort_unstable();
   let before_memory = memory()?;
   let began = Instant::now();
   let bundled = files
      .into_iter()
      .map(|path| {
         let name = path.file_stem().and_then(|v| v.to_str()).ok_or("invalid plugin filename")?;
         Ok((name.to_owned(), fs::read(path)?))
      })
      .collect::<Result<Vec<_>, Box<dyn Error>>>()?;
   let requested: BTreeSet<_> = bundled.iter().map(|(name, _)| name.clone()).collect();
   let session = Session::open(&paths, Host::Windows, bundled)?;
   let startup_ms = began.elapsed().as_secs_f64() * 1_000.0;
   let ready_memory = memory()?;
   let mut missing = requested;
   let mut enabled = 0;
   let mut unsupported = Vec::new();
   let mut errors = Vec::new();
   let mut failed_at_start = BTreeSet::new();
   for plugin in runtime::plugins() {
      if !missing.remove(&plugin.name) {
         return Err(format!("unexpected plugin: {}", plugin.name).into());
      }
      match plugin.state {
         PluginState::On => enabled += 1,
         PluginState::Unsupported { .. } => unsupported.push(plugin.name),
         PluginState::Failed(message) => {
            errors.push(format!("{}: {message}", plugin.name));
            failed_at_start.insert(plugin.name);
         },
         other => errors.push(format!("{}: {other:?}", plugin.name)),
      }
   }
   errors.extend(missing.into_iter().map(|name| format!("{name}: missing")));
   let send_hooks = runtime::wasm_intercepts_sends();
   let composer_hooks = runtime::wasm_watches_composer();

   let mut gateway_dispatch = Vec::with_capacity(samples);
   let gateway = sample(samples, |index| {
      let frame = json!({
         "t": "MESSAGE_CREATE",
         "d": Message::new(1_000 + index as u64).by(2).in_channel(42).saying("Offline benchmark")
      })
      .to_string();
      let began = Instant::now();
      let accepted = session.bench_dispatch(&frame);
      let dispatch = began.elapsed().as_secs_f64() * 1e6;
      session.wait()?;
      let elapsed = began.elapsed().as_secs_f64() * 1e6;
      if !accepted {
         return Err("the stand-in rejected the MESSAGE_CREATE fixture".into());
      }
      black_box(session.taken());
      if index >= WARMUP_EVENTS {
         gateway_dispatch.push(dispatch);
      }
      Ok(elapsed)
   })?;
   let composer = sample(samples, |index| {
      let text = format!("Offline draft {index}");
      let end = text.len();
      let draft = ComposerText { text, start: end, end };
      let began = Instant::now();
      runtime::wasm_composer_changed(&draft, Some(42));
      session.wait()?;
      Ok(began.elapsed().as_secs_f64() * 1e6)
   })?;
   let send = sample(samples, |index| {
      let text = format!("Offline draft {index} https://example.com/?utm_source=bench");
      let began = Instant::now();
      black_box(runtime::wasm_on_send(text, Some("42")));
      Ok(began.elapsed().as_secs_f64() * 1e6)
   })?;
   for plugin in runtime::plugins() {
      if let PluginState::Failed(message) = plugin.state
         && !failed_at_start.contains(&plugin.name)
      {
         errors.push(format!("{} after events: {message}", plugin.name));
      }
   }
   println!("{}", json!({
      "enabled": enabled, "unsupported": unsupported, "errors": errors,
      "startup_ms": startup_ms, "before_memory": before_memory,
      "ready_memory": ready_memory, "after_memory": memory()?,
      "events": {
         "message_create": gateway, "message_create_dispatch": summary(&mut gateway_dispatch),
         "composer_changed": composer, "send": send
      },
      "send_hooks": send_hooks, "composer_hooks": composer_hooks
   }));
   Ok(())
}
