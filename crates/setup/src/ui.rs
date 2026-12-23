//! Setup's one window, drawn by hand in Catppuccin Mocha: GDI+ for the
//! rounded shapes, GDI for text. The work runs on a thread so the window
//! keeps painting, and reports back with `WM_APP`.

use std::{
   ffi::c_void,
   fs,
   io,
   path::{
      Path,
      PathBuf,
   },
   ptr,
   sync::{
      Mutex,
      atomic::{
         AtomicIsize,
         Ordering,
      },
   },
   thread,
};

use crate::{
   actions::{
      self,
      Task,
   },
   files,
   picker,
   system::{self, wide},
   updates::{self, Channel, Release},
};

// --- Catppuccin Mocha -------------------------------------------------------

const fn rgb(hex: u32) -> u32 {
   // COLORREF is 0x00BBGGRR.
   ((hex & 0xFF) << 16) | (hex & 0xFF00) | ((hex >> 16) & 0xFF)
}
const fn argb(hex: u32) -> u32 {
   0xFF00_0000 | hex
}
const BASE: u32 = 0x1e1e2e;
const MANTLE: u32 = 0x181825;
const CRUST: u32 = 0x11111b;
const SURFACE0: u32 = 0x313244;
const SURFACE1: u32 = 0x45475a;
const SURFACE2: u32 = 0x585b70;
const SUBTEXT1: u32 = 0xbac2de;
const TEXT: u32 = 0xcdd6f4;
const MAUVE: u32 = 0xcba6f7;
const LAVENDER: u32 = 0xb4befe;
const RED: u32 = 0xf38ba8;
const GREEN: u32 = 0xa6e3a1;
const BLUE: u32 = 0x89b4fa;

// --- Win32 ------------------------------------------------------------------

type Hwnd = isize;
type Hdc = isize;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Rect {
   left:   i32,
   top:    i32,
   right:  i32,
   bottom: i32,
}

#[repr(C)]
struct WndClassEx {
   size:       u32,
   style:      u32,
   proc:       unsafe extern "system" fn(Hwnd, u32, usize, isize) -> isize,
   cls_extra:  i32,
   wnd_extra:  i32,
   instance:   isize,
   icon:       isize,
   cursor:     isize,
   background: isize,
   menu:       *const u16,
   class:      *const u16,
   icon_small: isize,
}

#[repr(C)]
struct Msg {
   hwnd:    Hwnd,
   message: u32,
   wparam:  usize,
   lparam:  isize,
   time:    u32,
   pt:      [i32; 2],
   private: u32,
}

#[repr(C)]
struct PaintStruct {
   hdc:      Hdc,
   erase:    i32,
   paint:    Rect,
   restore:  i32,
   inc:      i32,
   reserved: [u8; 32],
}

#[repr(C)]
struct TrackMouseEvent {
   size:  u32,
   flags: u32,
   hwnd:  Hwnd,
   hover: u32,
}

#[repr(C)]
struct BitmapInfoHeader {
   size:        u32,
   width:       i32,
   height:      i32,
   planes:      u16,
   bit_count:   u16,
   compression: u32,
   size_image:  u32,
   x_ppm:       i32,
   y_ppm:       i32,
   clr_used:    u32,
   clr_imp:     u32,
}

#[repr(C)]
struct GdiplusStartupInput {
   version:           u32,
   callback:          *const c_void,
   no_thread:         i32,
   no_codecs:         i32,
}

#[repr(C)]
struct HighContrast {
   size:   u32,
   flags:  u32,
   scheme: *mut u16,
}

#[link(name = "user32")]
unsafe extern "system" {
   fn RegisterClassExW(class: *const WndClassEx) -> u16;
   fn UnregisterClassW(class: *const u16, instance: isize) -> i32;
   fn CreateWindowExW(
      ex: u32,
      class: *const u16,
      title: *const u16,
      style: u32,
      x: i32,
      y: i32,
      w: i32,
      h: i32,
      parent: Hwnd,
      menu: isize,
      instance: isize,
      param: *const c_void,
   ) -> Hwnd;
   fn DefWindowProcW(hwnd: Hwnd, msg: u32, wparam: usize, lparam: isize) -> isize;
   fn GetMessageW(msg: *mut Msg, hwnd: Hwnd, min: u32, max: u32) -> i32;
   fn TranslateMessage(msg: *const Msg) -> i32;
   fn DispatchMessageW(msg: *const Msg) -> isize;
   fn PostQuitMessage(code: i32);
   fn PostMessageW(hwnd: Hwnd, msg: u32, wparam: usize, lparam: isize) -> i32;
   fn ShowWindow(hwnd: Hwnd, cmd: i32) -> i32;
   fn DestroyWindow(hwnd: Hwnd) -> i32;
   fn InvalidateRect(hwnd: Hwnd, rect: *const Rect, erase: i32) -> i32;
   fn BeginPaint(hwnd: Hwnd, ps: *mut PaintStruct) -> Hdc;
   fn EndPaint(hwnd: Hwnd, ps: *const PaintStruct) -> i32;
   fn GetClientRect(hwnd: Hwnd, rect: *mut Rect) -> i32;
   fn LoadCursorW(instance: isize, name: *const u16) -> isize;
   fn SetCursor(cursor: isize) -> isize;
   fn TrackMouseEvent(track: *mut TrackMouseEvent) -> i32;
   fn SetProcessDpiAwarenessContext(context: isize) -> i32;
   fn GetDpiForWindow(hwnd: Hwnd) -> u32;
   fn GetDpiForSystem() -> u32;
   fn GetSystemMetricsForDpi(index: i32, dpi: u32) -> i32;
   fn GetKeyState(key: i32) -> i16;
   fn GetSysColor(index: i32) -> u32;
   fn CreateIconFromResourceEx(bits: *const u8, len: u32, icon: i32, version: u32, w: i32, h: i32, flags: u32) -> isize;
   fn DestroyIcon(icon: isize) -> i32;
   fn DrawIconEx(dc: Hdc, x: i32, y: i32, icon: isize, w: i32, h: i32, step: u32, brush: isize, flags: u32) -> i32;
   fn AdjustWindowRectExForDpi(rect: *mut Rect, style: u32, menu: i32, ex: u32, dpi: u32) -> i32;
   fn SystemParametersInfoW(action: u32, param: u32, out: *mut c_void, ini: u32) -> i32;
   fn SetWindowPos(hwnd: Hwnd, after: Hwnd, x: i32, y: i32, w: i32, h: i32, flags: u32) -> i32;
   fn FillRect(dc: Hdc, rect: *const Rect, brush: isize) -> i32;
   fn DrawTextW(dc: Hdc, text: *const u16, len: i32, rect: *mut Rect, format: u32) -> i32;
}

#[link(name = "gdi32")]
unsafe extern "system" {
   fn CreateCompatibleDC(dc: Hdc) -> Hdc;
   fn CreateCompatibleBitmap(dc: Hdc, w: i32, h: i32) -> isize;
   fn CreateDIBSection(dc: Hdc, info: *const BitmapInfoHeader, usage: u32, bits: *mut *mut c_void, section: isize, offset: u32) -> isize;
   fn SelectObject(dc: Hdc, object: isize) -> isize;
   fn DeleteObject(object: isize) -> i32;
   fn DeleteDC(dc: Hdc) -> i32;
   fn BitBlt(dst: Hdc, x: i32, y: i32, w: i32, h: i32, src: Hdc, sx: i32, sy: i32, rop: u32) -> i32;
   fn CreateSolidBrush(color: u32) -> isize;
   fn SetBkMode(dc: Hdc, mode: i32) -> i32;
   fn SetTextColor(dc: Hdc, color: u32) -> u32;
   fn CreateFontW(
      height: i32,
      width: i32,
      escapement: i32,
      orientation: i32,
      weight: i32,
      italic: u32,
      underline: u32,
      strike: u32,
      charset: u32,
      out_precision: u32,
      clip_precision: u32,
      quality: u32,
      pitch: u32,
      face: *const u16,
   ) -> isize;
}

