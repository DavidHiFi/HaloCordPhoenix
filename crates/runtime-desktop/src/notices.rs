//! Notification banners drawn inside Discord (`phoenix.ui.toast` and
//! `phoenix.ui.notify`), pushed onto the overlays [`crate::modal`] hooks.
//!
//! They replace tray balloons, which are easy to miss and on some Windows
//! setups never show at all.

use std::{
   ffi::c_void,
   sync::{
      Arc,
      Condvar,
      Mutex,
      MutexGuard,
      PoisonError,
      atomic::{
         AtomicBool,
         AtomicU64,
         Ordering,
      },
   },
   time::{
      Duration,
      Instant,
   },
};

use phoenix_runtime::Corner;
use phoenix_themes::Color;

use crate::gpui::{
   self,
   BtnSize,
   BtnVariant,
   RawDiv,
   RcFnVtbl,
   W_FULL,
   argb_to_hsla,
   gpui_px,
};
use crate::{
   mana_theme::SunbirdPalette,
   window::NoticeMotion,
};

pub const DURATION: Duration = Duration::from_secs(5);

/// The newest banners shown at once. The others wait until one is closed.
const MAX_SHOWN: u8 = 3;
/// Banners kept, shown or waiting: past it the oldest go.
const MAX_KEPT: usize = 50;
const WIDTH: f32 = 400.0;
/// While a banner has three buttons, which don't fit in [`WIDTH`].
const WIDE: f32 = 460.0;
const MARGIN: f32 = 16.0;
/// Clears the window's title bar.
const TOP_MARGIN: f32 = 48.0;
/// Whole-window redraws are expensive on builds without GPUI frame scheduling.
const FALLBACK_TICK: Duration = Duration::from_millis(250);

/// How long a banner takes to open and to close at full speed.
const OPEN_MS: u64 = 160;
const CLOSE_MS: u64 = 120;
/// How far a banner slides in from its side of the window.
const SLIDE: f32 = 28.0;

/// A banner picture's side, and a square one's corner radius.
const PICTURE: f32 = 32.0;
const PICTURE_RADIUS: f32 = 8.0;
/// Measured off Discord's own toast (the settings' unsaved changes bar).
const RADIUS: f32 = 10.0;

/// The width of a banner's one edge.
const EDGE: f32 = 2.0;

const POSITION_RELATIVE: u8 = 0;
const POSITION_ABSOLUTE: u8 = 1;
/// `CursorStyle::PointingHand`, GPUI's sixth cursor.
const CURSOR_POINTING_HAND: u8 = 5;

/// A picture on a banner's left, like an avatar or a server icon.
#[derive(Clone)]
pub struct Picture {
   /// An `https` URL, which GPUI fetches and caches.
   pub url:   String,
   /// A circle, else a square with rounded corners.
   pub round: bool,
}

#[derive(Clone)]
pub struct Notice {
   /// The plugin that sent it, or Sunbird.
   pub source:    String,
   pub title:     String,
   pub body:      Option<String>,
   /// Explicit ARGB accent, or `None` to follow the live Mana theme accent.
   pub accent:    Option<u32>,
   /// How long it stays, or until it is dismissed.
   pub duration:  Option<Duration>,
   /// Whether it has an Open button, which runs the plugin's `onPress`.
   pub pressable: bool,
   pub picture:   Option<Picture>,
   /// Sunbird's own buttons, each closing the banner as it runs.
   pub actions:   Vec<NoticeAction>,
   pub place:     Place,
}

/// Where and how a banner shows. Only wasm plugins choose theirs.
#[derive(Clone, Copy)]
pub struct Place {
   pub corner:  Corner,
   /// How solid the card is, in percent.
   pub opacity: u8,
   /// The most banners its corner shows while this is the newest there.
   pub at_most: u8,
   /// The wasm banner this is.
   pub wasm:    Option<u64>,
   /// Whether a press anywhere on the card closes it and reaches its plugin.
   pub press:   bool,
}

impl Default for Place {
   fn default() -> Self {
      Self {
         corner:  Corner::BottomRight,
         opacity: 100,
         at_most: MAX_SHOWN,
         wasm:    None,
         press:   false,
      }
   }
}

/// A button on one of Sunbird's own banners.
#[derive(Clone)]
pub struct NoticeAction {
   pub label:   String,
   pub primary: bool,
   /// Runs off the render thread.
   pub run:     Arc<dyn Fn() + Send + Sync>,
}

impl NoticeAction {
   pub fn new(label: &str, primary: bool, run: impl Fn() + Send + Sync + 'static) -> Self {
      Self {
         label: label.to_owned(),
         primary,
         run: Arc::new(run),
      }
   }
}

/// A button's banner ID and its index in [`Notice::actions`], in the one
/// `u64` a button carries. Banner IDs count up from 1, far below 2^56.
const ACTION_BITS: u32 = 8;

