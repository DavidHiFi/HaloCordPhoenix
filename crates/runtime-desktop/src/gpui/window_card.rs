//! The General tab's Window card: Windows' titlebar, the glass, the corners,
//! the app icon and the minimum size, each with its default and one reset.

use std::sync::{
   Arc,
   Mutex,
   PoisonError,
};

use super::{
   Action,
   BtnSize,
   BtnVariant,
   Builder,
   RawDiv,
   SELECT_FN_VTBL,
   fraction,
   native_select,
   register_action,
};
use crate::window::{
   self,
   Choice,
   Corners,
   Glass,
   Icon,
   MAX_BLUR,
   MAX_RADIUS,
   MAX_SHADE,
   MIN_FILL,
   MIN_MENU_OPACITY,
   NoticeMotion,
   SPEEDS,
   Spinner,
   Unfocused,
   WindowConfig,
};
use crate::notices::{
   self,
   Notice,
   NoticeAction,
};

/// What a Window card button or picker does.
#[derive(Clone, Copy)]
pub(super) enum WindowStep {
   Glass(Glass),
   Unfocused(Unfocused),
   Corners(Corners),
   Icon(Icon),
   PickIcon,
   Tint,
   Strength,
   Shade,
   MenuFill,
   MenuOpacity,
   SettingsBlur,
   SettingsOpacity,
   NoticeBlur,
   NoticeOpacity,
   NoticeRadius,
   NoticeMotion(NoticeMotion),
   NoticeSpeed,
   NoticePreview,
   Spinner(Spinner),
   SpinnerSpeed,
   Reset,
}

pub(super) fn card(b: &Builder) -> RawDiv {
   let config = window::load();
   let mut rows = glass_rows(b, &config);
   rows.extend(icon_rows(b, &config));
   let mut card = b.card(12.0, 16.0, 8.0, 0.20);
   for (at, row) in rows.into_iter().enumerate() {
      if at > 0 {
         card = b.push_div(card, b.divider());
      }
      card = b.push_div(card, row);
   }
   card
}

/// The titlebar, the glass and how it looks.
fn glass_rows(b: &Builder, config: &WindowConfig) -> Vec<RawDiv> {
   let defaults = WindowConfig::default();
   let mut rows = titlebar_rows(b, config);
   rows.extend(sheet_rows(b, config, &defaults));
   rows.extend(menu_rows(b, config, &defaults));
   rows.extend(settings_rows(b, config, &defaults));
   rows.extend(notice_rows(b, config, &defaults));
   rows.extend(spinner_rows(b, config, &defaults));
   rows.extend(background_rows(b, config));
   rows
}

/// A row whose button opens a prompt for its number.
fn number(b: &Builder, id: &str, title: &str, about: &str, now: &str, step: WindowStep) -> RawDiv {
   b.action_row(
      id,
      title,
      about,
      now,
      BtnVariant::Secondary,
      BtnSize::Medium,
      Action::Window(step),
   )
}

/// The glass behind Settings.
fn settings_rows(b: &Builder, config: &WindowConfig, defaults: &WindowConfig) -> Vec<RawDiv> {
   vec![
      number(
         b,
         "sunbird-window-settings-blur",
         "Settings blur",
         &format!(
            "How far Settings blurs what is behind it, 0 to {MAX_BLUR} pixels. 0 makes it solid. \
             Default {}.",
            defaults.settings_blur,
         ),
         &format!("{} px", config.settings_blur),
         WindowStep::SettingsBlur,
      ),
      number(
         b,
         "sunbird-window-settings-opacity",
         "Settings tint",
         &format!(
            "How much of the theme's colour covers that blur, {MIN_FILL} to 100 percent. Default \
             {} percent.",
            defaults.settings_opacity,
         ),
         &format!("{}%", config.settings_opacity),
         WindowStep::SettingsOpacity,
      ),
   ]
}

