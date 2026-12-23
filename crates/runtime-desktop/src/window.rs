//! The window tweaks on Windows: Windows' own titlebar in place of Discord's
//! strip, a frosted glass backdrop the titlebar and body share, the app icon
//! everywhere Windows shows it, and the window's minimum size.
//!
//! Saved in `window.conf` in Sunbird's home as `key=value` lines, apart from
//! `launcher.conf`, which the launchers read with `/bin/sh`.

use std::{
   path::{
      Path,
      PathBuf,
   },
   sync::{
      Mutex,
      OnceLock,
      PoisonError,
   },
};

use phoenix_themes::{
   Color,
   parse_css_color,
};

#[cfg(windows)] mod windows;

/// A setting with a fixed set of choices, saved by name.
pub trait Choice: Copy + PartialEq + Sized + 'static {
   const ALL: &'static [Self];
   fn name(self) -> &'static str;
   fn label(self) -> &'static str;
   fn parse(raw: &str) -> Option<Self> {
      Self::ALL.iter().copied().find(|choice| choice.name() == raw.trim())
   }
}

macro_rules! choice {
   ($ty:ident { $($variant:ident => $name:literal, $label:literal),+ $(,)? }) => {
      #[derive(Clone, Copy, Debug, PartialEq, Eq)]
      pub enum $ty { $($variant),+ }

      impl Choice for $ty {
         const ALL: &'static [Self] = &[$(Self::$variant),+];

         fn name(self) -> &'static str {
            match self { $(Self::$variant => $name),+ }
         }

         fn label(self) -> &'static str {
            match self { $(Self::$variant => $label),+ }
         }
      }
   };
}

choice!(Glass {
   Frosted => "frosted", "Frosted",
   Clear => "clear", "Tinted, no blur",
   Off => "off", "Off (solid)",
});

choice!(Unfocused {
   Keep => "keep", "Stay glass",
   Solid => "solid", "Go solid",
});

choice!(Corners {
   Round => "round", "Round",
   Small => "small", "Slightly round",
   Square => "square", "Square",
});

choice!(Icon {
   Discord => "discord", "Discord",
   Halo => "halo", "HaloCord",
   Mocha => "mocha", "MochaCord",
   Gradient => "gradient", "Mocha gradient",
   Custom => "custom", "Your own file",
});

choice!(NoticeMotion {
   Slide => "slide", "Slide in",
   Fade => "fade", "Fade in",
   Off => "off", "No motion",
});

choice!(Spinner {
   Ring => "ring", "App icon with a turning ring",
   Pulse => "pulse", "App icon with a pulsing glow",
   Discord => "discord", "Discord's own",
});

impl Icon {
   /// Reads the choices, and `green`, the old name of HaloCord's green-edged
   /// icon, as HaloCord, so a saved setting keeps a sensible icon.
   pub fn parse(raw: &str) -> Option<Self> {
      if raw.trim() == "green" {
         return Some(Self::Halo);
      }
      <Self as Choice>::parse(raw)
   }
}