impl Notice {
   /// A title and body from `source`, gone after [`DURATION`].
   pub fn plain(source: &str, title: &str, body: Option<&str>) -> Self {
      Self {
         source:    source.to_owned(),
         title:     title.to_owned(),
         body:      body.map(str::to_owned),
         accent:    None,
         duration:  Some(DURATION),
         pressable: false,
         picture:   None,
         actions:   Vec::new(),
         place:     Place::default(),
      }
   }
}

struct Shown {
   id:     u64,
   notice: Arc<Notice>,
   /// Set when it first shows, so a banner waiting behind the shown ones keeps
   /// its whole duration.
   until:  Option<Instant>,
   /// When it first drew.
   opened: Option<Instant>,
   /// When it began to close. It takes no more presses from then on.
   closed: Option<Instant>,
}

static READY: AtomicBool = AtomicBool::new(false);
/// Whether GPUI draws frame by frame here, which moving banners need.
static MOVES: AtomicBool = AtomicBool::new(false);
/// Wakes [`wait_ready`] when [`READY`] is set, which takes this lock first so a
/// waiter between its check and its wait can't miss it.
static READY_LOCK: Mutex<()> = Mutex::new(());
static READY_WAKE: Condvar = Condvar::new();
static SHOWN: Mutex<Vec<Shown>> = Mutex::new(Vec::new());
/// Wakes [`expire`] when a banner starts counting down.
static WAKE: Condvar = Condvar::new();

fn shown() -> MutexGuard<'static, Vec<Shown>> {
   SHOWN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `ms` at the speed the owner set, or nothing where banners don't move.
fn paced(ms: u64) -> Duration {
   let config = crate::window::load();
   if config.notice_motion == NoticeMotion::Off || !MOVES.load(Ordering::Acquire) {
      return Duration::ZERO;
   }
   Duration::from_millis(ms * 100 / u64::from(config.notice_speed.max(1)))
}

/// The share of `length` gone since `start`, easing out.
fn eased(start: Instant, now: Instant, length: Duration) -> f32 {
   if length.is_zero() {
      return 1.0;
   }
   let gone = now.saturating_duration_since(start).as_secs_f32() / length.as_secs_f32();
   1.0 - (1.0 - gone.min(1.0)).powi(3)
}

/// Starts closing the banners `which` picks, dropping at once those that never
/// drew or don't move. Returns whether any was still open.
fn close(shown: &mut Vec<Shown>, which: impl Fn(&Shown) -> bool) -> bool {
   let now = Instant::now();
   let moves = !paced(CLOSE_MS).is_zero();
   let mut any = false;
   shown.retain_mut(|shown| {
      if shown.closed.is_some() || !which(shown) {
         return true;
      }
      any = true;
      shown.closed = Some(now);
      moves && shown.opened.is_some()
   });
   any
}

/// [`close`] on the banners kept, redrawing when any closes.
fn close_shown(which: impl Fn(&Shown) -> bool) -> bool {
   let any = close(&mut shown(), which);
   if any {
      WAKE.notify_one();
      crate::modal::refresh_overlays();
   }
   any
}

/// Which of the banners at `places`, oldest first, are drawn: the newest ones
/// in each corner, as many as its newest allows.
fn drawn(places: &[(Corner, u8)]) -> Vec<bool> {
   let mut up = vec![false; places.len()];
   for (index, (corner, _)) in places.iter().enumerate() {
      let mut newer = places[index + 1..]
         .iter()
         .filter(|(other, _)| other == corner);
      let ahead = newer.clone().count();
      let at_most = newer.next_back().map_or(places[index].1, |(_, most)| *most);
      up[index] = ahead < usize::from(at_most);
   }
   up
}

/// [`drawn`] for the banners kept.
fn up(shown: &[Shown]) -> Vec<bool> {
   let places: Vec<_> = shown
      .iter()
      .map(|shown| (shown.notice.place.corner, shown.notice.place.at_most))
      .collect();
   drawn(&places)
}

/// Turns banners on once the overlay hook is in, and sends Sunbird's own
/// toasts and notifications to them.
pub fn enable(native_animation: bool) {
   if READY.swap(true, Ordering::AcqRel) {
      return;
   }
   MOVES.store(native_animation, Ordering::Release);
   drop(READY_LOCK.lock().unwrap_or_else(PoisonError::into_inner));
   READY_WAKE.notify_all();
   std::thread::spawn(move || expire(native_animation));
   phoenix_ui_desktop::show_in_app(|title, body| {
      show(Notice::plain("HaloCord", title, body)).is_some()
   });
}

/// [`show`] once banners can draw, waiting up to `wait` for the overlay hook,
/// which a check at startup can beat. `None` when they still can't.
pub fn show_when_ready(notice: Notice, wait: Duration) -> Option<u64> {
   wait_ready(wait);
   show(notice)
}