/// How pop-up notifications look and move.
fn notice_rows(b: &Builder, config: &WindowConfig, defaults: &WindowConfig) -> Vec<RawDiv> {
   vec![
      number(
         b,
         "sunbird-window-notice-blur",
         "Notification blur",
         &format!(
            "How far pop-up notifications blur what is behind them, 0 to {MAX_BLUR} pixels. 0 \
             makes them solid. Default {}.",
            defaults.notice_blur,
         ),
         &format!("{} px", config.notice_blur),
         WindowStep::NoticeBlur,
      ),
      number(
         b,
         "sunbird-window-notice-opacity",
         "Notification tint",
         &format!(
            "How much of the theme's colour covers that blur, {MIN_FILL} to 100 percent. Default \
             {} percent.",
            defaults.notice_opacity,
         ),
         &format!("{}%", config.notice_opacity),
         WindowStep::NoticeOpacity,
      ),
      number(
         b,
         "sunbird-window-notice-radius",
         "Notification corners",
         &format!(
            "How round they are, 0 to {MAX_RADIUS} pixels. Default {}.",
            defaults.notice_radius,
         ),
         &format!("{} px", config.notice_radius),
         WindowStep::NoticeRadius,
      ),
      pick(
         b,
         "sunbird-window-notice-motion",
         "Notification animation",
         "How they open and close.",
         config.notice_motion,
         WindowStep::NoticeMotion,
      ),
      number(
         b,
         "sunbird-window-notice-speed",
         "Notification speed",
         &speed_text("they open and close"),
         &format!("{}%", config.notice_speed),
         WindowStep::NoticeSpeed,
      ),
      number(
         b,
         "sunbird-window-notice-preview",
         "Try a notification",
         "Shows one with the settings above.",
         "Show",
         WindowStep::NoticePreview,
      ),
   ]
}

/// What turns while Discord starts.
fn spinner_rows(b: &Builder, config: &WindowConfig, defaults: &WindowConfig) -> Vec<RawDiv> {
   vec![
      pick(
         b,
         "sunbird-window-spinner",
         "Startup spinner",
         &format!(
            "What shows while Discord starts and connects. Default {}.",
            defaults.spinner.label(),
         ),
         config.spinner,
         WindowStep::Spinner,
      ),
      number(
         b,
         "sunbird-window-spinner-speed",
         "Spinner speed",
         &speed_text("the app icon spinner moves"),
         &format!("{}%", config.spinner_speed),
         WindowStep::SpinnerSpeed,
      ),
   ]
}

fn speed_text(what: &str) -> String {
   format!(
      "How fast {what}, {} to {} percent. Default 100 percent.",
      SPEEDS.start(),
      SPEEDS.end(),
   )
}

/// The titlebar switches.
fn titlebar_rows(b: &Builder, config: &WindowConfig) -> Vec<RawDiv> {
   let mut rows = vec![b.switch_row(
         "sunbird-window-native-titlebar",
         "Windows titlebar",
         Some(
            "Windows draws the titlebar, its buttons and snap layouts in place of Discord's \
             strip, and shows the channel name as the title.",
         ),
         config.native_titlebar,
         Action::SetWindowSwitch(|config, on| config.native_titlebar = on),
      ),
   ];
   rows.push(
      b.switch_row(
         "sunbird-window-hide-title-row",
         "Hide Discord's title row",
         Some(
            "With the native titlebar on, the row under it with back and forward, the inbox, help \
             and Discord's own window buttons hides, so only one titlebar shows. Off, the row \
             stays.",
         ),
         config.hide_title_row,
         Action::SetWindowSwitch(|config, on| config.hide_title_row = on),
      ),
   );
   rows.push(
      b.switch_row(
         "sunbird-window-title-buttons",
         "Title bar buttons",
         Some(
            "Plugins like Restart Button and Toolbox put their buttons at the right of the row \
             Discord's hidden title row leaves. Off, or with that row showing, they go in the \
             channel header.",
         ),
         config.title_buttons,
         Action::SetWindowSwitch(|config, on| config.title_buttons = on),
      ),
   );
   rows
}

