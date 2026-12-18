//! Builds only the rows of a long list that are on screen, so a page of five
//! hundred plugin cards opens and scrolls as fast as one of forty.
//!
//! The list sits in Discord's own settings scroller, which this code does not
//! own. Instead the list's box carries a GPUI `ScrollHandle` that GPUI fills
//! with the box's window bounds each time it lays the box out, as it does for
//! `track_scroll`. The next draw reads where the box is, builds the rows that
//! the window can show plus some overscan, and stands empty spacers in for the
//! rest, so the scrollbar and the page height stay as if every row were there.
//! A small watcher asks for another draw when a scroll uncovers rows that were
//! not built, in case scrolling alone does not draw the page again.

use std::{
   collections::HashMap,
   path::PathBuf,
   sync::{
      LazyLock,
      Mutex,
      OnceLock,
      PoisonError,
      atomic::{
         AtomicBool,
         AtomicU32,
         AtomicU64,
         Ordering,
      },
   },
   time::{
      Duration,
      Instant,
   },
};

use phoenix_sigs::locate::scroll::ScrollHandle;

use super::RawDiv;

type ScrollNewFn = unsafe extern "C" fn() -> usize;

static LAYOUT: OnceLock<ScrollHandle> = OnceLock::new();

/// Finds GPUI's `ScrollHandle`. Without it every row is built, as before.
pub fn install(ix: &crate::located::LazyIndex<'_>) {
   match crate::located::get("scroll::scroll_handle", || {
      phoenix_sigs::locate::scroll::scroll_handle(ix)
   }) {
      Ok(layout) => {
         let _ = LAYOUT.set(layout);
      },
      Err(err) => log::warn!("virtual list: {err}, long lists build every row"),
   }
}

/// How the plugin list builds, from `plugin-list.conf` in Sunbird's home.
/// Deleting the file resets every value.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Config {
   /// Build only the rows on screen. Off builds every row.
   pub virtual_rows: bool,
   /// Extra pixels built above and below the window.
   pub overscan:     f32,
   /// The tallest the window's content can be, in pixels at 100%.
   pub viewport:     f32,
   /// A card's height in pixels.
   pub card_height:  f32,
   /// Dims the cards of plugins that are off, as Vencord does.
   pub dim_off:      bool,
}

impl Default for Config {
   fn default() -> Self {
      Self {
         virtual_rows: true,
         overscan:     800.0,
         viewport:     2400.0,
         card_height:  128.0,
         dim_off:      true,
      }
   }
}

impl Config {
   pub fn parse(text: &str) -> Self {
      let mut config = Self::default();
      for line in text.lines() {
         let Some((key, value)) = line.split_once('=') else {
            continue;
         };
         let value = value.trim();
         let px = |current: f32, low: f32, high: f32| {
            value
               .parse::<f32>()
               .ok()
               .filter(|px| px.is_finite())
               .map_or(current, |px| px.clamp(low, high))
         };
         match key.trim() {
            "virtual" => config.virtual_rows = value != "false",
            "overscan" => config.overscan = px(config.overscan, 0.0, 10_000.0),
            "viewport" => config.viewport = px(config.viewport, 400.0, 20_000.0),
            "card_height" => config.card_height = px(config.card_height, 96.0, 400.0),
            "dim_off" => config.dim_off = value != "false",
            _ => {},
         }
      }
      config
   }

   fn path() -> Option<PathBuf> {
      phoenix_runtime::state().map(|state| state.plugins_dir().with_file_name("plugin-list.conf"))
   }
}

static CONFIG: Mutex<Option<(Instant, Config)>> = Mutex::new(None);

/// The current [`Config`], read again at most every few seconds so an edit
/// shows on the next draw without a restart.
pub fn config() -> Config {
   let mut cached = CONFIG.lock().unwrap_or_else(PoisonError::into_inner);
   if let Some((read, config)) = *cached
      && read.elapsed() < Duration::from_secs(5)
   {
      return config;
   }
   let config = Config::path()
      .and_then(|path| std::fs::read_to_string(path).ok())
      .map_or_else(Config::default, |text| Config::parse(&text));
   *cached = Some((Instant::now(), config));
   config
}