/// Every window setting, with [`Default`] as the reset.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(clippy::struct_excessive_bools, reason = "each flag is its own setting")]
pub struct WindowConfig {
   /// Windows draws the titlebar and its buttons, and Discord's strip hides.
   pub native_titlebar: bool,
   /// With the native titlebar, Discord's own title row (back and forward,
   /// the inbox, help and its window buttons) hides too.
   pub hide_title_row:  bool,
   /// The row hidden that way shows plugins' title bar buttons. Off, they draw
   /// in the channel header.
   pub title_buttons:   bool,
   pub glass:           Glass,
   /// The colour the glass is tinted with.
   pub tint:            Color,
   /// How strongly the tint covers the blur, 0 to 100 percent.
   pub strength:        u8,
   /// How much of their own colour panels keep over the glass, 0 to
   /// [`MAX_SHADE`] percent. Zero makes the titlebar and body one sheet.
   pub shade:           u8,
   /// The colour see-through menus, pop-ups and cards are laid on.
   pub menu_fill:       Color,
   /// How solid menus, pop-ups and cards draw, [`MIN_MENU_OPACITY`] to 100
   /// percent. At 100 nothing behind them reads through.
   pub menu_opacity:    u8,
   pub unfocused:       Unfocused,
   /// Keeps the glass on battery saver, which otherwise turns it solid.
   pub battery_glass:   bool,
   pub corners:         Corners,
   pub icon:            Icon,
   /// The `.ico` or `.png` for [`Icon::Custom`].
   pub icon_path:       String,
   /// The tray icon follows the app icon.
   pub tray_icon:       bool,
   /// The Start menu, desktop and pinned taskbar shortcuts follow it too.
   pub shortcuts:       bool,
   /// Lets the window shrink below Discord's own minimum size.
   pub no_min_size:     bool,
   /// How far pop-up notifications blur what is behind them, in pixels, up to
   /// [`MAX_BLUR`]. Zero makes them solid.
   pub notice_blur:     u8,
   /// How much of the notification's own colour covers that blur,
   /// [`MIN_FILL`] to 100 percent.
   pub notice_opacity:  u8,
   /// Its corner radius in pixels, up to [`MAX_RADIUS`].
   pub notice_radius:   u8,
   pub notice_motion:   NoticeMotion,
   /// How fast it opens and closes, in [`SPEEDS`] percent.
   pub notice_speed:    u8,
   /// How far Settings blurs the chat behind it, in pixels, up to
   /// [`MAX_BLUR`]. Zero makes it solid.
   pub settings_blur:   u8,
   /// How much of the theme's colour covers that blur, [`MIN_FILL`] to 100
   /// percent.
   pub settings_opacity: u8,
   /// What turns while Discord starts and connects.
   pub spinner:         Spinner,
   /// How fast it turns, in [`SPEEDS`] percent.
   pub spinner_speed:   u8,
}

/// The widest blur the settings allow, in pixels.
pub const MAX_BLUR: u8 = 64;
/// The least colour a blurred surface keeps, below which text on it is hard
/// to read.
pub const MIN_FILL: u8 = 20;
/// The roundest notification corner, in pixels.
pub const MAX_RADIUS: u8 = 32;
/// The slowest and fastest motion, in percent.
pub const SPEEDS: std::ops::RangeInclusive<u8> = 25..=200;

/// The most panel shade the setting allows, past which glass reads flat.
pub const MAX_SHADE: u8 = 65;

/// The least menu opacity the setting allows, below which text behind a
/// menu starts to read through it.
pub const MIN_MENU_OPACITY: u8 = 80;

/// Catppuccin Mocha's base: the house solid surface for menus.
/// Catppuccin Mocha's crust: the house glass tint at 55 percent in the
/// accent, the one material every window uses when Windows draws the
/// caption, so the titlebar and body join without a step.
const MOCHA_BASE: Color = Color::rgb(0x1e, 0x1e, 0x2e);
const MOCHA_CRUST: Color = Color::rgb(0x11, 0x11, 0x1b);

impl Default for WindowConfig {
   fn default() -> Self {
      Self {
         native_titlebar: true,
         hide_title_row:  true,
         title_buttons:   true,
         glass:           Glass::Frosted,
         tint:            MOCHA_CRUST,
         strength:        55,
         shade:           50,
         menu_fill:       MOCHA_BASE,
         menu_opacity:    100,
         unfocused:       Unfocused::Keep,
         battery_glass:   false,
         corners:         Corners::Round,
         icon:            Icon::Discord,
         icon_path:       String::new(),
         tray_icon:       true,
         shortcuts:       true,
         no_min_size:     false,
         notice_blur:     16,
         notice_opacity:  50,
         notice_radius:   16,
         notice_motion:   NoticeMotion::Slide,
         notice_speed:    100,
         settings_blur:   48,
         settings_opacity: 55,
         spinner:         Spinner::Ring,
         spinner_speed:   100,
      }
   }
}

fn flag(raw: &str) -> Option<bool> {
   match raw.trim() {
      "true" => Some(true),
      "false" => Some(false),
      _ => None,
   }
}

fn percent(raw: &str, max: u8) -> Option<u8> {
   raw.trim().parse::<u8>().ok().filter(|&value| value <= max)
}