/// The glass sheet, its tint and how much of it the panels keep.
fn sheet_rows(b: &Builder, config: &WindowConfig, defaults: &WindowConfig) -> Vec<RawDiv> {
   let mut rows = Vec::new();
   rows.push(
      pick(
         b,
         "sunbird-window-glass",
         "Glass",
         "Frosted blur behind the titlebar and the window, as one sheet. Tinted keeps the colour \
          with no blur, and Off makes the window solid. Settings and notifications have their own \
          blur below. Menus and tooltips keep the menu backing.",
         config.glass,
         WindowStep::Glass,
      ),
   );
   rows.push(
      b.action_row(
         "sunbird-window-tint",
         "Glass tint",
         &format!(
            "The colour laid over the blur, at {} percent. Default {} at {} percent.",
            config.strength,
            window::hex(defaults.tint),
            defaults.strength,
         ),
         &window::hex(config.tint),
         BtnVariant::Secondary,
         BtnSize::Medium,
         Action::Window(WindowStep::Tint),
      ),
   );
   rows.push(
      b.action_row(
         "sunbird-window-strength",
         "Tint strength",
         "How much the tint covers the blur, 0 to 100 percent. Lower shows more of what is \
          behind, blurred.",
         &format!("{}%", config.strength),
         BtnVariant::Secondary,
         BtnSize::Medium,
         Action::Window(WindowStep::Strength),
      ),
   );
   rows.push(
      b.action_row(
         "sunbird-window-shade",
         "Panel shade",
         &format!(
            "How much of their own colour the side bars and lists keep over the glass, 0 to \
             {MAX_SHADE} percent. The chat under the titlebar stays clear at every value, so the \
             two read as one sheet. 0 makes the side bars clear too. Default {} percent.",
            defaults.shade,
         ),
         &format!("{}%", config.shade),
         BtnVariant::Secondary,
         BtnSize::Medium,
         Action::Window(WindowStep::Shade),
      ),
   );
   rows
}

/// How menus, pop-ups and cards back and fade.
fn menu_rows(b: &Builder, config: &WindowConfig, defaults: &WindowConfig) -> Vec<RawDiv> {
   let mut rows = Vec::new();
   rows.push(
      b.action_row(
         "sunbird-window-menu-fill",
         "Menu backing",
         &format!(
            "Menus, pop-ups and cards draw over other things in the window. When a theme gives \
             them a see-through colour, it is laid on this one so text behind never reads \
             through. Default {}.",
            window::hex(defaults.menu_fill),
         ),
         &window::hex(config.menu_fill),
         BtnVariant::Secondary,
         BtnSize::Medium,
         Action::Window(WindowStep::MenuFill),
      ),
   );
   rows.push(
      b.action_row(
         "sunbird-window-menu-opacity",
         "Menu opacity",
         &format!(
            "How solid menus, pop-ups and cards draw, {MIN_MENU_OPACITY} to 100 percent. Default \
             {} percent, where nothing behind them shows.",
            defaults.menu_opacity,
         ),
         &format!("{}%", config.menu_opacity),
         BtnVariant::Secondary,
         BtnSize::Medium,
         Action::Window(WindowStep::MenuOpacity),
      ),
   );
   rows
}

/// The window's background when focus or the battery saver moves.
fn background_rows(b: &Builder, config: &WindowConfig) -> Vec<RawDiv> {
   let mut rows = vec![pick(
         b,
         "sunbird-window-unfocused",
         "When the window is in the background",
         "Glass can stay, or the window can go solid while another app has focus.",
         config.unfocused,
         WindowStep::Unfocused,
      ),
   ];
   rows.push(
      b.switch_row(
         "sunbird-window-battery-glass",
         "Glass on battery saver",
         Some("Keep the glass while battery saver is on. Off, the window goes solid to save power."),
         config.battery_glass,
         Action::SetWindowSwitch(|config, on| config.battery_glass = on),
      ),
   );
   rows
}

