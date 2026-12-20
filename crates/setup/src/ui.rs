//! Setup's one window, drawn by hand in Catppuccin Mocha: GDI+ for the
//! rounded shapes, GDI for text. The work runs on a thread so the window
//! keeps painting, and reports back with `WM_APP`.

use std::{
   ffi::c_void,
   fs,
   io,
   path::Path,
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
   system::wide,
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

/// Client size in 96-DPI pixels.
const WIDTH: i32 = 568;
const HEIGHT: i32 = 364;
const PAD: i32 = 28;
const BUTTON_HEIGHT: i32 = 42;
const FOOTER_HEIGHT: i32 = 86;
const HEADER_ICON: i32 = 52;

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
   ReopenSetup,
   Channels,
   Checking,
   Available,
   Current,
   Downloading,
   UpdateError,
   Uninstall,
   Busy(Task),
   Done(Task),
   Failed(Task),
   Opening,
   Opened(actions::Launch),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Action {
   Run(Task),
   Go(Screen),
   Check(Channel),
   Download,
   Open,
   Show,
   Recheck,
   Close,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Look {
   Primary,
   Danger,
   Plain,
}

struct State {
   screen:    Screen,
   installed: Option<String>,
   release:   Option<Release>,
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
   Launched(actions::Launch),
}
static UPDATE_RESULT: Mutex<Option<Result<Outcome, String>>> = Mutex::new(None);
static WINDOW: AtomicIsize = AtomicIsize::new(0);

fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
   STATE.lock().ok()?.as_mut().map(f)
}

fn buttons(screen: Screen) -> &'static [(&'static str, Action, Look)] {
   match screen {
      Screen::Install => {
         &[
            ("Install", Action::Run(Task::Install), Look::Primary),
            ("Check updates", Action::Go(Screen::Channels), Look::Plain),
            ("Close", Action::Close, Look::Plain),
         ]
      },
      Screen::Update => {
         &[
            ("Open HaloCord", Action::Open, Look::Primary),
            ("Updates", Action::Go(Screen::Channels), Look::Plain),
            ("Repair", Action::Go(Screen::Repair), Look::Plain),
            ("Uninstall", Action::Go(Screen::Uninstall), Look::Plain),
         ]
      },
      Screen::Repair => {
         &[
            ("Repair", Action::Run(Task::Install), Look::Primary),
            ("Back", Action::Go(Screen::Update), Look::Plain),
         ]
      },
      Screen::ReopenSetup => &[
         ("Back", Action::Go(Screen::Update), Look::Primary),
         ("Close", Action::Close, Look::Plain),
      ],
      Screen::Channels => {
         &[
            ("Stable", Action::Check(Channel::Stable), Look::Primary),
            ("Nightly", Action::Check(Channel::Nightly), Look::Plain),
            ("Developer", Action::Check(Channel::Developer), Look::Plain),
            ("Close", Action::Close, Look::Plain),
         ]
      },
      Screen::Checking | Screen::Downloading => &[],
      Screen::Available => {
         &[
            ("Install build", Action::Download, Look::Primary),
            ("Back", Action::Go(Screen::Channels), Look::Plain),
            ("Cancel", Action::Close, Look::Plain),
         ]
      },
      Screen::Current | Screen::UpdateError => {
         &[
            ("Channels", Action::Go(Screen::Channels), Look::Plain),
            ("Close", Action::Close, Look::Primary),
         ]
      },
      Screen::Uninstall => {
         &[
            ("Uninstall", Action::Run(Task::Uninstall), Look::Danger),
            ("Cancel", Action::Close, Look::Plain),
         ]
      },
      Screen::Busy(_) => &[],
      Screen::Done(Task::Install) => {
         &[
            ("Open HaloCord", Action::Open, Look::Primary),
            ("Manage", Action::Go(Screen::Update), Look::Plain),
            ("Close", Action::Close, Look::Plain),
         ]
      },
      Screen::Opening => &[("Close", Action::Close, Look::Plain)],
      Screen::Opened(actions::Launch::Pending | actions::Launch::Occupied) => &[
         ("Check again", Action::Recheck, Look::Primary),
         ("Manage", Action::Go(Screen::Update), Look::Plain),
         ("Close", Action::Close, Look::Plain),
      ],
      Screen::Opened(actions::Launch::Hidden) => &[
         ("Show window", Action::Show, Look::Primary),
         ("Manage", Action::Go(Screen::Update), Look::Plain),
         ("Close", Action::Close, Look::Plain),
      ],
      Screen::Opened(actions::Launch::Window) => &[
         ("Close", Action::Close, Look::Primary),
         ("Manage", Action::Go(Screen::Update), Look::Plain),
      ],
      Screen::Opened(actions::Launch::NoWindow | actions::Launch::Failed) => &[
         ("Try again", Action::Open, Look::Primary),
         ("Manage", Action::Go(Screen::Update), Look::Plain),
         ("Close", Action::Close, Look::Plain),
      ],
      Screen::Done(Task::Uninstall) => &[("Close", Action::Close, Look::Primary)],
      Screen::Failed(task) => {
         match task {
            Task::Install => {
               &[
                  ("Try again", Action::Go(Screen::Repair), Look::Primary),
                  ("Manage", Action::Go(Screen::Update), Look::Plain),
                  ("Close", Action::Close, Look::Plain),
               ]
            },
            Task::Uninstall => {
               &[
                  ("Try again", Action::Go(Screen::Uninstall), Look::Danger),
                  ("Close", Action::Close, Look::Plain),
               ]
            },
         }
      },
   }
}