fn ranged(raw: &str, range: std::ops::RangeInclusive<u8>) -> Option<u8> {
   raw.trim().parse::<u8>().ok().filter(|value| range.contains(value))
}

/// `#rrggbb`, dropping alpha, which [`WindowConfig::strength`] sets instead.
pub fn hex(color: Color) -> String {
   format!("#{:02x}{:02x}{:02x}", color.r, color.g, color.b)
}

impl WindowConfig {
   /// Reads `text`, keeping the default for every key it lacks or can't read.
   #[must_use]
   pub fn parse(text: &str) -> Self {
      let mut config = Self::default();
      for line in text.lines() {
         let Some((key, raw)) = line.split_once('=') else {
            continue;
         };
         let _ = match key.trim() {
            "native_titlebar" => flag(raw).map(|v| config.native_titlebar = v),
            "hide_title_row" => flag(raw).map(|v| config.hide_title_row = v),
            "title_buttons" => flag(raw).map(|v| config.title_buttons = v),
            "glass" => Glass::parse(raw).map(|v| config.glass = v),
            "tint" => parse_css_color(raw.trim()).map(|v| config.tint = v.with_alpha(u8::MAX)),
            "strength" => percent(raw, 100).map(|v| config.strength = v),
            "shade" => percent(raw, MAX_SHADE).map(|v| config.shade = v),
            "menu_fill" => {
               parse_css_color(raw.trim()).map(|v| config.menu_fill = v.with_alpha(u8::MAX))
            },
            "menu_opacity" => percent(raw, 100)
               .filter(|&v| v >= MIN_MENU_OPACITY)
               .map(|v| config.menu_opacity = v),
            "unfocused" => Unfocused::parse(raw).map(|v| config.unfocused = v),
            "battery_glass" => flag(raw).map(|v| config.battery_glass = v),
            "corners" => Corners::parse(raw).map(|v| config.corners = v),
            "icon" => Icon::parse(raw).map(|v| config.icon = v),
            "icon_path" => {
               raw.trim().clone_into(&mut config.icon_path);
               Some(())
            },
            "tray_icon" => flag(raw).map(|v| config.tray_icon = v),
            "shortcuts" => flag(raw).map(|v| config.shortcuts = v),
            "no_min_size" => flag(raw).map(|v| config.no_min_size = v),
            "notice_blur" => percent(raw, MAX_BLUR).map(|v| config.notice_blur = v),
            "notice_opacity" => {
               ranged(raw, MIN_FILL..=100).map(|v| config.notice_opacity = v)
            },
            "notice_radius" => percent(raw, MAX_RADIUS).map(|v| config.notice_radius = v),
            "notice_motion" => NoticeMotion::parse(raw).map(|v| config.notice_motion = v),
            "notice_speed" => ranged(raw, SPEEDS).map(|v| config.notice_speed = v),
            "settings_blur" => percent(raw, MAX_BLUR).map(|v| config.settings_blur = v),
            "settings_opacity" => {
               ranged(raw, MIN_FILL..=100).map(|v| config.settings_opacity = v)
            },
            "spinner" => Spinner::parse(raw).map(|v| config.spinner = v),
            "spinner_speed" => ranged(raw, SPEEDS).map(|v| config.spinner_speed = v),
            _ => None,
         };
      }
      config
   }

   #[must_use]
   pub fn render(&self) -> String {
      format!(
         "native_titlebar={}\nhide_title_row={}\ntitle_buttons={}\nglass={}\ntint={}\nstrength={}\n\
          shade={}\nmenu_fill={}\n\
          menu_opacity={}\nunfocused={}\n\
          battery_glass={}\ncorners={}\nicon={}\nicon_path={}\ntray_icon={}\nshortcuts={}\n\
          no_min_size={}\nnotice_blur={}\nnotice_opacity={}\nnotice_radius={}\n\
          notice_motion={}\nnotice_speed={}\nsettings_blur={}\nsettings_opacity={}\n\
          spinner={}\nspinner_speed={}\n",
         self.native_titlebar,
         self.hide_title_row,
         self.title_buttons,
         self.glass.name(),
         hex(self.tint),
         self.strength,
         self.shade,
         hex(self.menu_fill),
         self.menu_opacity,
         self.unfocused.name(),
         self.battery_glass,
         self.corners.name(),
         self.icon.name(),
         self.icon_path.replace(['\r', '\n'], ""),
         self.tray_icon,
         self.shortcuts,
         self.no_min_size,
         self.notice_blur,
         self.notice_opacity,
         self.notice_radius,
         self.notice_motion.name(),
         self.notice_speed,
         self.settings_blur,
         self.settings_opacity,
         self.spinner.name(),
         self.spinner_speed,
      )
   }