/// Waits up to `wait` for banners to be able to draw.
pub fn wait_ready(wait: Duration) {
   let guard = READY_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
   drop(
      READY_WAKE
         .wait_timeout_while(guard, wait, |()| !READY.load(Ordering::Acquire))
         .unwrap_or_else(PoisonError::into_inner),
   );
}

/// Shows `notice` and returns its ID, or `None` when banners cannot be drawn
/// on this build.
pub fn show(notice: Notice) -> Option<u64> {
   static NEXT: AtomicU64 = AtomicU64::new(1);

   if !READY.load(Ordering::Acquire) {
      return None;
   }
   let id = NEXT.fetch_add(1, Ordering::Relaxed);
   {
      let mut shown = shown();
      shown.push(Shown {
         id,
         notice: Arc::new(notice),
         until: None,
         opened: None,
         closed: None,
      });
      let extra = shown.len().saturating_sub(MAX_KEPT);
      shown.drain(..extra);
   }
   crate::modal::refresh_overlays();
   Some(id)
}

/// Drops banners as they run out and redraws Discord, which nothing else does
/// then.
#[expect(
   clippy::significant_drop_tightening,
   reason = "the condvar waits take the guard"
)]
fn expire(native_animation: bool) {
   let mut animate_at = None;
   loop {
      let mut shown = shown();
      let now = Instant::now();
      let before = shown.len();
      let closing = paced(CLOSE_MS);
      let ended = close(&mut shown, |shown| shown.until.is_some_and(|until| until <= now));
      shown.retain(|shown| shown.closed.is_none_or(|closed| closed + closing > now));
      if !native_animation
         && up(&shown)
            .iter()
            .zip(shown.iter())
            .any(|(up, shown)| *up && shown.until.is_some())
      {
         animate_at.get_or_insert(now + FALLBACK_TICK);
      } else {
         animate_at = None;
      }
      if ended || shown.len() != before || animate_at.is_some_and(|at| at <= now) {
         animate_at = None;
         drop(shown);
         crate::modal::refresh_overlays();
         continue;
      }
      let next = shown
         .iter()
         .filter_map(|shown| shown.closed.map(|closed| closed + closing).or(shown.until))
         .chain(animate_at)
         .min();
      drop(match next {
         Some(until) => {
            WAKE
               .wait_timeout(shown, until.saturating_duration_since(now))
               .unwrap_or_else(PoisonError::into_inner)
               .0
         },
         None => WAKE.wait(shown).unwrap_or_else(PoisonError::into_inner),
      });
   }
}

/// Closes banner `id`. Returns whether it was open, so a second press while it
/// closes does nothing.
pub fn dismiss(id: u64) -> bool {
   close_shown(|shown| shown.id == id)
}

pub fn is_shown(id: u64) -> bool {
   shown().iter().any(|shown| shown.id == id && shown.closed.is_none())
}

/// Drops wasm banner `id`, if it is still kept.
pub fn remove_wasm(id: u64) {
   close_shown(|shown| shown.notice.place.wasm == Some(id));
}

/// Drops the banners `plugin` sent.
pub fn remove_plugin(plugin: &str) {
   close_shown(|shown| shown.notice.source == plugin);
}

static BUTTON_VTBL: RcFnVtbl = RcFnVtbl {
   drop_in_place: std::ptr::null(),
   size:          size_of::<u64>(),
   align:         align_of::<u64>(),
   call_once:     button_callback as *const c_void,
   call_mut:      button_callback as *const c_void,
   call:          button_callback as *const c_void,
   extra:         std::ptr::null(),
};

/// Mana `Button::on_click` calls `Fn::call(&self, event, window, app)`.
unsafe extern "C" fn button_callback(
   self_ptr: *const u64,
   _event: *const c_void,
   _window: *mut c_void,
   _app: *mut c_void,
) {
   if self_ptr.is_null() {
      return;
   }
   let _ = std::panic::catch_unwind(|| {
      // SAFETY: `self_ptr` points to the `u64` in the button's `RcInner`.
      let id = unsafe { *self_ptr };
      if dismiss(id) {
         // Off the render thread, as modal page buttons do.
         std::thread::spawn(move || crate::js::ui::press_notice(id));
      }
   });
}

static ACTION_VTBL: RcFnVtbl = RcFnVtbl {
   drop_in_place: std::ptr::null(),
   size:          size_of::<u64>(),
   align:         align_of::<u64>(),
   call_once:     action_callback as *const c_void,
   call_mut:      action_callback as *const c_void,
   call:          action_callback as *const c_void,
   extra:         std::ptr::null(),
};