#[link(name = "dwmapi")]
unsafe extern "system" {
   fn DwmSetWindowAttribute(hwnd: Hwnd, attribute: u32, value: *const c_void, size: u32) -> i32;
}

#[link(name = "gdiplus")]
unsafe extern "system" {
   fn GdiplusStartup(token: *mut usize, input: *const GdiplusStartupInput, output: *mut c_void) -> i32;
   fn GdipCreateFromHDC(dc: Hdc, graphics: *mut *mut c_void) -> i32;
   fn GdipDeleteGraphics(graphics: *mut c_void) -> i32;
   fn GdipSetSmoothingMode(graphics: *mut c_void, mode: i32) -> i32;
   fn GdipCreateSolidFill(color: u32, brush: *mut *mut c_void) -> i32;
   fn GdipDeleteBrush(brush: *mut c_void) -> i32;
   fn GdipCreatePen1(color: u32, width: f32, unit: i32, pen: *mut *mut c_void) -> i32;
   fn GdipDeletePen(pen: *mut c_void) -> i32;
   fn GdipCreatePath(fill: i32, path: *mut *mut c_void) -> i32;
   fn GdipDeletePath(path: *mut c_void) -> i32;
   fn GdipAddPathArc(path: *mut c_void, x: f32, y: f32, w: f32, h: f32, start: f32, sweep: f32) -> i32;
   fn GdipClosePathFigure(path: *mut c_void) -> i32;
   fn GdipFillPath(graphics: *mut c_void, brush: *mut c_void, path: *mut c_void) -> i32;
   fn GdipDrawPath(graphics: *mut c_void, pen: *mut c_void, path: *mut c_void) -> i32;
}

#[link(name = "kernel32")]
unsafe extern "system" {
   fn GetModuleHandleW(name: *const u16) -> isize;
}

const WM_DESTROY: u32 = 0x0002;
const WM_PAINT: u32 = 0x000F;
const WM_CLOSE: u32 = 0x0010;
const WM_ERASEBKGND: u32 = 0x0014;
const WM_SETCURSOR: u32 = 0x0020;
const WM_SETFOCUS: u32 = 0x0007;
const WM_KILLFOCUS: u32 = 0x0008;
const WM_SETTINGCHANGE: u32 = 0x001A;
const WM_SYSCOLORCHANGE: u32 = 0x0015;
const WM_KEYDOWN: u32 = 0x0100;
const WM_MOUSEMOVE: u32 = 0x0200;
const WM_LBUTTONDOWN: u32 = 0x0201;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_MOUSELEAVE: u32 = 0x02A3;
const WM_DPICHANGED: u32 = 0x02E0;
const WM_APP: u32 = 0x8000;
const VK_TAB: usize = 0x09;
const VK_RETURN: usize = 0x0D;
const VK_SHIFT: i32 = 0x10;
const VK_ESCAPE: usize = 0x1B;
const VK_SPACE: usize = 0x20;
const VK_LEFT: usize = 0x25;
const VK_RIGHT: usize = 0x27;
const STYLE: u32 = 0x00C0_0000 | 0x0008_0000 | 0x0002_0000; // caption, system menu, minimize
const DT_WORDBREAK: u32 = 0x10;
const DT_CENTER: u32 = 0x01;
const DT_VCENTER: u32 = 0x04;
const DT_SINGLELINE: u32 = 0x20;
const DT_END_ELLIPSIS: u32 = 0x8000;
const DT_NOPREFIX: u32 = 0x800;
const DT_EDITCONTROL: u32 = 0x2000;
/// Wraps long folder paths too, which have no spaces to break at.
const BODY_FORMAT: u32 = DT_WORDBREAK | DT_EDITCONTROL | DT_END_ELLIPSIS;

/// Client size in 96-DPI pixels.
const WIDTH: i32 = 568;
const HEIGHT: i32 = 500;
const PAD: i32 = 28;
const BUTTON_HEIGHT: i32 = 42;
const FOOTER_HEIGHT: i32 = 86;
const HEADER_ICON: i32 = 52;
/// The version choices and the folder button share one row in the panel.
const CHOICE_WIDTH: i32 = 104;
const FOLDER_WIDTH: i32 = 132;
const FOLDER_LEFT: i32 = WIDTH - 2 * (PAD + 16) - FOLDER_WIDTH;

// `halocord.ico` is the green variant. Reuse the blue desktop app artwork.
const APP_ICON: &[u8] = include_bytes!("../../runtime-desktop/src/window/halocord-mocha.ico");

/// A selected PNG frame from the shared, multi-resolution ICO.
struct Icon(isize);

impl Icon {
   fn new(size: i32) -> Self {
      let count = u16::from_le_bytes([APP_ICON[4], APP_ICON[5]]) as usize;
      let frame = APP_ICON[6..6 + 16 * count]
         .chunks_exact(16)
         .find(|entry| entry[0] == 0 || i32::from(entry[0]) >= size)
         .expect("the desktop icon includes a full-size frame");
      let len = u32::from_le_bytes(frame[8..12].try_into().unwrap());
      let offset = u32::from_le_bytes(frame[12..16].try_into().unwrap()) as usize;
      let png = &APP_ICON[offset..offset + len as usize];
      let mut aligned = vec![0u32; png.len().div_ceil(4)];
      // SAFETY: the icon API requires DWORD alignment. The temporary buffer
      // owns enough space for the whole PNG and outlives the call.
      unsafe {
         let bits = aligned.as_mut_ptr().cast::<u8>();
         ptr::copy_nonoverlapping(png.as_ptr(), bits, png.len());
         Self(CreateIconFromResourceEx(bits, len, 1, 0x0003_0000, size, size, 0))
      }
   }
}

impl Drop for Icon {
   fn drop(&mut self) {
      if self.0 != 0 {
         // SAFETY: this handle was created without LR_SHARED and is no longer in use.
         unsafe { DestroyIcon(self.0) };
      }
   }
}

// --- State ------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Screen {
   Install,
   Update,
   Repair,
   Checking,
   Available,
   Current,
   Downloading,
   UpdateError,
   Uninstall,
   /// Asks before moving an install to the newly picked folder.
   Move,
   /// The picked folder can't take an install.
   BadFolder,
   Busy(Task),
   Done(Task),
   Failed(Task),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
   Run(Task),
   Go(Screen),
   /// Picks the version that Install and Check for updates use.
   Choose(Channel),
   /// Installs the picked version where there is none yet.
   Fresh,
   /// Looks up the picked version and asks before replacing the install.
   Check,
   Download,
   Pick,
   Back,
   Open,
   Close,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Look {
   Primary,
   Danger,
   Plain,
   /// One of the version choices, and whether it is the picked one.
   Choice(bool),
}

/// Where a control sits.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Spot {
   /// Counted from the left of the footer, whose buttons share its width on
   /// the first screen and end at its right edge on the others.
   Footer,
   /// Left and width inside the panel's row of choices.
   Row(i32, i32),
}

#[derive(Clone, Copy)]
struct Control {
   label:  &'static str,
   action: Action,
   look:   Look,
   on:     bool,
   spot:   Spot,
}

struct State {
   screen:    Screen,
   installed: Option<String>,
   /// The version picked on the first screen.
   channel:   Channel,
   release:   Option<Release>,
   folder:    String,
   /// A newly picked folder that installing will move to.
   target:    Option<PathBuf>,
   message:   String,
   hover:     Option<usize>,
   pressed:   Option<usize>,
   focus:     usize,
   active:    bool,
   contrast:  bool,
   dpi:       u32,
   icon:      Icon,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);