/// The corners, the app icon and the rest.
fn icon_rows(b: &Builder, config: &WindowConfig) -> Vec<RawDiv> {
   let mut rows = Vec::new();
   rows.push(
      pick(
         b,
         "sunbird-window-corners",
         "Corners",
         "The window's corners, drawn by Windows.",
         config.corners,
         WindowStep::Corners,
      ),
   );
   rows.push(
      pick(
         b,
         "sunbird-window-icon",
         "App icon",
         "The icon on the window, the taskbar, Alt+Tab and the tray. Discord puts its own back \
          everywhere.",
         config.icon,
         WindowStep::Icon,
      ),
   );
   let file = if config.icon_path.is_empty() {
      "None chosen yet.".to_owned()
   } else {
      config.icon_path.clone()
   };
   rows.push(
      b.action_row(
         "sunbird-window-icon-file",
         "Your own icon",
         &format!("A .ico or .png file. {file}"),
         "Choose File",
         BtnVariant::Secondary,
         BtnSize::Medium,
         Action::Window(WindowStep::PickIcon),
      ),
   );
   rows.push(
      b.switch_row(
         "sunbird-window-tray-icon",
         "Tray icon follows",
         Some("The tray shows the app icon too, in place of Discord's own and its unread dot."),
         config.tray_icon,
         Action::SetWindowSwitch(|config, on| config.tray_icon = on),
      ),
   );
   rows.push(
      b.switch_row(
         "sunbird-window-shortcuts",
         "Shortcuts follow",
         Some(
            "The Start menu, desktop and pinned taskbar shortcuts for Discord and HaloCord show \
             the app icon. Each is backed up before its first change.",
         ),
         config.shortcuts,
         Action::SetWindowSwitch(|config, on| config.shortcuts = on),
      ),
   );
   rows.push(
      b.switch_row(
         "sunbird-window-no-min-size",
         "Let the window shrink",
         Some("Resize the window below Discord's own minimum size."),
         config.no_min_size,
         Action::SetWindowSwitch(|config, on| config.no_min_size = on),
      ),
   );
   rows.push(b.text_block("Status", &window::status()));
   rows.push(
      b.action_row(
         "sunbird-window-reset",
         "Reset window settings",
         "Every setting on this card goes back to its default.",
         "Reset",
         BtnVariant::Secondary,
         BtnSize::Medium,
         Action::Window(WindowStep::Reset),
      ),
   );
   rows
}

/// A title, a line under it, and a picker of `T`'s choices, or a button that
/// steps to the next choice where the native picker is missing.
fn pick<T: Choice>(
   b: &Builder,
   id: &str,
   title: &str,
   subtitle: &str,
   current: T,
   step: fn(T) -> WindowStep,
) -> RawDiv {
   let at = T::ALL.iter().position(|&choice| choice == current).unwrap_or(0);
   let names: Vec<&str> = T::ALL.iter().map(|choice| choice.label()).collect();
   if b.sym.div_push_any.is_some() {
      let choose = register_action(Action::Choose(
         T::ALL.iter().map(|&choice| Action::Window(step(choice))).collect(),
      ));
      if let Some(mut select) = native_select(id, &names, Some(at), &raw const SELECT_FN_VTBL, choose)
      {
         let mut stack = b.v_stack(8.0);
         stack = b.push_div(stack, b.text_block(title, subtitle));
         let mut wrap = b.raw_div();
         b.style_div(&mut wrap, |s| s.length(s.at.size[0], fraction(1.0)));
         if b.push_any(&mut wrap, &mut select) {
            return b.push_div(stack, wrap);
         }
      }
   }
   let next = T::ALL[(at + 1) % T::ALL.len()];
   b.action_row(
      id,
      title,
      subtitle,
      current.label(),
      BtnVariant::Secondary,
      BtnSize::Medium,
      Action::Window(step(next)),
   )
}