/// A press on one of [`Notice::actions`], with [`BUTTON_VTBL`]'s signature.
unsafe extern "C" fn action_callback(
   self_ptr: *const u64,
   _event: *const c_void,
   _window: *mut c_void,
   _app: *mut c_void,
) {
   if self_ptr.is_null() {
      return;
   }
   let _ = std::panic::catch_unwind(|| {
      // SAFETY: `self_ptr` points to the `u64` in the button's `RcInner`.
      let packed = unsafe { *self_ptr };
      let (id, index) = (packed >> ACTION_BITS, packed & ((1 << ACTION_BITS) - 1));
      let run = shown()
         .iter()
         .find(|shown| shown.id == id)
         .and_then(|shown| shown.notice.actions.get(usize::try_from(index).ok()?))
         .map(|action| Arc::clone(&action.run));
      if dismiss(id)
         && let Some(run) = run
      {
         std::thread::spawn(move || run());
      }
   });
}

/// The close cross's mouse-down listener. It is zero-sized, so the banner's ID
/// rides in its data pointer, which GPUI never reads or frees.
static CLOSE_VTBL: RcFnVtbl = RcFnVtbl {
   drop_in_place: noop_drop as *const c_void,
   size:          0,
   align:         1,
   call_once:     close_press as *const c_void,
   call_mut:      close_press as *const c_void,
   call:          close_press as *const c_void,
   extra:         std::ptr::null(),
};

const unsafe extern "C" fn noop_drop(_data: *mut u8) {}

/// Rust ABI like the `Fn::call` slot it fills, see `modal::scrim_press`.
unsafe fn close_press(
   data: *const u8,
   _event: *mut u8,
   phase: u8,
   hitbox: *const c_void,
   window: *const c_void,
   app: *mut u8,
) {
   let _ = std::panic::catch_unwind(|| {
      if phase == crate::modal::PHASE_BUBBLE && crate::modal::hovered(hitbox, window) {
         // Closing a card that opens something must not open it too.
         // SAFETY: GPUI hands the listener its live `App`.
         unsafe { crate::modal::stop_propagation(app) };
         dismiss(data as u64);
      }
   });
}

/// A whole card's mouse-down listener, with its banner's ID like
/// [`CLOSE_VTBL`].
static CARD_VTBL: RcFnVtbl = RcFnVtbl {
   drop_in_place: noop_drop as *const c_void,
   size:          0,
   align:         1,
   call_once:     card_press as *const c_void,
   call_mut:      card_press as *const c_void,
   call:          card_press as *const c_void,
   extra:         std::ptr::null(),
};

/// Rust ABI like the `Fn::call` slot it fills, see `modal::scrim_press`.
unsafe fn card_press(
   data: *const u8,
   _event: *mut u8,
   phase: u8,
   hitbox: *const c_void,
   window: *const c_void,
   app: *mut u8,
) {
   let _ = std::panic::catch_unwind(|| {
      if phase != crate::modal::PHASE_BUBBLE || !crate::modal::hovered(hitbox, window) {
         return;
      }
      // SAFETY: GPUI hands the listener its live `App`.
      unsafe { crate::modal::stop_propagation(app) };
      let id = data as u64;
      let wasm = shown()
         .iter()
         .find(|shown| shown.id == id)
         .and_then(|shown| shown.notice.place.wasm);
      if dismiss(id)
         && let Some(wasm) = wasm
      {
         // Off the render thread, as button presses are.
         std::thread::spawn(move || phoenix_runtime::wasm_button_pressed(wasm));
      }
   });
}

/// Ends `header` with a plain `×` that closes banner `id`, light enough to keep
/// the header as tall as its text.
fn push_close(header: RawDiv, id: u64, muted: phoenix_themes::Color) -> Option<RawDiv> {
   let mut cross = match gpui::svg_any(
      "icons/XSmall.svg",
      gpui_px(16.0),
      crate::mana_theme::color_to_hsla(muted, None),
   ) {
      Some(mut glyph) => {
         let mut cross = gpui::raw_div()?;
         gpui::push_any(&mut cross, &mut glyph).then_some(cross)?
      },
      None => text("\u{d7}", crate::mana_theme::color_to_argb(muted), 20.0)?,
   };
   gpui::style_div(&mut cross, |s| {
      s.pad_xy(2.0, 2.0);
      s.set(s.at.mouse_cursor, CURSOR_POINTING_HAND);
   });
   crate::modal::listen_mouse_down(&mut cross, id as *mut u8, &CLOSE_VTBL)
      .then(|| gpui::push_div(header, cross))
}