/// One list's scroll handle and the rows its last draw built. Leaked, since
/// GPUI's element state may hold the handle after the page closes.
struct Tracker {
   /// The `ScrollHandle`'s `Rc`, one reference ours for good.
   handle:   usize,
   /// `first << 32 | end` of the rows built last.
   built:    AtomicU64,
   rows:     AtomicU32,
   /// `f32` bits of the row pitch, a row plus the gap after it.
   pitch:    AtomicU32,
   /// `f32` bits of the window top the last draw saw.
   top:      AtomicU32,
   /// When a draw last built this list.
   drawn:    AtomicU64,
   watching: AtomicBool,
}

static TRACKERS: LazyLock<Mutex<HashMap<&'static str, &'static Tracker>>> =
   LazyLock::new(|| Mutex::new(HashMap::new()));

static START: LazyLock<Instant> = LazyLock::new(Instant::now);

fn now_ms() -> u64 {
   u64::try_from(START.elapsed().as_millis()).unwrap_or(u64::MAX)
}

/// The rows a draw builds: `first..end`, and the pixels the spacers before
/// and after them stand in for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
   pub first:  usize,
   pub end:    usize,
   pub before: f32,
   pub after:  f32,
}

/// The rows of `rows` rows `pitch` apart that a window `viewport` tall shows,
/// with `overscan` more pixels each side, when the list's top is at `top` in
/// the window.
pub fn span(rows: usize, pitch: f32, top: f32, viewport: f32, overscan: f32) -> Span {
   if rows == 0 || pitch <= 0.0 {
      return Span {
         first:  0,
         end:    rows,
         before: 0.0,
         after:  0.0,
      };
   }
   let from = (-top - overscan).max(0.0);
   let to = (-top + viewport + overscan).max(0.0);
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped, non-negative")]
   let first = ((from / pitch).floor() as usize).min(rows);
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped, non-negative")]
   let end = ((to / pitch).ceil() as usize).clamp(first, rows);
   #[expect(clippy::cast_precision_loss, reason = "a few thousand rows at most")]
   let (before, after) = (first as f32 * pitch, (rows - end) as f32 * pitch);
   Span {
      first,
      end,
      before,
      after,
   }
}