pub(super) fn run(step: WindowStep) {
   let defaults = WindowConfig::default();
   match step {
      WindowStep::Glass(glass) => window::update(|config| config.glass = glass),
      WindowStep::Unfocused(unfocused) => window::update(|config| config.unfocused = unfocused),
      WindowStep::Corners(corners) => window::update(|config| config.corners = corners),
      WindowStep::Icon(Icon::Custom) if window::load().icon_path.is_empty() => pick_icon(),
      WindowStep::Icon(icon) => {
         window::update(|config| config.icon = icon);
         restart_hint();
      },
      WindowStep::PickIcon => pick_icon(),
      WindowStep::Tint => prompt(
         &format!("Glass tint, as #rrggbb (default {})", window::hex(defaults.tint)),
         |text| {
            let color = phoenix_themes::parse_css_color(text.trim())
               .ok_or("That is not a colour. Try one like #1e1e2e.")?;
            window::update(|config| config.tint = color.with_alpha(u8::MAX));
            Ok(())
         },
      ),
      WindowStep::Strength => prompt(
         &format!("Tint strength, 0 to 100 (default {})", defaults.strength),
         |text| {
            let value = percent(text, 100)?;
            window::update(|config| config.strength = value);
            Ok(())
         },
      ),
      WindowStep::Shade => prompt(
         &format!("Panel shade, 0 to {MAX_SHADE} (default {})", defaults.shade),
         |text| {
            let value = percent(text, MAX_SHADE)?;
            window::update(|config| config.shade = value);
            Ok(())
         },
      ),
      WindowStep::MenuFill => prompt(
         &format!("Menu backing, as #rrggbb (default {})", window::hex(defaults.menu_fill)),
         |text| {
            let color = phoenix_themes::parse_css_color(text.trim())
               .ok_or("That is not a colour. Try one like #1e1e2e.")?;
            window::update(|config| config.menu_fill = color.with_alpha(u8::MAX));
            Ok(())
         },
      ),
      WindowStep::MenuOpacity => prompt(
         &format!(
            "Menu opacity, {MIN_MENU_OPACITY} to 100 (default {})",
            defaults.menu_opacity
         ),
         |text| {
            let value = percent(text, 100)?;
            if value < MIN_MENU_OPACITY {
               return Err("Below 80 percent, text behind a menu reads through it.");
            }
            window::update(|config| config.menu_opacity = value);
            Ok(())
         },
      ),
      WindowStep::SettingsBlur => prompt(
         &format!("Settings blur in pixels, 0 to {MAX_BLUR} (default {})", defaults.settings_blur),
         |text| {
            let value = percent(text, MAX_BLUR)?;
            window::update(|config| config.settings_blur = value);
            Ok(())
         },
      ),
      WindowStep::SettingsOpacity => prompt(
         &format!("Settings tint, {MIN_FILL} to 100 (default {})", defaults.settings_opacity),
         |text| {
            let value = percent(text, 100)?;
            if value < MIN_FILL {
               return Err("That number is out of range.");
            }
            window::update(|config| config.settings_opacity = value);
            Ok(())
         },
      ),
      WindowStep::NoticeBlur => prompt(
         &format!("Notification blur in pixels, 0 to {MAX_BLUR} (default {})", defaults.notice_blur),
         |text| {
            let value = percent(text, MAX_BLUR)?;
            window::update(|config| config.notice_blur = value);
            Ok(())
         },
      ),
      WindowStep::NoticeOpacity => prompt(
         &format!("Notification tint, {MIN_FILL} to 100 (default {})", defaults.notice_opacity),
         |text| {
            let value = percent(text, 100)?;
            if value < MIN_FILL {
               return Err("That number is out of range.");
            }
            window::update(|config| config.notice_opacity = value);
            Ok(())
         },
      ),
      WindowStep::NoticeRadius => prompt(
         &format!("Notification corners in pixels, 0 to {MAX_RADIUS} (default {})", defaults.notice_radius),
         |text| {
            let value = percent(text, MAX_RADIUS)?;
            window::update(|config| config.notice_radius = value);
            Ok(())
         },
      ),
      WindowStep::NoticeSpeed => prompt(
         &format!("Notification speed, 25 to 200 (default {})", defaults.notice_speed),
         |text| {
            let value = percent(text, *SPEEDS.end())?;
            if value < *SPEEDS.start() {
               return Err("That number is out of range.");
            }
            window::update(|config| config.notice_speed = value);
            Ok(())
         },
      ),
      WindowStep::SpinnerSpeed => prompt(
         &format!("Spinner speed, 25 to 200 (default {})", defaults.spinner_speed),
         |text| {
            let value = percent(text, *SPEEDS.end())?;
            if value < *SPEEDS.start() {
               return Err("That number is out of range.");
            }
            window::update(|config| config.spinner_speed = value);
            Ok(())
         },
      ),
      WindowStep::NoticeMotion(motion) => window::update(|config| config.notice_motion = motion),
      WindowStep::NoticePreview => {
         notices::show(Notice::plain(
            "HaloCord",
            "This is a notification",
            Some("It closes by itself after a few seconds."),
         ));
      },
      WindowStep::Spinner(spinner) => window::update(|config| config.spinner = spinner),
      WindowStep::Reset => {
         let icon = window::load().icon;
         window::reset();
         phoenix_ui_desktop::toast("Window settings are back to their defaults.");
         if icon != defaults.icon {
            restart_hint();
         }
      },
   }
   crate::settings::refresh();
}