static RESULT: Mutex<Option<(Task, Result<String, String>)>> = Mutex::new(None);
enum Outcome {
   Checked(Release, bool),
   Applied(String),
}
static UPDATE_RESULT: Mutex<Option<Result<Outcome, String>>> = Mutex::new(None);
static WINDOW: AtomicIsize = AtomicIsize::new(0);

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
   STATE.lock().ok()?.as_mut().map(f)
}

/// The first screen, with or without HaloCord installed.
const fn is_home(screen: Screen) -> bool {
   matches!(screen, Screen::Install | Screen::Update)
}

/// The version this Setup carries, so choosing it needs no second download.
fn own_channel() -> Channel {
   Channel::of(actions::version()).unwrap_or(Channel::Stable)
}

/// Every control on the current screen, left to right and top to bottom.
fn controls(state: &State) -> Vec<Control> {
   if !is_home(state.screen) {
      return footer(state.screen)
         .iter()
         .map(|&(label, action, look)| Control { label, action, look, on: true, spot: Spot::Footer })
         .collect();
   }
   let mut all: Vec<Control> = Channel::ALL
      .into_iter()
      .zip(0..)
      .map(|(channel, i)| {
         Control {
            label:  channel.name(),
            action: Action::Choose(channel),
            look:   Look::Choice(channel == state.channel),
            on:     true,
            spot:   Spot::Row(i * (CHOICE_WIDTH + 8), CHOICE_WIDTH),
         }
      })
      .collect();
   all.push(Control {
      label:  "Change folder",
      action: Action::Pick,
      look:   Look::Plain,
      on:     true,
      spot:   Spot::Row(FOLDER_LEFT, FOLDER_WIDTH),
   });
   let installed = state.installed.as_deref();
   let main = match installed {
      None => ("Install", Action::Fresh),
      Some(version) if Channel::of(version).is_some_and(|channel| channel != state.channel) => {
         (
            match state.channel {
               Channel::Stable => "Install Stable",
               Channel::Nightly => "Install Nightly",
               Channel::Developer => "Install Developer",
            },
            Action::Check,
         )
      },
      Some(_) => ("Check for updates", Action::Check),
   };
   for (label, action, look, on) in [
      (main.0, main.1, Look::Primary, true),
      ("Repair", Action::Go(Screen::Repair), Look::Plain, installed.is_some()),
      ("Uninstall", Action::Go(Screen::Uninstall), Look::Danger, installed.is_some()),
   ] {
      all.push(Control { label, action, look, on, spot: Spot::Footer });
   }
   all
}

/// The main button of a screen, which Enter presses first.
fn first_focus(state: &State) -> usize {
   controls(state)
      .iter()
      .position(|control| control.on && matches!(control.look, Look::Primary | Look::Danger))
      .unwrap_or(0)
}

/// The next control in `step` direction that can be used.
fn next_focus(state: &State, step: isize) -> usize {
   let controls = controls(state);
   let count = controls.len() as isize;
   (1..=count)
      .map(|n| (state.focus as isize + step * n).rem_euclid(count) as usize)
      .find(|&i| controls[i].on)
      .unwrap_or(0)
}

fn footer(screen: Screen) -> &'static [(&'static str, Action, Look)] {
   match screen {
      Screen::Install | Screen::Update => &[],
      Screen::Repair => {
         &[
            ("Back", Action::Back, Look::Plain),
            ("Repair", Action::Run(Task::Install), Look::Primary),
         ]
      },
      Screen::Move => {
         &[
            ("Back", Action::Back, Look::Plain),
            ("Move", Action::Run(Task::Install), Look::Primary),
         ]
      },
      Screen::BadFolder => {
         &[
            ("Back", Action::Back, Look::Plain),
            ("Pick another", Action::Pick, Look::Primary),
         ]
      },
      Screen::Checking | Screen::Downloading | Screen::Busy(_) => &[],
      Screen::Available => {
         &[
            ("Back", Action::Back, Look::Plain),
            ("Install", Action::Download, Look::Primary),
         ]
      },
      Screen::Current | Screen::UpdateError | Screen::Done(Task::Uninstall) => {
         &[
            ("Back", Action::Back, Look::Plain),
            ("Close", Action::Close, Look::Primary),
         ]
      },
      Screen::Uninstall => {
         &[
            ("Back", Action::Back, Look::Plain),
            ("Uninstall", Action::Run(Task::Uninstall), Look::Danger),
         ]
      },
      Screen::Done(Task::Install) => {
         &[
            ("Close", Action::Close, Look::Plain),
            ("Open HaloCord", Action::Open, Look::Primary),
         ]
      },
      Screen::Failed(Task::Install) => {
         &[
            ("Back", Action::Back, Look::Plain),
            ("Try again", Action::Run(Task::Install), Look::Primary),
         ]
      },
      Screen::Failed(Task::Uninstall) => {
         &[
            ("Back", Action::Back, Look::Plain),
            ("Try again", Action::Run(Task::Uninstall), Look::Danger),
         ]
      },
   }
}

fn words(state: &State) -> (String, String) {
   let folder = &state.folder;
   let goes = state.target.as_ref().map_or_else(|| folder.clone(), |dir| dir.display().to_string());
   let mine = actions::version();
   match state.screen {
      Screen::Install => {
         (
            "Install HaloCord".into(),
            format!(
               "HaloCord is not installed yet.\nFolder: {goes}\n\n\
                {} Every HaloCord plugin is included, and updates come through HaloCord.\n\n\
                Your normal Discord stays as it is.",
               state.channel.about()
            ),
         )
      },
      Screen::Update => {
         (
            "HaloCord is installed".into(),
            format!(
               "Installed: {}\nFolder: {folder}\n\n{}\n\n\
                Your plugins, settings and Discord login stay in place.",
               state
                  .installed
                  .as_deref()
                  .map_or_else(|| "Nothing yet".to_owned(), updates::describe),
               state.channel.about()
            ),
         )
      },
      Screen::Repair => (
         "Repair HaloCord?".into(),
         format!(
            "Puts back every HaloCord file from this Setup ({mine}), then makes the shortcuts again.\n\n\
             Your plugins, settings and Discord login stay in place. Restart HaloCord after the repair."
         ),
      ),
      Screen::Checking => {
         (
            "Checking for updates".into(),
            format!("Looking for the newest {} version.", state.channel.name()),
         )
      },
      Screen::Downloading => {
         (
            format!("Installing {}", state.channel.name()),
            "Downloading HaloCord and checking the download before anything changes.\n\n\
             If needed, Setup also downloads Discord (about 230 MB)."
               .into(),
         )
      },
      Screen::Available => ("Install this version?".into(), state.message.clone()),
      Screen::Current => ("You're up to date".into(), state.message.clone()),
      Screen::UpdateError => ("That didn't work".into(), state.message.clone()),
      Screen::Uninstall => {
         (
            "Uninstall HaloCord?".into(),
            "Removes the HaloCord launcher, loader, shortcuts and Apps entry.\n\n\
             Discord, your login, plugins and settings stay in place."
               .into(),
         )
      },
      Screen::Move => {
         (
            "Move HaloCord?".into(),
            format!(
               "From: {folder}\nTo: {goes}\n\nClose Discord first. Your plugins, settings and \
                login stay."
            ),
         )
      },
      Screen::BadFolder => ("Pick another folder".into(), state.message.clone()),
      Screen::Busy(Task::Install) => {
         (
            "Installing".into(),
            format!("Setting up HaloCord in {goes}. If needed, Setup also downloads Discord (about 230 MB)."),
         )
      },
      Screen::Busy(Task::Uninstall) => ("Uninstalling".into(), "Removing HaloCord.".into()),
      Screen::Done(Task::Install) => ("HaloCord is ready".into(), state.message.clone()),
      Screen::Done(Task::Uninstall) => {
         (
            "HaloCord is uninstalled".into(),
            state.message.clone(),
         )
      },
      Screen::Failed(_) => ("That didn't work".into(), state.message.clone()),
   }
}

// --- Drawing ----------------------------------------------------------------