/// The list `id`'s tracker, made the first time.
fn tracker(id: &'static str, layout: &ScrollHandle) -> &'static Tracker {
   *TRACKERS
      .lock()
      .unwrap_or_else(PoisonError::into_inner)
      .entry(id)
      .or_insert_with(|| {
         // SAFETY: `sigs` checked `new` takes nothing and returns the `Rc`.
         let handle = unsafe { std::mem::transmute::<usize, ScrollNewFn>(layout.new)() };
         Box::leak(Box::new(Tracker {
            handle,
            built: AtomicU64::new(0),
            rows: AtomicU32::new(0),
            pitch: AtomicU32::new(0),
            top: AtomicU32::new(0),
            drawn: AtomicU64::new(0),
            watching: AtomicBool::new(false),
         }))
      })
}

/// The window top of the box `tracker`'s handle last laid out, or None
/// before the first layout.
fn laid_out_top(tracker: &Tracker, layout: &ScrollHandle) -> Option<f32> {
   // SAFETY: the handle's `bounds` is four `f32`s in its live `Rc`
   // allocation, decoded by `sigs`, which this tracker keeps alive. GPUI
   // writes it during layout; a read racing that write sees an old or new
   // float, either of which only picks which rows to build.
   let [_, y, width, height] = unsafe {
      std::ptr::with_exposed_provenance::<u8>(tracker.handle)
         .add(layout.bounds)
         .cast::<[f32; 4]>()
         .read_volatile()
   };
   (width > 0.0 && height > 0.0 && y.is_finite()).then_some(y)
}

/// Which of `rows` rows, each `pitch` tall, the list `id` builds this draw.
/// Pass the same `id` to [`attach`] on the box that holds the rows.
pub fn plan(id: &'static str, rows: usize, pitch: f32) -> Span {
   let config = config();
   let everything = span(rows, pitch, 0.0, f32::INFINITY, 0.0);
   let Some(layout) = LAYOUT.get().filter(|_| config.virtual_rows) else {
      return everything;
   };
   let tracker = tracker(id, layout);
   let top = laid_out_top(tracker, layout).unwrap_or(0.0);
   let span = span(rows, pitch, top, config.viewport, config.overscan);
   tracker
      .built
      .store(((span.first as u64) << 32) | span.end as u64, Ordering::Relaxed);
   tracker
      .rows
      .store(u32::try_from(rows).unwrap_or(u32::MAX), Ordering::Relaxed);
   tracker.pitch.store(pitch.to_bits(), Ordering::Relaxed);
   tracker.top.store(top.to_bits(), Ordering::Relaxed);
   tracker.drawn.store(now_ms(), Ordering::Relaxed);
   if !tracker.watching.swap(true, Ordering::AcqRel) {
      let spawned = std::thread::Builder::new()
         .name("sunbird-virtual-list".to_owned())
         .spawn(move || watch(tracker, *layout));
      if spawned.is_err() {
         tracker.watching.store(false, Ordering::Release);
      }
   }
   span
}

/// Has `div` report its window bounds into the list `id`'s handle each
/// layout, as GPUI's `track_scroll` would, without making it scroll.
pub fn attach(div: &mut RawDiv, id: &'static str) {
   let Some(layout) = LAYOUT.get().filter(|_| config().virtual_rows) else {
      return;
   };
   let Some(interactivity) = crate::modal::interactivity(div) else {
      return;
   };
   let tracker = tracker(id, layout);
   // SAFETY: `interactivity` is a fresh div's live `Interactivity`, whose
   // `tracked_scroll_handle` and `scroll_offset` start empty and each take
   // one counted `Rc` reference, the handle's and its offset cell's, exactly
   // what `track_scroll` stores. The div has no id and overflow visible, so
   // GPUI neither replaces the offset nor scrolls the box; it only clamps the
   // zero offset and writes the bounds into the handle.
   unsafe {
      let handle = std::ptr::with_exposed_provenance_mut::<usize>(tracker.handle);
      let offset = handle
         .cast::<u8>()
         .add(layout.offset)
         .cast::<*mut usize>()
         .read_unaligned();
      if offset.is_null() {
         return;
      }
      handle.write(handle.read() + 1);
      offset.write(offset.read() + 1);
      interactivity
         .add(layout.tracked)
         .cast::<usize>()
         .write_unaligned(tracker.handle);
      interactivity
         .add(layout.scroll_offset)
         .cast::<*mut usize>()
         .write_unaligned(offset);
   }
}

/// How often the watcher looks, and how long a list nobody draws or scrolls
/// is watched.
const WATCH_EVERY: Duration = Duration::from_millis(33);
const WATCH_FOR_MS: u64 = 120_000;

/// Asks for a draw whenever the window shows rows the last draw did not
/// build, until the list has sat untouched for [`WATCH_FOR_MS`].
fn watch(tracker: &'static Tracker, layout: ScrollHandle) {
   let mut moved = now_ms();
   let mut last_top = f32::NAN;
   let mut asked = 0u64;
   loop {
      std::thread::sleep(WATCH_EVERY);
      let now = now_ms();
      let drawn = tracker.drawn.load(Ordering::Relaxed);
      if now.saturating_sub(drawn.max(moved)) > WATCH_FOR_MS {
         break;
      }
      let Some(top) = laid_out_top(tracker, &layout) else {
         continue;
      };
      if (top - last_top).abs() > 0.5 || last_top.is_nan() {
         last_top = top;
         moved = now;
      }
      let config = config();
      let built = tracker.built.load(Ordering::Relaxed);
      let (first, end) = ((built >> 32) as usize, (built & 0xFFFF_FFFF) as usize);
      let rows = tracker.rows.load(Ordering::Relaxed) as usize;
      let pitch = f32::from_bits(tracker.pitch.load(Ordering::Relaxed));
      // Only what the window shows, with no overscan: a draw is due once a
      // scroll uses the overscan up.
      let need = span(rows, pitch, top, config.viewport, 0.0);
      let covered = need.first >= first && need.end <= end;
      // One ask per draw: a draw stores a new `drawn`.
      if !covered && asked != drawn {
         asked = drawn;
         redraw();
      }
   }
   tracker.watching.store(false, Ordering::Release);
}

fn redraw() {
   #[cfg(any(x86_desktop, target_os = "macos"))]
   crate::redraw::invalidate_or_fallback(&[crate::redraw::Target::Settings]);
   #[cfg(not(any(x86_desktop, target_os = "macos")))]
   crate::modal::force_redraw();
}

/// Draw timings for the Plugins page, for the log.
#[derive(Default)]
struct Timings {
   draws:  u64,
   total:  Duration,
   worst:  Duration,
   last:   Duration,
   cards:  usize,
   logged: Option<Instant>,
}

static TIMINGS: Mutex<Timings> = Mutex::new(Timings {
   draws:  0,
   total:  Duration::ZERO,
   worst:  Duration::ZERO,
   last:   Duration::ZERO,
   cards:  0,
   logged: None,
});

/// Records one Plugins draw that took `took` and built `cards` cards of
/// `total`, and logs a summary at most every ten seconds.
pub fn record(took: Duration, cards: usize, total: usize) {
   let mut timings = TIMINGS.lock().unwrap_or_else(PoisonError::into_inner);
   timings.draws += 1;
   timings.total += took;
   timings.worst = timings.worst.max(took);
   timings.last = took;
   timings.cards = cards;
   if timings.logged.is_none_or(|at| at.elapsed() >= Duration::from_secs(10)) {
      timings.logged = Some(Instant::now());
      let average = timings.total / u32::try_from(timings.draws).unwrap_or(u32::MAX).max(1);
      log::info!(
         "plugins page: {} draws, last {}us, average {}us, worst {}us, {cards} of {total} cards built",
         timings.draws,
         took.as_micros(),
         average.as_micros(),
         timings.worst.as_micros(),
      );
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn span_builds_every_row_without_a_window() {
      let span = span(10, 100.0, 0.0, f32::INFINITY, 0.0);
      assert_eq!((span.first, span.end, span.before, span.after), (0, 10, 0.0, 0.0));
   }

   #[test]
   fn span_builds_the_window_and_overscan() {
      // 200 rows, 100 apart; the list's top is 5000 above the window.
      let span = span(200, 100.0, -5000.0, 1000.0, 300.0);
      assert_eq!(span.first, 47);
      assert_eq!(span.end, 63);
      assert!((span.before - 4700.0).abs() < 0.01);
      assert!((span.after - 13_700.0).abs() < 0.01);
   }

   #[test]
   fn span_keeps_rows_in_range_past_the_end() {
      let span = span(5, 100.0, -100_000.0, 1000.0, 300.0);
      assert_eq!((span.first, span.end), (5, 5));
      assert!((span.before - 500.0).abs() < 0.01);
   }

   #[test]
   fn config_parses_and_clamps() {
      let config = Config::parse("virtual=false\noverscan=99999\ncard_height=10\nbogus\n");
      assert!(!config.virtual_rows);
      assert!((config.overscan - 10_000.0).abs() < 0.01);
      assert!((config.card_height - 96.0).abs() < 0.01);
      assert_eq!(Config::parse(""), Config::default());
   }
}