/// How many banners wait behind the shown ones, in a pill on the right styled
/// like the cards, so it stays readable over chat and pictures.
fn waiting_pill(waiting: usize) -> Option<RawDiv> {
   let radius = f32::from(crate::window::load().notice_radius).min(12.0);
   let pal = crate::mana_theme::sunbird_palette();
   let mut pill = text(
      &format!("+{waiting} more"),
      body_text(&pal),
      12.0,
   )?;
   gpui::style_div(&mut pill, |s| {
      s.lengths(&[s.at.padding[0], s.at.padding[2]], gpui_px(2.0));
      s.lengths(&[s.at.padding[1], s.at.padding[3]], gpui_px(8.0));
      s.lengths(&s.at.corner_radii, gpui_px(radius));
      s.lengths(&s.at.border_widths, gpui_px(EDGE));
      s.hsla(s.at.border_color, crate::mana_theme::color_to_hsla(pal.border, None));
      s.solid_background(surface(100));
   });
   // An empty first child pushes the pill to the right.
   let row = gpui::push_div(gpui::h_row(0.0, true)?, gpui::raw_div()?);
   on_glass(row, pill, radius, 1.0)
}

/// How far banners blur what is behind them, in pixels, or `None` where they
/// are solid.
fn blur() -> Option<f32> {
   let blur = crate::window::load().notice_blur;
   (blur > 0 && gpui::can_blur()).then(|| f32::from(blur))
}

/// `share` of the way from `from` to `to`.
fn mix(from: Color, to: Color, share: f32) -> Color {
   let step = |from: u8, to: u8| {
      (f32::from(to) - f32::from(from))
         .mul_add(share, f32::from(from))
         .round() as u8
   };
   Color::rgb(step(from.r, to.r), step(from.g, to.g), step(from.b, to.b))
}

/// Solid banners sit on the theme's darkest base, as Discord's own popouts do.
/// Over a blur that base would only darken what is behind, which looks like
/// flat paint on a dark theme, so glass takes a lighter tint.
fn surface(opacity: u8) -> [f32; 4] {
   /// How far the tint goes from the darkest base to the edge's colour.
   const LIFT: f32 = 0.6;
   let pal = crate::mana_theme::sunbird_palette();
   let (tint, full) = if blur().is_some() {
      let full = f32::from(crate::window::load().notice_opacity) / 100.0;
      (mix(pal.bg_code, pal.border, LIFT), full)
   } else {
      (pal.bg_code, 0.98)
   };
   crate::mana_theme::color_to_hsla(tint, Some(full * f32::from(opacity) / 100.0))
}

/// A banner's small text, brighter than the theme's quiet text so it reads
/// over whatever the glass shows.
fn body_text(pal: &SunbirdPalette) -> u32 {
   crate::mana_theme::color_to_argb(mix(pal.text_muted, pal.text, 0.5))
}

/// How Discord's own pop-up cards are drawn to match the banners.
#[cfg(all(windows, x86_desktop))]
pub struct SheetLook {
   pub fill:   [f32; 4],
   pub border: [f32; 4],
   pub edge:   f32,
   pub radius: f32,
}

#[cfg(all(windows, x86_desktop))]
pub fn sheet_look() -> SheetLook {
   let pal = crate::mana_theme::sunbird_palette();
   SheetLook {
      fill:   crate::mana_theme::color_to_hsla(pal.bg_code, Some(1.0)),
      border: crate::mana_theme::color_to_hsla(pal.border, None),
      edge:   EDGE,
      radius: f32::from(crate::window::load().notice_radius),
   }
}

/// Puts `div`, whose corners are `radius`, in `parent` over a blur of what is
/// behind it, `open` of the way in.
fn on_glass(mut parent: RawDiv, div: RawDiv, radius: f32, open: f32) -> Option<RawDiv> {
   let Some(blur) = blur() else {
      return Some(gpui::push_div(parent, div));
   };
   let mut glass = gpui::backdrop_blurred(div, [radius; 4], blur * open)?;
   gpui::push_any(&mut parent, &mut glass).then_some(parent)
}

/// A pill-shaped sheet of notice glass that fills whatever it is pushed into,
/// or `None` where notices are solid.
#[cfg(x86_desktop)]
pub fn glass_sheet() -> Option<RawDiv> {
   /// Discord's one-line pop-up is 40 px high.
   const ROUND: f32 = 20.0;
   let blur = blur()?;
   let pal = crate::mana_theme::sunbird_palette();
   let mut fill = gpui::raw_div()?;
   gpui::style_div(&mut fill, |s| {
      s.lengths(&s.at.size, W_FULL);
      s.lengths(&s.at.corner_radii, gpui_px(ROUND));
      s.lengths(&s.at.border_widths, gpui_px(EDGE));
      s.hsla(s.at.border_color, crate::mana_theme::color_to_hsla(pal.border, None));
      s.solid_background(surface(100));
   });
   let mut glass = gpui::backdrop_blurred(fill, [ROUND; 4], blur)?;
   let mut sheet = gpui::raw_div()?;
   gpui::style_div(&mut sheet, |s| {
      s.set(s.at.position, POSITION_ABSOLUTE);
      s.lengths(&s.at.inset, gpui_px(0.0));
      s.lengths(&s.at.size, W_FULL);
   });
   gpui::push_any(&mut sheet, &mut glass).then_some(sheet)
}