   /// The tint as Windows' accent policy takes it.
   #[must_use]
   pub fn accent_tint(&self) -> u32 {
      phoenix_themes::glass::accent_tint(self.tint, self.strength)
   }

   /// What see-through menus, pop-ups and cards are laid on: the fill colour
   /// at the menu opacity.
   #[must_use]
   pub fn menu_backing(&self) -> Color {
      let percent = self.menu_opacity.clamp(MIN_MENU_OPACITY, 100);
      self.menu_fill
         .with_alpha(u8::try_from(u32::from(percent) * 255 / 100).unwrap_or(u8::MAX))
   }

   /// Whether `other` changes the colours Discord draws, so the theme has to
   /// be laid again.
   fn recolours(&self, other: &Self) -> bool {
      self.shade != other.shade
         || self.menu_fill != other.menu_fill
         || self.menu_opacity != other.menu_opacity
   }

   /// The alpha panels keep over the glass.
   #[must_use]
   pub fn shade_alpha(&self) -> u8 {
      u8::try_from(u32::from(self.shade.min(MAX_SHADE)) * 255 / 100).unwrap_or(u8::MAX)
   }
}

/// The settings as last read or written.
static CURRENT: Mutex<Option<WindowConfig>> = Mutex::new(None);

/// Keeps saves in order across save threads.
static SAVE: Mutex<()> = Mutex::new(());

/// Sunbird's home, known before the runtime's state is.
static HOME: OnceLock<PathBuf> = OnceLock::new();

/// Remembers where the settings are, for what Discord draws before the runtime
/// is up, such as its startup screen.
pub fn remember_home(home: &Path) {
   let _ = HOME.set(home.to_owned());
}

fn path() -> Option<PathBuf> {
   HOME
      .get()
      .or_else(|| phoenix_runtime::state().map(|state| &state.home))
      .map(|home| home.join("window.conf"))
}

fn load_from_disk() -> WindowConfig {
   path().map_or_else(WindowConfig::default, |path| match std::fs::read_to_string(&path) {
      Ok(text) => WindowConfig::parse(&text),
      Err(err) => {
         if err.kind() != std::io::ErrorKind::NotFound {
            log::warn!("window.conf could not be read, using defaults: {err}");
         }
         WindowConfig::default()
      },
   })
}

/// The saved settings, or the defaults when there are none yet.
pub fn load() -> WindowConfig {
   let mut current = CURRENT.lock().unwrap_or_else(PoisonError::into_inner);
   // Defaults read before the file's place is known must not stick: they would
   // put Discord's icon back on the shortcuts and be saved over the real ones.
   if current.is_none() && path().is_none() {
      return WindowConfig::default();
   }
   current.get_or_insert_with(load_from_disk).clone()
}

/// Changes the settings, applies them to the open windows and saves them,
/// off the calling thread.
pub fn update(change: impl FnOnce(&mut WindowConfig)) {
   let (config, recolour) = {
      let mut current = CURRENT.lock().unwrap_or_else(PoisonError::into_inner);
      let config = current.get_or_insert_with(load_from_disk);
      let before = config.clone();
      change(config);
      let config = config.clone();
      drop(current);
      let recolour = config.recolours(&before);
      (config, recolour)
   };
   apply(&config);
   if recolour {
      crate::mana_theme::glass_changed();
   }
   let spawned = std::thread::Builder::new()
      .name("sunbird-window-save".to_owned())
      .spawn(save);
   if let Err(err) = spawned {
      log::warn!("window.conf: {err}");
   }
}

/// Puts every window setting back to its default.
pub fn reset() {
   update(|config| *config = WindowConfig::default());
}