fn scale(v: i32, dpi: u32) -> i32 {
   (i64::from(v) * i64::from(dpi) / 96) as i32
}

/// Where the row of version choices starts.
fn row_top(height: i32, dpi: u32) -> i32 {
   height - scale(FOOTER_HEIGHT + 12 + 16 + BUTTON_HEIGHT, dpi)
}

fn control_rects(state: &State, width: i32, height: i32) -> Vec<Rect> {
   let dpi = state.dpi;
   let controls = controls(state);
   let (h, gap, pad) = (scale(BUTTON_HEIGHT, dpi), scale(8, dpi), scale(PAD, dpi));
   let count = controls.iter().filter(|control| control.spot == Spot::Footer).count() as i32;
   let share = (width - 2 * pad - (count - 1) * gap) / count.max(1);
   let w = if is_home(state.screen) { share } else { share.min(scale(144, dpi)) };
   let top = height - scale(FOOTER_HEIGHT - (FOOTER_HEIGHT - BUTTON_HEIGHT) / 2, dpi);
   let mut left = width - pad - count * w - (count - 1) * gap;
   controls
      .iter()
      .map(|control| {
         match control.spot {
            Spot::Footer => {
               let rect = Rect { left, top, right: left + w, bottom: top + h };
               left += w + gap;
               rect
            },
            Spot::Row(x, w) => {
               let left = scale(PAD + 16 + x, dpi);
               let top = row_top(height, dpi);
               Rect { left, top, right: left + scale(w, dpi), bottom: top + h }
            },
         }
      })
      .collect()
}

struct Gdip(*mut c_void);

impl Gdip {
   fn new(dc: Hdc) -> Option<Self> {
      let mut graphics = ptr::null_mut();
      // SAFETY: `dc` is a live device context.
      if unsafe { GdipCreateFromHDC(dc, &raw mut graphics) } != 0 {
         return None;
      }
      // SAFETY: `graphics` was just created.
      unsafe { GdipSetSmoothingMode(graphics, 4) };
      Some(Self(graphics))
   }

   fn rounded(&self, rect: Rect, radius: f32, fill: Option<u32>, line: Option<(u32, f32)>) {
      let mut path = ptr::null_mut();
      // SAFETY: GDI+ objects are created, used and deleted here.
      unsafe {
         if GdipCreatePath(0, &raw mut path) != 0 {
            return;
         }
         let inset = line.map_or(0.0, |(_, w)| w / 2.0);
         let (x, y) = (rect.left as f32 + inset, rect.top as f32 + inset);
         let (w, h) = ((rect.right - rect.left) as f32 - 2.0 * inset, (rect.bottom - rect.top) as f32 - 2.0 * inset);
         let d = (radius * 2.0).min(w).min(h);
         GdipAddPathArc(path, x, y, d, d, 180.0, 90.0);
         GdipAddPathArc(path, x + w - d, y, d, d, 270.0, 90.0);
         GdipAddPathArc(path, x + w - d, y + h - d, d, d, 0.0, 90.0);
         GdipAddPathArc(path, x, y + h - d, d, d, 90.0, 90.0);
         GdipClosePathFigure(path);
         if let Some(color) = fill {
            let mut brush = ptr::null_mut();
            if GdipCreateSolidFill(argb(color), &raw mut brush) == 0 {
               GdipFillPath(self.0, brush, path);
               GdipDeleteBrush(brush);
            }
         }
         if let Some((color, width)) = line {
            let mut pen = ptr::null_mut();
            if GdipCreatePen1(argb(color), width, 2, &raw mut pen) == 0 {
               GdipDrawPath(self.0, pen, path);
               GdipDeletePen(pen);
            }
         }
         GdipDeletePath(path);
      }
   }
}

impl Drop for Gdip {
   fn drop(&mut self) {
      // SAFETY: created in `new`.
      unsafe { GdipDeleteGraphics(self.0) };
   }
}

fn font(px: i32, weight: i32) -> isize {
   // SAFETY: the face name is NUL-terminated and outlives the call.
   unsafe { CreateFontW(-px, 0, 0, 0, weight, 0, 0, 0, 1, 0, 0, 5, 0, wide("Segoe UI").as_ptr()) }
}

fn text(dc: Hdc, words: &str, mut rect: Rect, px: i32, weight: i32, color: u32, format: u32) {
   let font = font(px, weight);
   let wide: Vec<u16> = words.encode_utf16().collect();
   // SAFETY: `dc` is live; the font is selected, used and deleted here.
   unsafe {
      let old = SelectObject(dc, font);
      SetTextColor(dc, rgb(color));
      DrawTextW(dc, wide.as_ptr(), wide.len() as i32, &raw mut rect, format | DT_NOPREFIX);
      SelectObject(dc, old);
      DeleteObject(font);
   }
}

fn body_rect(screen: Screen, width: i32, height: i32, dpi: u32) -> Rect {
   let bottom =
      if is_home(screen) { row_top(height, dpi) - scale(34, dpi) } else { height - scale(FOOTER_HEIGHT + 28, dpi) };
   Rect {
      left:   scale(PAD + 16, dpi),
      top:    scale(113, dpi),
      right:  width - scale(PAD + 16, dpi),
      bottom,
   }
}

/// `color` at 40% over `under`, for a control that can't be used yet.
const fn faded(color: u32, under: u32) -> u32 {
   let mut out = 0;
   let mut shift = 0;
   while shift < 24 {
      let (a, b) = ((color >> shift) & 0xff, (under >> shift) & 0xff);
      out |= ((a * 2 + b * 3) / 5) << shift;
      shift += 8;
   }
   out
}

fn high_contrast() -> bool {
   let size = size_of::<HighContrast>() as u32;
   let mut setting = HighContrast { size, flags: 0, scheme: ptr::null_mut() };
   // SAFETY: the writable HIGHCONTRASTW structure has the required size.
   let result = unsafe { SystemParametersInfoW(0x0042, size, (&raw mut setting).cast(), 0) };
   result != 0 && setting.flags & 1 != 0
}