/// `card` on its glass, `open` of the way in from its side of the window.
fn arrive(card: RawDiv, corner: Corner, radius: f32, open: f32) -> Option<RawDiv> {
   let mut place = gpui::raw_div()?;
   if open < 1.0 {
      let slides = crate::window::load().notice_motion == NoticeMotion::Slide;
      let away = SLIDE * (1.0 - open);
      let left = match corner {
         Corner::BottomRight | Corner::TopRight => away,
         Corner::BottomLeft | Corner::TopLeft => -away,
      };
      gpui::style_div(&mut place, |s| {
         s.float(s.at.opacity, open);
         if slides {
            s.set(s.at.position, POSITION_RELATIVE);
            s.length(s.at.inset[3], gpui_px(left));
         }
      });
   }
   on_glass(place, card, radius, open)
}

fn right_aligned(child: RawDiv) -> Option<RawDiv> {
   let row = gpui::push_div(gpui::h_row(0.0, true)?, gpui::raw_div()?);
   Some(gpui::push_div(row, child))
}

fn text(text: &str, argb: u32, font_px: f32) -> Option<RawDiv> {
   let mut div = gpui::raw_div()?;
   gpui::style_div(&mut div, |s| {
      s.length(s.at.font_size, gpui_px(font_px));
      s.length(s.at.line_height, gpui_px(font_px + 5.0));
      s.hsla(s.at.text_color, argb_to_hsla(argb));
   });
   let mut any = gpui::str_to_any(text)?;
   gpui::push_any(&mut div, &mut any).then_some(div)
}

/// A banner's title. Mana's own `TextBlock` leaves a line for a subtitle even
/// when it has none, so it only stands in where text has no weight to set.
fn title(words: &str, argb: u32) -> Option<RawDiv> {
   const MEDIUM: f32 = 500.0;
   let mut line = text(words, argb, 16.0)?;
   let mut weighted = false;
   gpui::style_div(&mut line, |s| {
      if let Some(field) = s.at.font_weight {
         // `Some(FontWeight(weight))`, laid out as `Some(f32)`.
         s.float(field, MEDIUM);
         weighted = true;
      }
   });
   if weighted {
      Some(line)
   } else {
      gpui::text_block(words, "")
   }
}