fn save() {
   let _writing = SAVE.lock().unwrap_or_else(PoisonError::into_inner);
   let Some(path) = path() else {
      return;
   };
   let text = load().render();
   let tmp = path.with_extension("conf.tmp");
   let written = std::fs::write(&tmp, text).and_then(|()| std::fs::rename(&tmp, &path));
   if let Err(err) = written {
      log::warn!("window.conf: {}: {err}", path.display());
      phoenix_ui_desktop::toast(&format!("Could not save the window settings: {err}"));
   }
}

fn apply(config: &WindowConfig) {
   #[cfg(windows)]
   windows::apply(config);
   #[cfg(not(windows))]
   let _ = config;
   crate::title_bar::reroute();
}

/// Hooks Discord's titlebar strip and tray icon, from `prepare`.
#[cfg(windows)]
pub fn install(image: &phoenix_hook::image::Image<'static>, ix: &crate::located::LazyIndex<'_>) {
   windows::install(image, ix);
}

/// The alpha `mana_theme` gives panels over the glass while it shows, or
/// `None` while the window is solid.
pub fn glass_shade() -> Option<u8> {
   #[cfg(windows)]
   return windows::glass_shade();
   #[cfg(not(windows))]
   None
}

/// What see-through menus, pop-ups and cards are laid on, from the settings.
pub fn menu_backing() -> phoenix_themes::Color {
   load().menu_backing()
}

/// What is hooked and dressed, in a line for the settings page.
pub fn status() -> String {
   #[cfg(windows)]
   return windows::status();
   #[cfg(not(windows))]
   String::from("Windows only")
}

/// Starts the window tweaks once the runtime is up.
pub fn start() {
   #[cfg(windows)]
   windows::start(&load());
   crate::title_bar::reroute();
}

/// Whether Discord's title row is hooked, so plugin buttons can draw in it.
pub fn title_row_hooked() -> bool {
   #[cfg(windows)]
   return windows::row_ready();
   #[cfg(not(windows))]
   false
}

/// Whether plugins' title bar buttons draw in the strip Discord's hidden title
/// row leaves.
pub fn title_bar_buttons() -> bool {
   #[cfg(windows)]
   return windows::title_buttons();
   #[cfg(not(windows))]
   false
}

#[cfg(test)]
mod tests {
   use super::{
      Choice,
      Corners,
      Glass,
      Icon,
      MAX_SHADE,
      MIN_MENU_OPACITY,
      NoticeMotion,
      Spinner,
      Unfocused,
      WindowConfig,
   };

   #[test]
   fn defaults_read_too_early_do_not_stick() {
      assert_eq!(super::load(), WindowConfig::default());
      let home = std::env::temp_dir().join(format!("sunbird-window-{}", std::process::id()));
      std::fs::create_dir_all(&home).unwrap();
      std::fs::write(home.join("window.conf"), "icon=mocha\n").unwrap();
      super::remember_home(&home);
      let icon = super::load().icon;
      std::fs::remove_dir_all(&home).unwrap();
      assert_eq!(icon, Icon::Mocha);
   }

   #[test]
   fn missing_file_means_defaults() {
      assert_eq!(WindowConfig::parse(""), WindowConfig::default());
   }

   #[test]
   fn round_trips_every_setting() {
      let config = WindowConfig {
         native_titlebar: false,
         hide_title_row:  false,
         title_buttons:   false,
         glass:           Glass::Clear,
         tint:            phoenix_themes::Color::rgb(0x1e, 0x1e, 0x2e),
         strength:        38,
         shade:           40,
         menu_fill:       phoenix_themes::Color::rgb(0x18, 0x18, 0x25),
         menu_opacity:    90,
         unfocused:       Unfocused::Solid,
         battery_glass:   true,
         corners:         Corners::Square,
         icon:            Icon::Custom,
         icon_path:       r"C:\Users\me\Pictures\my icon.ico".to_owned(),
         tray_icon:       false,
         shortcuts:       false,
         no_min_size:     true,
         notice_blur:     40,
         notice_opacity:  70,
         notice_radius:   8,
         notice_motion:   NoticeMotion::Fade,
         notice_speed:    150,
         settings_blur:   0,
         settings_opacity: 80,
         spinner:         Spinner::Pulse,
         spinner_speed:   50,
      };
      assert_eq!(WindowConfig::parse(&config.render()), config);
   }