fn words(state: &State) -> (String, String) {
   let mine = actions::version();
   match state.screen {
      Screen::Install => {
         (
            "Install HaloCord".into(),
            "Installs HaloCord for your Windows account. No admin rights needed.\n\n\
             Setup downloads Discord Phoenix (about 230 MB) if needed. Regular Discord stays separate. \
             Discord decides which accounts have Phoenix access."
               .into(),
         )
      },
      Screen::Update => {
         (
            "Manage HaloCord".into(),
            format!(
               "Installed: {}\n\nCheck for a newer build, repair this installation, or uninstall HaloCord. \
                Your plugins, settings and Discord login stay in place.",
               state
                  .installed
                  .as_deref()
                  .map_or_else(|| "No installation found".to_owned(), updates::describe),
            ),
         )
      },
      Screen::Repair => (
         "Repair or reinstall HaloCord".into(),
         format!(
            "Repair restores the files bundled with this copy of Setup ({mine}).\n\n\
             Your plugins, settings and Discord login stay in place. Restart Discord after repair."
         ),
      ),
      Screen::ReopenSetup => (
         "Use the installed Setup".into(),
         "This copy belongs to a different build. Close it and open the Setup file in the HaloCordPhoenix folder under Local AppData.\n\nTo change builds, go back and choose Updates.".into(),
      ),
      Screen::Channels => {
         (
            "Choose an update channel".into(),
            format!(
               "Installed: {}\n\n\
                Stable — published releases\n\
                Nightly — includes recent changes\n\
                Developer — early testing builds may be unstable",
               state.installed.as_deref().map_or_else(|| "None".to_owned(), updates::describe)
            ),
         )
      },
      Screen::Checking => {
         (
            "Checking for updates".into(),
            "Looking up the latest release on GitHub.".into(),
         )
      },
      Screen::Downloading => {
         (
            "Updating HaloCord".into(),
            "Downloading and verifying Setup before installation.".into(),
         )
      },
      Screen::Available => ("Install this build?".into(), state.message.clone()),
      Screen::Current => ("You're up to date".into(), state.message.clone()),
      Screen::UpdateError => ("Update unavailable".into(), state.message.clone()),
      Screen::Uninstall => {
         (
            "Uninstall HaloCord".into(),
            "Removes the HaloCord launcher, loader, shortcuts and Apps entry.\n\n\
             Discord, your login, plugins and settings stay in place."
               .into(),
         )
      },
      Screen::Busy(Task::Install) => {
         (
            "Installing".into(),
            "Setting up HaloCord. If needed, Setup downloads Discord Phoenix (about 230 MB)."
               .into(),
         )
      },
      Screen::Busy(Task::Uninstall) => ("Uninstalling".into(), "Removing HaloCord.".into()),
      Screen::Done(Task::Install) => ("HaloCord is installed".into(), state.message.clone()),
      Screen::Opening => (
         "Opening HaloCord".into(),
         "Checking for the HaloCord window. If Discord asks which build to use, choose it there. You can close Setup while it opens.".into(),
      ),
      Screen::Opened(actions::Launch::Pending) => (
         "Still waiting for HaloCord".into(),
         "Check for a launcher prompt on the taskbar, then choose Check again. That only looks for the window. You can close Setup at any time.".into(),
      ),
      Screen::Opened(actions::Launch::Hidden) => (
         "HaloCord is in the background".into(),
         "Choose Show window to bring back the open client. Your current session stays connected.".into(),
      ),
      Screen::Opened(actions::Launch::Occupied) => (
         "Discord is already open".into(),
         "Setup found Discord but couldn't confirm HaloCord is running. Finish any calls before closing Discord. Then choose Check again.".into(),
      ),
      Screen::Opened(actions::Launch::Window) => (
         "Found the HaloCord window".into(),
         "Check Discord for sign-in or update messages. If anything looks wrong, choose Manage to check for updates, repair or uninstall.".into(),
      ),
      Screen::Opened(result) => (
         if result == actions::Launch::Failed { "HaloCord couldn't start" } else { "Couldn't find the HaloCord window" }.into(),
         "Try again to open HaloCord. Choose Manage for updates, repair or removal.\n\nTo use Discord on its own, open the regular Discord shortcut from Start.".into(),
      ),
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

fn button_rects(screen: Screen, width: i32, height: i32, dpi: u32) -> Vec<Rect> {
   let count = buttons(screen).len() as i32;
   let (h, gap, pad) = (scale(BUTTON_HEIGHT, dpi), scale(8, dpi), scale(PAD, dpi));
   let available = width - 2 * pad - (count - 1) * gap;
   let w = (available / count.max(1)).clamp(0, scale(136, dpi));
   let top = height - scale(FOOTER_HEIGHT - (FOOTER_HEIGHT - BUTTON_HEIGHT) / 2, dpi);
   (0..count)
      .map(|i| {
         // The first (main) button sits rightmost.
         let right = width - pad - i * (w + gap);
         Rect { left: right - w, top, right, bottom: top + h }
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

fn body_rect(width: i32, height: i32, dpi: u32) -> Rect {
   Rect {
      left:   scale(PAD + 16, dpi),
      top:    scale(113, dpi),
      right:  width - scale(PAD + 16, dpi),
      bottom: height - scale(FOOTER_HEIGHT + 28, dpi),
   }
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
   let rects = button_rects(state.screen, width, height, dpi);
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
      Screen::Uninstall | Screen::Failed(_) | Screen::UpdateError | Screen::Opened(actions::Launch::Failed | actions::Launch::NoWindow) => themed(RED, 8),
      Screen::Done(_) | Screen::Current => themed(GREEN, 8),
      _ => ink,
   };
   let border = s(2) as f32;
   if let Some(g) = Gdip::new(dc) {
      let panel = Rect { left: s(PAD), top: s(97), right: width - s(PAD), bottom: footer.top - s(12) };
      g.rounded(panel, s(16) as f32, Some(mantle), Some((edge, border)));
      for (i, (rect, (_, _, look))) in rects.iter().zip(buttons(state.screen)).enumerate() {
         let edge = if state.pressed == Some(i) {
            themed(MAUVE, 13)
         } else if state.active && state.focus == i {
            focus
         } else if state.hover == Some(i) {
            themed(LAVENDER, 13)
         } else {
            match look {
               Look::Primary => themed(MAUVE, 18),
               Look::Danger => themed(RED, 18),
               Look::Plain => themed(SURFACE2, 18),
            }
         };
         g.rounded(*rect, s(BUTTON_HEIGHT / 2) as f32, Some(button), Some((edge, border)));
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
   text(dc, &body, body_rect(width, height, dpi), s(16), 400, body_color, DT_WORDBREAK | DT_END_ELLIPSIS);
   for (i, (rect, (label, _, look))) in rects.iter().zip(buttons(state.screen)).enumerate() {
      let color = if state.contrast {
         button_ink
      } else if state.active && state.focus == i {
         BLUE
      } else {
         match look {
            Look::Primary => MAUVE,
            Look::Danger => RED,
            Look::Plain => TEXT,
         }
      };
      text(dc, label, *rect, s(15), 600, color, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
   }
}

// --- Window -----------------------------------------------------------------

fn hit(state: &State, hwnd: Hwnd, lparam: isize) -> Option<usize> {
   let (x, y) = (i32::from(lparam as i16), i32::from((lparam >> 16) as i16));
   let mut client = Rect::default();
   // SAFETY: `hwnd` is our window.
   unsafe { GetClientRect(hwnd, &raw mut client) };
   button_rects(state.screen, client.right, client.bottom, state.dpi)
      .iter()
      .position(|r| x >= r.left && x < r.right && y >= r.top && y < r.bottom)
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
   let Some(Some(action)) = with_state(|state| buttons(state.screen).get(index).map(|b| b.1))
   else {
      return;
   };
   match action {
      Action::Go(screen) => {
         with_state(|state| {
            if screen == Screen::Update {
               state.installed = actions::installed();
            }
            state.screen = if screen == Screen::Repair && !actions::can_repair(state.installed.as_deref()) {
               Screen::ReopenSetup
            } else {
               screen
            };
            state.release = None;
            state.focus = 0;
            state.hover = None;
            state.pressed = None;
         });
         redraw(hwnd);
      },
      Action::Check(_) | Action::Download => {
         let Some((release, expected)) = with_state(|state| {
            state.screen = if action == Action::Download {
               Screen::Downloading
            } else {
               Screen::Checking
            };
            state.focus = 0;
            state.hover = None;
            state.pressed = None;
            (state.release.take(), state.installed.clone())
         }) else { return };
         redraw(hwnd);
         thread::spawn(move || {
            let result = if let Action::Check(channel) = action {
               updates::check(channel).map(|r| {
                  let current = r.current();
                  Outcome::Checked(r, current)
               })
            } else {
               release
                  .ok_or_else(|| "Select a release first.".to_owned())
                  .and_then(|r| r.install_for(expected.as_deref()))
                  .map(Outcome::Applied)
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
      Action::Open | Action::Show | Action::Recheck => {
         with_state(|state| {
            state.screen = Screen::Opening;
            state.hover = None;
            state.pressed = None;
            state.focus = 0;
         });
         redraw(hwnd);
         thread::spawn(move || {
            let launch = actions::open(action == Action::Open, action == Action::Show);
            if let Ok(mut slot) = UPDATE_RESULT.lock() {
               *slot = Some(Ok(Outcome::Launched(launch)));
            }
            // SAFETY: the worker posts a notification, never a pointer.
            unsafe { PostMessageW(WINDOW.load(Ordering::Relaxed), WM_APP, 0, 0) };
         });
      },
      Action::Run(task) => {
         let Some(installed) = with_state(|state| {
            state.screen = Screen::Busy(task);
            state.hover = None;
            state.pressed = None;
            state.focus = 0;
            state.installed.clone()
         }) else { return };
         redraw(hwnd);
         thread::spawn(move || {
            let result = actions::run_checked(task, Some(installed.as_deref()));
            if let Ok(mut slot) = RESULT.lock() {
               *slot = Some((task, result));
            }
            // SAFETY: posting to a window that may be gone is harmless.
            unsafe { PostMessageW(WINDOW.load(Ordering::Relaxed), WM_APP, 0, 0) };
         });
      },
   }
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
               let backwards = wparam == VK_RIGHT || (wparam == VK_TAB && unsafe { GetKeyState(VK_SHIFT) } < 0);
               with_state(|state| {
                  let count = buttons(state.screen).len().max(1);
                  // Buttons run right to left, so Left moves to a later one.
                  state.focus = if backwards {
                     (state.focus + count - 1) % count
                  } else {
                     (state.focus + 1) % count
                  };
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
               state.focus = 0;
               state.hover = None;
               state.pressed = None;
               state.installed = actions::installed();
               match result {
                  Ok(Outcome::Launched(status)) => {
                     state.screen = Screen::Opened(status);
                  },
                  Ok(Outcome::Checked(r, true)) => {
                     state.message = format!(
                        "You're running the current {} build ({}).",
                        r.channel.name(),
                        r.tag
                     );
                     state.screen = Screen::Current;
                  },
                  Ok(Outcome::Checked(r, false)) => {
                     state.message = format!(
                        "Installed: {}\n{}: {}\n\nThis replaces the installed build, even when \
                         it is newer. Your plugins and settings stay in place. Restart Discord after installing.",
                        state.installed.as_deref().map_or_else(|| "None".to_owned(), updates::describe),
                        r.channel.name(),
                        r.tag
                     );
                     state.release = Some(r);
                     state.screen = Screen::Available;
                  },
                  Ok(Outcome::Applied(message)) => {
                     state.message = message;
                     state.screen = Screen::Done(Task::Install);
                  },
                  Err(message) => {
                     state.message = message;
                     state.screen = Screen::UpdateError;
                  },
               }
            });
            redraw(hwnd);
         }
         let result = RESULT.lock().ok().and_then(|mut slot| slot.take());
         if let Some((task, result)) = result {
            with_state(|state| {
               state.installed = actions::installed();
               state.focus = 0;
               state.hover = None;
               state.pressed = None;
               match result {
                  Ok(message) => {
                     state.message = message;
                     state.screen = Screen::Done(task);
                  },
                  Err(message) => {
                     state.message = message;
                     state.screen = Screen::Failed(task);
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

fn new_state(screen: Screen, dpi: u32) -> State {
   State {
      screen,
      installed: actions::installed(),
      release: None,
      message: String::new(),
      hover: None,
      pressed: None,
      focus: 0,
      active: true,
      contrast: high_contrast(),
      dpi,
      icon: Icon::new(scale(HEADER_ICON, dpi)),
   }
}

/// Shows the window and runs it until it closes.
pub fn show(screen: Screen) {
   // SAFETY: plain Win32 window setup on this thread.
   unsafe {
      SetProcessDpiAwarenessContext(-4);
      start_gdiplus();
      let dpi = GetDpiForSystem();
      if let Ok(mut slot) = STATE.lock() {
         *slot = Some(new_state(screen, dpi));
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
pub fn render(screen: Screen, dpi: u32, message: &str, out: &Path) -> io::Result<()> {
   start_gdiplus();
   let mut state = new_state(screen, dpi);
   state.message = message.to_owned();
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
         Screen::Channels, Screen::Available, Screen::Current, Screen::Checking, Screen::Downloading, Screen::UpdateError,
         Screen::Uninstall,
         Screen::Busy(Task::Install),
         Screen::Done(Task::Install),
         Screen::Done(Task::Uninstall),
         Screen::Opening,
         Screen::ReopenSetup,
         Screen::Opened(actions::Launch::Hidden),
         Screen::Opened(actions::Launch::Occupied),
         Screen::Opened(actions::Launch::Failed),
         Screen::Opened(actions::Launch::Window),
         Screen::Opened(actions::Launch::Pending),
         Screen::Opened(actions::Launch::NoWindow),
         Screen::Failed(Task::Install),
         Screen::Failed(Task::Uninstall),
      ] {
         for dpi in [96, 120, 144, 192] {
            let rects = button_rects(screen, scale(WIDTH, dpi), scale(HEIGHT, dpi), dpi);
            let body = body_rect(scale(WIDTH, dpi), scale(HEIGHT, dpi), dpi);
            assert_eq!(rects.len(), buttons(screen).len());
            assert!(rects.iter().all(|r| r.left >= scale(PAD, dpi)), "{screen:?} at {dpi}");
            assert!(rects.iter().all(|r| r.right - r.left >= scale(100, dpi)), "{screen:?} at {dpi}");
            assert!(rects.iter().all(|r| r.top - body.bottom >= scale(20, dpi)), "{screen:?} at {dpi}");
            assert!(rects.windows(2).all(|pair| pair[0].left > pair[1].right), "{screen:?} at {dpi}");
         }
      }
   }

   #[test]
   fn launch_retry_never_installs_or_starts_two_windows() {
      use actions::Launch;
      for result in [Launch::NoWindow, Launch::Failed] {
         let choices = buttons(Screen::Opened(result));
         assert!(choices[0].1 == Action::Open);
         assert!(choices[1].1 == Action::Go(Screen::Update));
         assert!(!choices.iter().any(|(_, action, _)| matches!(action, Action::Run(_))));
      }
      assert!(buttons(Screen::Opened(Launch::Pending))[0].1 == Action::Recheck);
      assert!(buttons(Screen::Opened(Launch::Hidden))[0].1 == Action::Show);
      assert!(buttons(Screen::ReopenSetup).iter().all(|(_, action, _)| !matches!(action, Action::Run(_))));
      for state in [Screen::Opening, Screen::Opened(Launch::Pending), Screen::Opened(Launch::Window), Screen::Opened(Launch::Occupied), Screen::Opened(Launch::Hidden)] {
         assert!(!buttons(state).iter().any(|(_, action, _)| *action == Action::Open));
      }
   }

   #[test]
   fn repair_reinstalls_the_setup_payload_and_can_return_to_manage() {
      assert!(buttons(Screen::Update).iter().any(|(_, action, _)| *action == Action::Go(Screen::Repair)));
      assert!(buttons(Screen::Repair)[0].1 == Action::Run(Task::Install));
      assert!(buttons(Screen::Repair)[1].1 == Action::Go(Screen::Update));
   }

   #[test]
   fn shared_app_icon_loads_at_caption_and_header_sizes() {
      for size in [16, 20, 24, 32, 52, 65, 78, 104] {
         assert_ne!(Icon::new(size).0, 0, "{size}px");
      }
   }

   #[test]
   fn developer_is_opt_in_and_stable_is_accessible() {
      let choices = buttons(Screen::Channels);
      assert!(matches!(choices[0], ("Stable", Action::Check(Channel::Stable), Look::Primary)));
      assert!(choices.iter().any(|choice| {
         matches!(choice, ("Developer", Action::Check(Channel::Developer), Look::Plain))
      }));
      assert!(choices.iter().all(|(_, action, _)| *action != Action::Download));
      assert!(buttons(Screen::Available).iter().any(|(_, action, _)| *action == Action::Download));
      for screen in [Screen::Available, Screen::UpdateError] {
         assert!(buttons(screen).iter().any(|(_, action, _)| *action == Action::Go(Screen::Channels)));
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
      render(Screen::Install, 96, "", &out).unwrap();
      let bytes = fs::read(&out).unwrap();
      assert_eq!(&bytes[..2], b"BM");
      assert_eq!(i32::from_le_bytes(bytes[18..22].try_into().unwrap()), WIDTH);
      fs::remove_file(out).unwrap();
   }
}