/// One banner. Button IDs go by `slot`, so they stay a handful however many
/// banners come and go.
fn banner(slot: usize, card: &Card) -> Option<RawDiv> {
   const ALIGN_START: u8 = 2;
   let Card { id, ref notice, left, open } = *card;
   let radius = f32::from(crate::window::load().notice_radius);
   let pal = crate::mana_theme::sunbird_palette();
   let accent_hsla = notice.accent.map_or_else(
      || crate::mana_theme::color_to_hsla(pal.accent, None),
      argb_to_hsla,
   );

   let mut words = gpui::raw_div()?;
   gpui::style_div(&mut words, |s| {
      s.length(s.at.min_size[0], gpui_px(0.0));
      s.float(s.at.flex_shrink, 1.0);
   });
   words = gpui::push_div(words, title(&notice.title, crate::mana_theme::color_to_argb(pal.text))?);
   if let Some(body) = notice.body.as_deref().filter(|body| !body.is_empty()) {
      let mut body = text(body, body_text(&pal), 14.0)?;
      gpui::style_div(&mut body, |s| s.length(s.at.padding[0], gpui_px(4.0)));
      words = gpui::push_div(words, body);
   }
   let mut heading = gpui::h_row(8.0, true)?;
   gpui::style_div(&mut heading, |s| s.set(s.at.align_items, ALIGN_START));
   // The heading spreads its children apart, so a picture goes in a row of its
   // own with the words, which keep the left edge.
   let picture = notice.picture.as_ref().and_then(|picture| {
      let radius = if picture.round {
         PICTURE / 2.0
      } else {
         PICTURE_RADIUS
      };
      gpui::image_any(&picture.url, PICTURE, PICTURE, radius)
   });
   if let Some(mut picture) = picture {
      let mut lead = gpui::h_row(12.0, false)?;
      gpui::style_div(&mut lead, |s| {
         s.set(s.at.align_items, ALIGN_START);
         s.length(s.at.min_size[0], gpui_px(0.0));
         s.float(s.at.flex_shrink, 1.0);
      });
      gpui::push_any(&mut lead, &mut picture);
      heading = gpui::push_div(heading, gpui::push_div(lead, words));
   } else {
      heading = gpui::push_div(heading, words);
   }
   heading = push_close(heading, id, pal.text_muted)?;

   let mut card = gpui::v_stack(10.0)?;
   gpui::style_div(&mut card, |s| {
      s.lengths(&s.at.padding, gpui_px(16.0));
      s.lengths(&s.at.corner_radii, gpui_px(radius));
      s.lengths(&s.at.border_widths, gpui_px(EDGE));
      s.hsla(s.at.border_color, crate::mana_theme::color_to_hsla(pal.border, None));
      s.solid_background(surface(notice.place.opacity));
      if notice.place.press {
         s.set(s.at.mouse_cursor, CURSOR_POINTING_HAND);
      }
   });
   #[cfg(x86_desktop)]
   gpui::hover_style(&mut card, &format!("sunbird-notice-{slot}-card"), |s| {
      s.hsla(s.at.border_color, accent_hsla);
   });
   if notice.place.press {
      crate::modal::listen_mouse_down(&mut card, id as *mut u8, &CARD_VTBL);
   }
   card = gpui::push_div(card, heading);
   if notice.pressable || !notice.actions.is_empty() {
      let mut buttons = gpui::h_row(8.0, false)?;
      if notice.pressable
         && let Some(open) = gpui::build_raw_button(
            &format!("sunbird-notice-{slot}-open"),
            "Open",
            BtnVariant::Primary,
            BtnSize::Small,
            &raw const BUTTON_VTBL,
            id,
         )
      {
         buttons = gpui::push_raw_button(buttons, open);
      }
      for (index, action) in notice.actions.iter().enumerate().take(1 << ACTION_BITS) {
         let variant = if action.primary {
            BtnVariant::Primary
         } else {
            BtnVariant::Secondary
         };
         if let Some(button) = gpui::build_raw_button(
            &format!("sunbird-notice-{slot}-action-{index}"),
            &action.label,
            variant,
            BtnSize::Small,
            &raw const ACTION_VTBL,
            (id << ACTION_BITS) | index as u64,
         ) {
            buttons = gpui::push_raw_button(buttons, button);
         }
      }
      card = gpui::push_div(card, right_aligned(buttons)?);
   }
   // What is left of a timed banner, shrinking toward its close.
   if let Some(left) = left {
      // GPUI clips no children, so the bar keeps clear of the rounded corners.
      let mut track = gpui::raw_div()?;
      gpui::style_div(&mut track, |s| {
         s.set(s.at.position, POSITION_ABSOLUTE);
         s.lengths(&[s.at.inset[1], s.at.inset[3]], gpui_px(RADIUS));
         s.length(s.at.inset[2], gpui_px(0.0));
      });
      let mut bar = gpui::raw_div()?;
      gpui::style_div(&mut bar, |s| {
         s.length(s.at.size[0], gpui::fraction(left));
         s.length(s.at.size[1], gpui_px(2.0));
         s.lengths(&s.at.corner_radii, gpui_px(1.0));
         s.solid_background(accent_hsla);
      });
      card = gpui::push_div(card, gpui::push_div(track, bar));
   }
   arrive(card, notice.place.corner, radius, open)
}

/// The newest banners still up, in one stack for each corner with any, under a
/// count of those waiting there.
///
/// # Safety
///
/// Called during a GPUI render with its live `window` and `app` pointers.
pub unsafe fn build(window: *mut c_void, app: *mut c_void) -> Vec<RawDiv> {
   let now = Instant::now();
   let (opening, closing) = (paced(OPEN_MS), paced(CLOSE_MS));
   let mut corners: Vec<(Corner, Vec<Card>, usize)> = Vec::new();
   {
      let mut shown = shown();
      if shown.is_empty() {
         return Vec::new();
      }
      let mut started = false;
      let up = up(&shown);
      for (entry, up) in shown.iter_mut().zip(up) {
         let corner = entry.notice.place.corner;
         let index = corners
            .iter()
            .position(|(other, ..)| *other == corner)
            .unwrap_or_else(|| {
               corners.push((corner, Vec::new(), 0));
               corners.len() - 1
            });
         if !up {
            corners[index].2 += 1;
            continue;
         }
         if entry.until.is_none()
            && let Some(duration) = entry.notice.duration
         {
            // A `durationMs` past what `Instant` holds stays until closed.
            entry.until = now.checked_add(duration);
            started |= entry.until.is_some();
         }
         let opened = *entry.opened.get_or_insert(now);
         let gone = entry.closed.map_or(0.0, |closed| eased(closed, now, closing));
         let open = eased(opened, now, opening) * (1.0 - gone);
         let left = entry
            .until
            .zip(entry.notice.duration)
            .map(|(until, duration)| {
               (until.saturating_duration_since(now).as_secs_f32()
                  / duration.as_secs_f32().max(f32::EPSILON))
               .clamp(0.0, 1.0)
            });
         corners[index].1.push(Card {
            id: entry.id,
            notice: Arc::clone(&entry.notice),
            left,
            open,
         });
      }
      drop(shown);
      if started {
         WAKE.notify_one();
      }
   }
   let animating = corners
      .iter()
      .flat_map(|(_, cards, _)| cards)
      .any(|card| card.open < 1.0 || card.left.is_some_and(|left| left > 0.0));
   // Button IDs go by slot, so the slots count on across corners.
   let mut slot = 0;
   let stacks = corners
      .iter()
      .filter_map(|(corner, cards, waiting)| {
         let first = slot;
         slot += cards.len();
         stack(*corner, cards, *waiting, first)
      })
      .collect();
   if animating {
      // SAFETY: the render's live window and app, as supplied by the caller.
      unsafe { crate::modal::request_animation_frame(window, app) };
   }
   stacks
}