   #[test]
   fn skips_junk_and_out_of_range_values() {
      let config = WindowConfig::parse(
         "glass=sparkly\nstrength=101\nshade=90\ntint=nope\nnative_titlebar=maybe\nicon=green\n\
          menu_opacity=40\nmenu_fill=nope\nno equals sign\nnotice_blur=65\nnotice_opacity=10\n\
          notice_speed=5\nspinner=cube\n",
      );
      let defaults = WindowConfig::default();
      assert_eq!(config.glass, defaults.glass);
      assert_eq!(config.strength, defaults.strength);
      assert_eq!(config.shade, defaults.shade);
      assert_eq!(config.tint, defaults.tint);
      assert_eq!(config.menu_opacity, defaults.menu_opacity);
      assert_eq!(config.menu_fill, defaults.menu_fill);
      assert_eq!(config.native_titlebar, defaults.native_titlebar);
      assert_eq!(config.icon, Icon::Halo);
      assert_eq!(config.notice_blur, defaults.notice_blur);
      assert_eq!(config.notice_opacity, defaults.notice_opacity);
      assert_eq!(config.notice_speed, defaults.notice_speed);
      assert_eq!(config.spinner, defaults.spinner);
   }

   #[test]
   fn tint_drops_alpha_and_packs_for_windows() {
      let config = WindowConfig::parse("tint=#11111b80\nstrength=55\n");
      assert_eq!(config.tint.a, u8::MAX);
      assert_eq!(config.accent_tint(), 0x8c1b_1111);
   }

   #[test]
   fn defaults_are_one_titlebar_over_house_glass() {
      let config = WindowConfig::default();
      assert!(config.native_titlebar);
      assert!(config.hide_title_row);
      assert!(config.title_buttons);
      assert_eq!(config.glass, Glass::Frosted);
      assert_eq!(config.tint, phoenix_themes::Color::rgb(0x11, 0x11, 0x1b));
      assert_eq!(config.strength, 55);
      assert_eq!(config.accent_tint(), 0x8c1b_1111);
   }

   #[test]
   fn menus_default_solid_mocha() {
      let mut config = WindowConfig::default();
      assert_eq!(config.menu_backing(), phoenix_themes::Color::rgb(0x1e, 0x1e, 0x2e));
      config.menu_opacity = MIN_MENU_OPACITY;
      assert_eq!(config.menu_backing().a, 204);
      config.menu_opacity = 0;
      assert_eq!(config.menu_backing().a, 204);
   }

   #[test]
   fn shade_alpha_follows_percent() {
      let mut config = WindowConfig::default();
      assert_eq!(config.shade_alpha(), 127);
      config.shade = 0;
      assert_eq!(config.shade_alpha(), 0);
      config.shade = MAX_SHADE;
      assert_eq!(config.shade_alpha(), 165);
   }

   #[test]
   fn path_line_breaks_never_reach_the_file() {
      let config = WindowConfig {
         icon_path: "a\nglass=off".to_owned(),
         ..WindowConfig::default()
      };
      assert_eq!(WindowConfig::parse(&config.render()).glass, Glass::Frosted);
   }

   #[test]
   fn choices_parse_their_names() {
      for glass in Glass::ALL {
         assert_eq!(Glass::parse(glass.name()), Some(*glass));
      }
      assert_eq!(Corners::parse(" small "), Some(Corners::Small));
      assert_eq!(Icon::parse("Mocha"), None);
   }

   #[test]
   fn icons_name_the_three_apps() {
      let labels: Vec<&str> = Icon::ALL.iter().map(|icon| icon.label()).collect();
      assert_eq!(labels, ["Discord", "HaloCord", "MochaCord", "Mocha gradient", "Your own file"]);
      assert_eq!(Icon::parse("green"), Some(Icon::Halo));
      assert_eq!(Icon::parse("mocha"), Some(Icon::Mocha));
   }
}