/// Draws the whole window into `dc`, `width` by `height` pixels.
fn paint(dc: Hdc, width: i32, height: i32, state: &State) {
   let dpi = state.dpi;
   let s = |v| scale(v, dpi);
   let full = Rect { left: 0, top: 0, right: width, bottom: height };
   let footer = Rect { left: 0, top: height - s(FOOTER_HEIGHT), right: width, bottom: height };
   let controls = controls(state);
   let rects = control_rects(state, width, height);
   // SAFETY: the indices name standard color roles. rgb converts COLORREF back to RGB here.
   let themed = |mocha, system| if state.contrast { rgb(unsafe { GetSysColor(system) }) } else { mocha };
   let base = themed(BASE, 5); // COLOR_WINDOW
   let mantle = themed(MANTLE, 5);
   let ink = themed(TEXT, 8); // COLOR_WINDOWTEXT
   let edge = themed(SURFACE1, 8);
   let focus = themed(BLUE, 13); // COLOR_HIGHLIGHT
   let button = themed(SURFACE0, 15); // COLOR_BTNFACE
   let button_ink = themed(TEXT, 18); // COLOR_BTNTEXT
   // SAFETY: plain GDI calls on a live DC. The brushes are deleted after use.
   unsafe {
      let brush = CreateSolidBrush(rgb(base));
      FillRect(dc, &raw const full, brush);
      DeleteObject(brush);
      if !rects.is_empty() {
         let brush = CreateSolidBrush(rgb(mantle));
         FillRect(dc, &raw const footer, brush);
         DeleteObject(brush);
      }
      SetBkMode(dc, 1);
      if state.icon.0 != 0 {
         DrawIconEx(dc, s(PAD), s(23), state.icon.0, s(HEADER_ICON), s(HEADER_ICON), 0, 0, 3);
      }
   }

   let (title, body) = words(state);
   let body_color = match state.screen {
      Screen::Uninstall | Screen::Failed(_) | Screen::UpdateError | Screen::BadFolder => themed(RED, 8),
      Screen::Done(_) | Screen::Current => themed(GREEN, 8),
      _ => ink,
   };
   let border = s(2) as f32;
   if let Some(g) = Gdip::new(dc) {
      let panel = Rect { left: s(PAD), top: s(97), right: width - s(PAD), bottom: footer.top - s(12) };
      g.rounded(panel, s(16) as f32, Some(mantle), Some((edge, border)));
      for (i, (rect, control)) in rects.iter().zip(&controls).enumerate() {
         let rest = match control.look {
            Look::Primary => themed(MAUVE, 18),
            Look::Danger => themed(RED, 18),
            Look::Plain | Look::Choice(false) => themed(SURFACE2, 18),
            Look::Choice(true) => themed(LAVENDER, 13),
         };
         let edge = if !control.on {
            if state.contrast { themed(0, 17) } else { faded(rest, mantle) }
         } else if state.pressed == Some(i) {
            themed(MAUVE, 13)
         } else if state.active && state.focus == i {
            focus
         } else if state.hover == Some(i) {
            themed(LAVENDER, 13)
         } else {
            rest
         };
         let fill = if control.on || state.contrast { button } else { faded(button, mantle) };
         g.rounded(*rect, s(BUTTON_HEIGHT / 2) as f32, Some(fill), Some((edge, border)));
         // The picked version also carries a dot, so it never relies on colour.
         if control.look == Look::Choice(true) {
            let (x, y) = (rect.left + s(12), i32::midpoint(rect.top, rect.bottom));
            let dot = Rect { left: x, top: y - s(4), right: x + s(8), bottom: y + s(4) };
            g.rounded(dot, s(4) as f32, Some(themed(LAVENDER, 13)), None);
         }
      }
   }
   let head = s(PAD + HEADER_ICON + 14);
   text(
      dc,
      &title,
      Rect { left: head, top: s(23), right: width - s(PAD), bottom: s(55) },
      s(23),
      650,
      ink,
      DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
   );
   let version = actions::version();
   if !version.is_empty() {
      text(
         dc,
         &format!("Setup version {version}"),
         Rect { left: head, top: s(56), right: width - s(PAD), bottom: s(76) },
         s(14),
         400,
         themed(SUBTEXT1, 8),
         DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
      );
   }
   text(dc, &body, body_rect(state.screen, width, height, dpi), s(16), 400, body_color, BODY_FORMAT);
   if is_home(state.screen) {
      let top = row_top(height, dpi) - s(26);
      for (words, left) in [("Version", 0), ("Folder", FOLDER_LEFT)] {
         let left = s(PAD + 16 + left);
         text(
            dc,
            words,
            Rect { left, top, right: width - s(PAD + 16), bottom: top + s(20) },
            s(14),
            600,
            themed(SUBTEXT1, 8),
            DT_SINGLELINE | DT_VCENTER,
         );
      }
   }
   for (i, (rect, control)) in rects.iter().zip(&controls).enumerate() {
      let rest = match control.look {
         Look::Primary => MAUVE,
         Look::Danger => RED,
         Look::Plain | Look::Choice(false) => TEXT,
         Look::Choice(true) => LAVENDER,
      };
      let color = if state.contrast {
         if control.on { button_ink } else { themed(0, 17) }
      } else if !control.on {
         faded(rest, mantle)
      } else if state.active && state.focus == i {
         BLUE
      } else {
         rest
      };
      let mut rect = *rect;
      if control.look == Look::Choice(true) {
         rect.left += s(16);
      }
      text(dc, control.label, rect, s(15), 600, color, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
   }
}

// --- Window -----------------------------------------------------------------

fn hit(state: &State, hwnd: Hwnd, lparam: isize) -> Option<usize> {
   let (x, y) = (i32::from(lparam as i16), i32::from((lparam >> 16) as i16));
   let mut client = Rect::default();
   // SAFETY: `hwnd` is our window.
   unsafe { GetClientRect(hwnd, &raw mut client) };
   control_rects(state, client.right, client.bottom)
      .iter()
      .zip(controls(state))
      .position(|(r, control)| control.on && x >= r.left && x < r.right && y >= r.top && y < r.bottom)
}

fn redraw(hwnd: Hwnd) {
   // SAFETY: `hwnd` is our window.
   unsafe { InvalidateRect(hwnd, ptr::null(), 0) };
}

fn caption(hwnd: Hwnd, contrast: bool) {
   let dark = i32::from(!contrast);
   // SAFETY: these DWM attributes accept a single 32-bit value and target our window.
   unsafe {
      DwmSetWindowAttribute(hwnd, 20, (&raw const dark).cast(), 4);
      for (attribute, color) in [(35, BASE), (36, TEXT), (34, SURFACE2)] {
         let color = if contrast { u32::MAX } else { rgb(color) };
         DwmSetWindowAttribute(hwnd, attribute, (&raw const color).cast(), 4);
      }
   }
}

fn act(hwnd: Hwnd, index: usize) {
   let Some(Some(action)) = with_state(|state| controls(state).get(index).filter(|control| control.on).map(|control| control.action))
   else {
      return;
   };
   match action {
      Action::Go(screen) => {
         with_state(|state| {
            state.release = None;
            show_screen(state, screen);
         });
         redraw(hwnd);
      },
      Action::Choose(channel) => {
         with_state(|state| state.channel = channel);
         redraw(hwnd);
      },
      // This Setup already carries its own version, so that one needs no download.
      Action::Fresh if with_state(|state| state.channel == own_channel()) == Some(true) => {
         run(hwnd, Task::Install);
      },
      Action::Fresh | Action::Check | Action::Download => {
         let Some((channel, target, release)) = with_state(|state| {
            show_screen(state, if action == Action::Check { Screen::Checking } else { Screen::Downloading });
            (state.channel, state.target.clone(), state.release.take())
         })
         else {
            return;
         };
         redraw(hwnd);
         thread::spawn(move || {
            let result = match (action, release) {
               (Action::Check, _) => {
                  updates::check(channel).map(|r| {
                     let current = r.current();
                     Outcome::Checked(r, current)
                  })
               },
               (_, Some(release)) => release.install(target.as_deref()).map(Outcome::Applied),
               _ => updates::check(channel).and_then(|r| r.install(target.as_deref())).map(Outcome::Applied),
            };
            if let Ok(mut slot) = UPDATE_RESULT.lock() {
               *slot = Some(result);
            }
            // SAFETY: only a notification, no borrowed data crosses threads.
            unsafe { PostMessageW(WINDOW.load(Ordering::Relaxed), WM_APP, 0, 0) };
         });
      },
      Action::Close => {
         // SAFETY: `hwnd` is our window.
         unsafe { DestroyWindow(hwnd) };
      },
      Action::Open => {
         if let Err(err) = actions::open() {
            with_state(|state| {
               state.message = format!("Discord didn't start: {err}");
               show_screen(state, Screen::Failed(Task::Install));
            });
         } else {
            // SAFETY: `hwnd` is our window.
            unsafe { DestroyWindow(hwnd) };
            return;
         }
         redraw(hwnd);
      },
      Action::Pick => pick(hwnd),
      Action::Back => {
         with_state(|state| {
            state.target = None;
            show_screen(state, home_screen(state));
         });
         redraw(hwnd);
      },
      Action::Run(task) => run(hwnd, task),
   }
}

/// Does `task` with this Setup's own files, off the window's thread.
fn run(hwnd: Hwnd, task: Task) {
   let target = with_state(|state| {
      show_screen(state, Screen::Busy(task));
      state.target.clone()
   })
   .flatten();
   redraw(hwnd);
   thread::spawn(move || {
      let result = actions::run(task, target.as_deref());
      if let Ok(mut slot) = RESULT.lock() {
         *slot = Some((task, result));
      }
      // SAFETY: posting to a window that may be gone is harmless.
      unsafe { PostMessageW(WINDOW.load(Ordering::Relaxed), WM_APP, 0, 0) };
   });
}

fn show_screen(state: &mut State, screen: Screen) {
   state.screen = screen;
   state.focus = first_focus(state);
   state.hover = None;
   state.pressed = None;
}

/// Reads the install again after a task changed it.
fn refresh(state: &mut State) {
   state.installed = actions::installed();
   state.folder = actions::folder().display().to_string();
   if let Some(channel) = state.installed.as_deref().and_then(Channel::of) {
      state.channel = channel;
   }
}

/// Where the window rests: install, move to the picked folder, or update.
fn home_screen(state: &State) -> Screen {
   match (&state.installed, &state.target) {
      (None, _) => Screen::Install,
      (Some(_), Some(_)) => Screen::Move,
      (Some(_), None) => Screen::Update,
   }
}

fn pick(hwnd: Hwnd) {
   let Some(picked) = picker::folder(hwnd) else {
      return;
   };
   let current = actions::folder();
   let dir = halocord_paths::folder_in(&picked);
   let usable = files::usable(&dir, &current);
   let moving = !files::same_folder(&dir, &current);
   // The installed Setup can't move the folder it runs from, so a copy in
   // %TEMP% opens on the confirm screen instead.
   if usable.is_ok() && moving && actions::installed().is_some() {
      let args = ["--dir".to_owned(), picked.to_string_lossy().into_owned()];
      if system::hand_over(&current, &args).unwrap_or(false) {
         // SAFETY: `hwnd` is our window.
         unsafe { DestroyWindow(hwnd) };
         return;
      }
   }
   with_state(|state| {
      match usable {
         Ok(()) => {
            state.target = moving.then_some(dir);
            show_screen(state, home_screen(state));
         },
         Err(why) => {
            state.message = why;
            show_screen(state, Screen::BadFolder);
         },
      }
   });
   redraw(hwnd);
}

unsafe extern "system" fn window_proc(hwnd: Hwnd, msg: u32, wparam: usize, lparam: isize) -> isize {
   match msg {
      WM_PAINT => {
         let mut ps = PaintStruct { hdc: 0, erase: 0, paint: Rect::default(), restore: 0, inc: 0, reserved: [0; 32] };
         // SAFETY: standard double-buffered paint of our own window.
         unsafe {
            let dc = BeginPaint(hwnd, &raw mut ps);
            let mut client = Rect::default();
            GetClientRect(hwnd, &raw mut client);
            let back = CreateCompatibleDC(dc);
            let bitmap = CreateCompatibleBitmap(dc, client.right, client.bottom);
            let old = SelectObject(back, bitmap);
            with_state(|state| paint(back, client.right, client.bottom, state));
            BitBlt(dc, 0, 0, client.right, client.bottom, back, 0, 0, 0x00CC_0020);
            SelectObject(back, old);
            DeleteObject(bitmap);
            DeleteDC(back);
            EndPaint(hwnd, &raw const ps);
         }
         0
      },
      WM_ERASEBKGND => 1,
      WM_SETTINGCHANGE | WM_SYSCOLORCHANGE => {
         let contrast = high_contrast();
         with_state(|state| state.contrast = contrast);
         caption(hwnd, contrast);
         redraw(hwnd);
         0
      },
      WM_SETFOCUS | WM_KILLFOCUS => {
         with_state(|state| {
            state.active = msg == WM_SETFOCUS;
            if !state.active {
               state.pressed = None;
            }
         });
         redraw(hwnd);
         0
      },
      WM_MOUSEMOVE => {
         let changed = with_state(|state| {
            let now = hit(state, hwnd, lparam);
            let changed = now != state.hover;
            state.hover = now;
            changed
         });
         let mut track = TrackMouseEvent { size: size_of::<TrackMouseEvent>() as u32, flags: 2, hwnd, hover: 0 };
         // SAFETY: asks for WM_MOUSELEAVE on our window.
         unsafe { TrackMouseEvent(&raw mut track) };
         if changed == Some(true) {
            redraw(hwnd);
         }
         0
      },
      WM_MOUSELEAVE => {
         with_state(|state| {
            state.hover = None;
            state.pressed = None;
         });
         redraw(hwnd);
         0
      },
      WM_SETCURSOR if (lparam & 0xFFFF) == 1 => {
         let over = with_state(|state| state.hover.is_some()).unwrap_or(false);
         // SAFETY: system cursors need no instance.
         unsafe { SetCursor(LoadCursorW(0, (if over { 32649 } else { 32512 }) as *const u16)) };
         1
      },
      WM_LBUTTONDOWN => {
         with_state(|state| {
            state.pressed = hit(state, hwnd, lparam);
            if let Some(index) = state.pressed {
               state.focus = index;
            }
         });
         redraw(hwnd);
         0
      },
      WM_LBUTTONUP => {
         let clicked = with_state(|state| {
            let now = hit(state, hwnd, lparam);
            let pressed = state.pressed.take();
            (now == pressed).then_some(now).flatten()
         })
         .flatten();
         redraw(hwnd);
         if let Some(index) = clicked {
            act(hwnd, index);
         }
         0
      },
      WM_KEYDOWN => {
         match wparam {
            VK_ESCAPE => {
               let busy = with_state(|state| matches!(state.screen, Screen::Busy(_) | Screen::Checking | Screen::Downloading)).unwrap_or(false);
               if !busy {
                  // SAFETY: `hwnd` is our window.
                  unsafe { DestroyWindow(hwnd) };
               }
            },
            VK_RETURN | VK_SPACE if lparam & (1 << 30) == 0 => {
               if let Some(index) = with_state(|state| state.focus) {
                  act(hwnd, index);
               }
            },
            VK_TAB | VK_LEFT | VK_RIGHT => {
               // SAFETY: the shift key state tracks this thread's input queue.
               let backwards = wparam == VK_LEFT || (wparam == VK_TAB && unsafe { GetKeyState(VK_SHIFT) } < 0);
               with_state(|state| {
                  if !controls(state).is_empty() {
                     state.focus = next_focus(state, if backwards { -1 } else { 1 });
                  }
               });
               redraw(hwnd);
            },
            _ => {},
         }
         0
      },
      WM_APP => {
         if let Some(result) = UPDATE_RESULT.lock().ok().and_then(|mut slot| slot.take()) {
            with_state(|state| {
               match result {
                  Ok(Outcome::Checked(r, true)) => {
                     state.message = format!(
                        "You have the newest {} version ({}).",
                        r.channel.name(),
                        r.tag
                     );
                     show_screen(state, Screen::Current);
                  },
                  Ok(Outcome::Checked(r, false)) => {
                     state.message = format!(
                        "Installed: {}\nNew: {}   {}\n\nThis replaces the installed version. Your plugins and \
                         settings stay in place. Restart HaloCord after installing.",
                        state.installed.as_deref().map_or_else(|| "None".to_owned(), updates::describe),
                        r.channel.name(),
                        r.tag
                     );
                     state.release = Some(r);
                     show_screen(state, Screen::Available);
                  },
                  Ok(Outcome::Applied(message)) => {
                     state.message = message;
                     state.target = None;
                     refresh(state);
                     show_screen(state, Screen::Done(Task::Install));
                  },
                  Err(message) => {
                     state.message = message;
                     show_screen(state, Screen::UpdateError);
                  },
               }
            });
            redraw(hwnd);
         }
         let result = RESULT.lock().ok().and_then(|mut slot| slot.take());
         if let Some((task, result)) = result {
            with_state(|state| {
               match result {
                  Ok(message) => {
                     state.message = message;
                     state.target = None;
                     refresh(state);
                     show_screen(state, Screen::Done(task));
                  },
                  Err(message) => {
                     state.message = message;
                     show_screen(state, Screen::Failed(task));
                  },
               }
            });
            redraw(hwnd);
         }
         0
      },
      WM_DPICHANGED => {
         with_state(|state| {
            state.dpi = (wparam & 0xFFFF) as u32;
            state.icon = Icon::new(scale(HEADER_ICON, state.dpi));
         });
         // SAFETY: Windows passes the suggested window rectangle.
         unsafe {
            let r = &*(lparam as *const Rect);
            SetWindowPos(hwnd, 0, r.left, r.top, r.right - r.left, r.bottom - r.top, 0x0014);
         }
         redraw(hwnd);
         0
      },
      WM_CLOSE => {
         let busy = with_state(|state| matches!(state.screen, Screen::Busy(_) | Screen::Checking | Screen::Downloading)).unwrap_or(false);
         if !busy {
            // SAFETY: `hwnd` is our window.
            unsafe { DestroyWindow(hwnd) };
         }
         0
      },
      WM_DESTROY => {
         // SAFETY: ends this thread's message loop.
         unsafe { PostQuitMessage(0) };
         0
      },
      // SAFETY: forwards everything else unchanged.
      _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
   }
}

fn start_gdiplus() {
   let input = GdiplusStartupInput { version: 1, callback: ptr::null(), no_thread: 0, no_codecs: 0 };
   let mut token = 0;
   // SAFETY: `input` and `token` outlive the call. GDI+ stays up until exit.
   unsafe { GdiplusStartup(&raw mut token, &raw const input, ptr::null_mut()) };
}

fn new_state(mut screen: Screen, dpi: u32, target: Option<PathBuf>) -> State {
   let current = actions::folder();
   let mut message = String::new();
   let mut picked = None;
   if let Some(dir) = target.filter(|dir| !files::same_folder(dir, &current)) {
      match files::usable(&dir, &current) {
         Ok(()) => {
            picked = Some(dir);
            if screen == Screen::Update {
               screen = Screen::Move;
            }
         },
         Err(why) => {
            message = why;
            screen = Screen::BadFolder;
         },
      }
   }
   let installed = actions::installed();
   let channel = installed.as_deref().and_then(Channel::of).unwrap_or_else(own_channel);
   let mut state = State {
      screen,
      installed,
      channel,
      release: None,
      folder: current.display().to_string(),
      target: picked,
      message,
      hover: None,
      pressed: None,
      focus: 0,
      active: true,
      contrast: high_contrast(),
      dpi,
      icon: Icon::new(scale(HEADER_ICON, dpi)),
   };
   state.focus = first_focus(&state);
   state
}

/// Shows the window and runs it until it closes.
pub fn show(screen: Screen, target: Option<PathBuf>) {
   // SAFETY: plain Win32 window setup on this thread.
   unsafe {
      SetProcessDpiAwarenessContext(-4);
      start_gdiplus();
      let dpi = GetDpiForSystem();
      if let Ok(mut slot) = STATE.lock() {
         *slot = Some(new_state(screen, dpi, target));
      }
      let instance = GetModuleHandleW(ptr::null());
      let class = wide("HaloCordPhoenixSetup");
      let icon = Icon::new(GetSystemMetricsForDpi(11, dpi)); // SM_CXICON
      let small = Icon::new(GetSystemMetricsForDpi(49, dpi)); // SM_CXSMICON
      let wc = WndClassEx {
         size: size_of::<WndClassEx>() as u32,
         style: 0x0003,
         proc: window_proc,
         cls_extra: 0,
         wnd_extra: 0,
         instance,
         icon: icon.0,
         cursor: LoadCursorW(0, 32512 as *const u16),
         background: 0,
         menu: ptr::null(),
         class: class.as_ptr(),
         icon_small: small.0,
      };
      if RegisterClassExW(&raw const wc) == 0 {
         return;
      }
      let mut outer = Rect { left: 0, top: 0, right: scale(WIDTH, dpi), bottom: scale(HEIGHT, dpi) };
      AdjustWindowRectExForDpi(&raw mut outer, STYLE, 0, 0, dpi);
      let (w, h) = (outer.right - outer.left, outer.bottom - outer.top);
      let mut work = Rect::default();
      SystemParametersInfoW(0x0030, 0, (&raw mut work).cast(), 0);
      let x = work.left + ((work.right - work.left - w) / 2).max(0);
      let y = work.top + ((work.bottom - work.top - h) / 2).max(0);
      let title = wide("HaloCord Setup");
      let hwnd = CreateWindowExW(0, class.as_ptr(), title.as_ptr(), STYLE, x, y, w, h, 0, 0, instance, ptr::null());
      if hwnd == 0 {
         UnregisterClassW(class.as_ptr(), instance);
         return;
      }
      WINDOW.store(hwnd, Ordering::Relaxed);
      caption(hwnd, with_state(|state| state.contrast).unwrap_or(false));
      with_state(|state| {
         let actual_dpi = GetDpiForWindow(hwnd);
         if actual_dpi != state.dpi {
            state.dpi = actual_dpi;
            state.icon = Icon::new(scale(HEADER_ICON, actual_dpi));
         }
      });
      ShowWindow(hwnd, 5);
      let mut msg = Msg { hwnd: 0, message: 0, wparam: 0, lparam: 0, time: 0, pt: [0; 2], private: 0 };
      while GetMessageW(&raw mut msg, 0, 0, 0) > 0 {
         TranslateMessage(&raw const msg);
         DispatchMessageW(&raw const msg);
      }
      UnregisterClassW(class.as_ptr(), instance);
   }
}

/// Draws `screen` into a 24-bit BMP at `dpi` without showing a window, for
/// screenshots and checks. `message` fills the done and failed screens.
pub fn render(
   screen: Screen,
   dpi: u32,
   message: &str,
   target: Option<PathBuf>,
   out: &Path,
) -> io::Result<()> {
   start_gdiplus();
   let mut state = new_state(screen, dpi, target);
   state.message = message.to_owned();
   // Screenshots show each screen as it looks in use, whatever this PC has.
   state.installed = (screen != Screen::Install).then(|| "2026.12.19.0912-bc1d54a61892".to_owned());
   state.channel = Channel::Stable;
   state.focus = first_focus(&state);
   let (w, h) = (scale(WIDTH, dpi), scale(HEIGHT, dpi));
   let info = BitmapInfoHeader {
      size: size_of::<BitmapInfoHeader>() as u32,
      width: w,
      height: -h,
      planes: 1,
      bit_count: 32,
      compression: 0,
      size_image: 0,
      x_ppm: 0,
      y_ppm: 0,
      clr_used: 0,
      clr_imp: 0,
   };
   let mut bits: *mut c_void = ptr::null_mut();
   // SAFETY: a memory DC and DIB section owned here and freed below.
   let pixels = unsafe {
      let dc = CreateCompatibleDC(0);
      let bitmap = CreateDIBSection(dc, &raw const info, 0, &raw mut bits, 0, 0);
      if bitmap == 0 || bits.is_null() {
         DeleteDC(dc);
         return Err(io::Error::other("no bitmap"));
      }
      let old = SelectObject(dc, bitmap);
      paint(dc, w, h, &state);
      let pixels = std::slice::from_raw_parts(bits.cast::<u8>(), (w * h * 4) as usize).to_vec();
      SelectObject(dc, old);
      DeleteObject(bitmap);
      DeleteDC(dc);
      pixels
   };
   // A bottom-up 24-bit BMP, which every viewer reads.
   let row = ((w * 3 + 3) & !3) as usize;
   let mut file = Vec::with_capacity(54 + row * h as usize);
   let size = (54 + row * h as usize) as u32;
   file.extend_from_slice(b"BM");
   file.extend_from_slice(&size.to_le_bytes());
   file.extend_from_slice(&[0; 4]);
   file.extend_from_slice(&54u32.to_le_bytes());
   file.extend_from_slice(&40u32.to_le_bytes());
   file.extend_from_slice(&w.to_le_bytes());
   file.extend_from_slice(&h.to_le_bytes());
   file.extend_from_slice(&1u16.to_le_bytes());
   file.extend_from_slice(&24u16.to_le_bytes());
   file.extend_from_slice(&[0; 24]);
   for y in (0..h as usize).rev() {
      let start = file.len();
      for x in 0..w as usize {
         let p = (y * w as usize + x) * 4;
         file.extend_from_slice(&pixels[p..p + 3]);
      }
      file.resize(start + row, 0);
   }
   fs::write(out, file)
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn every_screen_has_room_for_its_buttons() {
      for screen in [
         Screen::Install,
         Screen::Update,
         Screen::Repair,
         Screen::Available, Screen::Current, Screen::Checking, Screen::Downloading, Screen::UpdateError,
         Screen::Uninstall,
         Screen::Move,
         Screen::BadFolder,
         Screen::Busy(Task::Install),
         Screen::Done(Task::Install),
         Screen::Done(Task::Uninstall),
         Screen::Failed(Task::Uninstall),
      ] {
         for dpi in [96, 120, 144, 192] {
            let state = new_state(screen, dpi, None);
            let rects = control_rects(&state, scale(WIDTH, dpi), scale(HEIGHT, dpi));
            let body = body_rect(screen, scale(WIDTH, dpi), scale(HEIGHT, dpi), dpi);
            assert_eq!(rects.len(), controls(&state).len());
            assert!(rects.iter().all(|r| r.left >= scale(PAD, dpi) - 2), "{screen:?} at {dpi}");
            assert!(rects.iter().all(|r| r.right <= scale(WIDTH - PAD, dpi)), "{screen:?} at {dpi}");
            assert!(rects.iter().all(|r| r.right - r.left >= scale(100, dpi)), "{screen:?} at {dpi}");
            assert!(rects.iter().all(|r| r.top - body.bottom >= scale(20, dpi)), "{screen:?} at {dpi}");
            assert!(rects.windows(2).all(|pair| pair[0].right < pair[1].left || pair[0].bottom < pair[1].top), "{screen:?} at {dpi}");
         }
      }
   }

   /// The owner has had to ask for these to go more than once.
   #[test]
   fn readme_describes_halocord_as_its_own_patcher() {
      let readme = include_str!("../../../README.md");
      let intro = readme.split("## Credits").next().unwrap().to_lowercase();
      for wrong in ["sunbird", "+ repository", "add the repository", "account that supports", "check updates"] {
         assert!(!intro.contains(wrong), "README.md says \"{wrong}\" above the credits");
      }
      for button in ["install", "repair", "uninstall", "check for updates"] {
         assert!(intro.contains(button), "README.md no longer mentions {button}");
      }
   }

   /// Text past the bottom of the panel is cut off, so measure it with a long folder.
   #[test]
   fn body_text_fits_the_panel() {
      const DT_CALCRECT: u32 = 0x400;
      let long = r"C:\Users\Alexandria-Montgomery\Documents\My Games and Apps\Chat\HaloCordPhoenix";
      let mut over = Vec::new();
      for screen in [
         Screen::Install,
         Screen::Update,
         Screen::Repair,
         Screen::Downloading,
         Screen::Uninstall,
         Screen::Move,
         Screen::Busy(Task::Install),
      ] {
         for dpi in [96, 120, 144, 192] {
            let mut state = new_state(screen, dpi, None);
            state.target = Some(PathBuf::from(long));
            state.folder = long.to_owned();
            state.installed = Some("2026.12.22.1852-7fc27621139a-pre.12345".to_owned());
            state.channel = Channel::Nightly;
            let wide: Vec<u16> = words(&state).1.encode_utf16().collect();
            let room = body_rect(screen, scale(WIDTH, dpi), scale(HEIGHT, dpi), dpi);
            let mut need = Rect { bottom: room.top + 10_000, ..room };
            let font = font(scale(16, dpi), 400);
            let format = BODY_FORMAT | DT_CALCRECT | DT_NOPREFIX;
            // SAFETY: a memory DC and font owned here and freed below.
            unsafe {
               let dc = CreateCompatibleDC(0);
               let old = SelectObject(dc, font);
               DrawTextW(dc, wide.as_ptr(), wide.len() as i32, &raw mut need, format);
               SelectObject(dc, old);
               DeleteObject(font);
               DeleteDC(dc);
            }
            if need.bottom > room.bottom {
               over.push(format!("{screen:?} at {dpi}: {}px", need.bottom - room.bottom));
            }
         }
      }
      assert!(over.is_empty(), "text cut off: {over:?}");
   }

   fn home(installed: Option<&str>, channel: Channel) -> State {
      let mut state = new_state(Screen::Install, 96, None);
      state.installed = installed.map(str::to_owned);
      state.channel = channel;
      state.target = None;
      state.screen = home_screen(&state);
      state.focus = first_focus(&state);
      state
   }

   fn labels(state: &State, on: bool) -> Vec<&'static str> {
      controls(state).iter().filter(|control| control.on == on).map(|control| control.label).collect()
   }

   #[test]
   fn first_screen_always_shows_install_repair_uninstall_and_every_version() {
      let fresh = home(None, Channel::Stable);
      assert_eq!(labels(&fresh, true), ["Stable", "Nightly", "Developer", "Change folder", "Install"]);
      assert_eq!(labels(&fresh, false), ["Repair", "Uninstall"]);
      assert_eq!(controls(&fresh)[fresh.focus].label, "Install");

      let stable = "2026.12.22.1852-7fc27621139a";
      let same = home(Some(stable), Channel::Stable);
      assert_eq!(labels(&same, true)[4..], ["Check for updates", "Repair", "Uninstall"]);
      assert!(labels(&same, false).is_empty());

      let other = home(Some(stable), Channel::Nightly);
      assert_eq!(labels(&other, true)[4..], ["Install Nightly", "Repair", "Uninstall"]);
      assert_eq!(controls(&other).iter().filter(|control| control.look == Look::Choice(true)).count(), 1);
   }

   #[test]
   fn keyboard_skips_what_cannot_be_used_and_wraps() {
      let mut state = home(None, Channel::Stable);
      assert_eq!(state.focus, 4);
      state.focus = next_focus(&state, 1);
      assert_eq!(state.focus, 0, "Repair and Uninstall are off, so it wraps to the first choice");
      state.focus = next_focus(&state, -1);
      assert_eq!(state.focus, 4);
   }

   #[test]
   fn replacing_or_removing_an_install_asks_first() {
      let state = home(Some("2026.12.22.1852-7fc27621139a"), Channel::Stable);
      assert!(controls(&state).iter().all(|control| !matches!(control.action, Action::Run(_) | Action::Download)));
      for (screen, action) in [
         (Screen::Repair, Action::Run(Task::Install)),
         (Screen::Uninstall, Action::Run(Task::Uninstall)),
         (Screen::Available, Action::Download),
      ] {
         let choices = footer(screen);
         assert!(choices[0].1 == Action::Back && choices[1].1 == action, "{screen:?}");
      }
   }

   #[test]
   fn shared_app_icon_loads_at_caption_and_header_sizes() {
      for size in [16, 20, 24, 32, 52, 65, 78, 104] {
         assert_ne!(Icon::new(size).0, 0, "{size}px");
      }
   }

   #[test]
   fn colours_are_catppuccin_mocha() {
      assert_eq!(rgb(BASE), 0x002e_1e1e);
      assert_eq!(rgb(MAUVE), 0x00f7_a6cb);
      assert_eq!(argb(CRUST), 0xff11_111b);
   }

   #[test]
   fn render_writes_a_bitmap() {
      let out = std::env::temp_dir().join(format!("hcp-setup-render-{}.bmp", std::process::id()));
      render(Screen::Install, 96, "", None, &out).unwrap();
      let bytes = fs::read(&out).unwrap();
      assert_eq!(&bytes[..2], b"BM");
      assert_eq!(i32::from_le_bytes(bytes[18..22].try_into().unwrap()), WIDTH);
      fs::remove_file(out).unwrap();
   }
}