/// A banner to draw.
struct Card {
   id:     u64,
   notice: Arc<Notice>,
   /// The share of its time left.
   left:   Option<f32>,
   /// How far in it is, from 0 to 1.
   open:   f32,
}

/// One corner's `cards`, whose buttons take slots from `first` on.
fn stack(corner: Corner, cards: &[Card], waiting: usize, first: usize) -> Option<RawDiv> {
   let width = if cards.iter().any(|card| card.notice.actions.len() + usize::from(card.notice.pressable) > 2) {
      WIDE
   } else {
      WIDTH
   };
   let mut stack = gpui::v_stack(8.0)?;
   // Insets go top, right, bottom, left.
   let sides = match corner {
      Corner::BottomRight => [2, 1],
      Corner::BottomLeft => [2, 3],
      Corner::TopRight => [0, 1],
      Corner::TopLeft => [0, 3],
   };
   gpui::style_div(&mut stack, |s| {
      s.set(s.at.position, POSITION_ABSOLUTE);
      for side in sides {
         // Below the title bar's buttons at the top.
         let margin = if side == 0 { TOP_MARGIN } else { MARGIN };
         s.length(s.at.inset[side], gpui_px(margin));
      }
      s.length(s.at.size[0], gpui_px(width));
   });
   // A press on a banner stays on it: under Settings lies its backdrop, which
   // would close Settings, and elsewhere the chat.
   crate::modal::swallow_presses(&mut stack);
   if waiting > 0 {
      stack = gpui::push_div(stack, waiting_pill(waiting)?);
   }
   for (index, card) in cards.iter().enumerate() {
      if let Some(banner) = banner(first + index, card) {
         stack = gpui::push_div(stack, banner);
      }
   }
   Some(stack)
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn a_mix_runs_between_its_colours() {
      let (dark, edge) = (Color::rgb(17, 17, 27), Color::rgb(69, 71, 90));
      assert_eq!(mix(dark, edge, 0.0), dark);
      assert_eq!(mix(dark, edge, 1.0), edge);
      assert_eq!(mix(edge, dark, 1.0), dark);
      assert_eq!(mix(dark, edge, 0.5), Color::rgb(43, 44, 59));
   }

   #[test]
   fn motion_eases_from_shut_to_open() {
      let start = Instant::now();
      let length = Duration::from_millis(100);
      assert_eq!(eased(start, start, length), 0.0);
      let half = eased(start, start + length / 2, length);
      assert!(half > 0.5 && half < 1.0);
      assert_eq!(eased(start, start + length * 3, length), 1.0);
      assert_eq!(eased(start, start, Duration::ZERO), 1.0);
   }

   #[test]
   fn a_closing_banner_closes_once() {
      let entry = |id| Shown {
         id,
         notice: Arc::new(Notice::plain("Test", "Title", None)),
         until: None,
         opened: Some(Instant::now()),
         closed: None,
      };
      let mut kept = vec![entry(1), entry(2)];
      kept[0].closed = Some(Instant::now());
      assert!(!close(&mut kept, |shown| shown.id == 1));
      assert!(close(&mut kept, |shown| shown.id == 2));
      assert!(!close(&mut kept, |shown| shown.id == 2));
   }

   #[test]
   fn each_corner_draws_its_newest() {
      const RIGHT: Corner = Corner::BottomRight;
      const LEFT: Corner = Corner::BottomLeft;
      assert_eq!(drawn(&[]), Vec::<bool>::new());
      assert_eq!(drawn(&[(RIGHT, 3); 4]), [false, true, true, true]);
      // Another corner's banners take no room in this one.
      assert_eq!(drawn(&[(RIGHT, 1), (LEFT, 1), (LEFT, 1)]), [true, false, true]);
      // The newest banner decides for its corner.
      assert_eq!(drawn(&[(LEFT, 5), (LEFT, 5), (LEFT, 2)]), [false, true, true]);
      assert_eq!(drawn(&[(LEFT, 1), (LEFT, 1), (LEFT, 5)]), [true, true, true]);
   }
}