fn percent(text: &str, max: u8) -> Result<u8, &'static str> {
   text
      .trim()
      .trim_end_matches("px")
      .trim_end_matches('%')
      .trim()
      .parse::<u8>()
      .ok()
      .filter(|&value| value <= max)
      .ok_or("That number is out of range.")
}

fn prompt(title: &str, apply: fn(&str) -> Result<(), &'static str>) {
   crate::modal::open_prompt(crate::modal::Prompt {
      title:     title.to_owned(),
      on_submit: Arc::new(move |text| {
         if let Err(err) = apply(&text) {
            phoenix_ui_desktop::toast(err);
         }
         crate::settings::refresh();
      }),
   });
}

const PICK_ICON: phoenix_ui_desktop::Pick = phoenix_ui_desktop::Pick {
   title:      "Choose an app icon (.ico, .png)",
   label:      "Icons",
   extensions: &["ico", "png"],
};

fn pick_icon() {
   let spawned = std::thread::Builder::new()
      .name("sunbird-icon-pick".to_owned())
      .spawn(|| {
         let Some(path) = phoenix_ui_desktop::pick_path(&PICK_ICON) else {
            return;
         };
         let path = path.to_string_lossy().into_owned();
         window::update(|config| {
            config.icon = Icon::Custom;
            config.icon_path = path;
         });
         crate::settings::refresh();
         restart_hint();
      });
   if let Err(err) = spawned {
      log::warn!("window: icon picker: {err}");
   }
}

/// Asks for the restart that puts a changed icon everywhere Windows keeps a
/// copy of it: the taskbar, Alt+Tab, the tray and the shortcuts. A second
/// change replaces the banner still up from the first.
fn restart_hint() {
   static LAST: Mutex<Option<u64>> = Mutex::new(None);
   let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
   if let Some(id) = last.take() {
      notices::dismiss(id);
   }
   let notice = Notice {
      accent:   None,
      duration: None,
      actions:  vec![
         NoticeAction::new("Restart", true, crate::restart_after_update),
         NoticeAction::new("Later", false, || {}),
      ],
      ..Notice::plain(
         "HaloCord",
         "App icon changed",
         Some(
            "Restart Discord to finish changing the icon everywhere, including the taskbar, \
             Alt+Tab and the shortcuts. A call or stream in progress ends with the restart.",
         ),
      )
   };
   *last = notices::show(notice);
   if last.is_none() {
      phoenix_ui_desktop::toast("Restart Discord to finish changing the app icon.");
   }
}
