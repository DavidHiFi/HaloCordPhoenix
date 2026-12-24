use std::cell::RefCell;

mod logic;

use hcs_logic::{
   Palette,
   States,
};
use sunbird::plugin::{
   appearance::{
      Look,
      LookError,
      theme_css,
   },
   log::{
      Level,
      write,
   },
};

/// Every colour and the corner scale, each with MochaCord's value as default.
/// Clearing a colour box brings its default back.
#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "bgTertiary",
      title = "Deepest background",
      description = "Server list and the darkest panels (hex, like #11111b). Clear any colour box to get the default colour back",
      default = "#11111b"
   )]
   bg_tertiary:  String,
   #[setting(
      key = "bgSecondary",
      title = "Side background",
      description = "Channel list and side panels",
      default = "#181825"
   )]
   bg_secondary: String,
   #[setting(
      key = "bgPrimary",
      title = "Main background",
      description = "The chat area",
      default = "#1e1e2e"
   )]
   bg_primary:   String,
   #[setting(
      key = "bgElevated",
      title = "Raised background",
      description = "Buttons, banners, badges and raised chips",
      default = "#313244"
   )]
   bg_elevated:  String,
   #[setting(
      key = "popout",
      title = "Menus and pop-ups",
      description = "Menus, tooltips, pop-outs, modals and the cards inside them. This is the \
                     colour they take. How see-through they are is the glass amount below, \
                     laid on HaloCord's solid menu backing",
      default = "#1e1e2e"
   )]
   popout:       String,
   #[setting(
      key = "menuGlass",
      title = "Glass menus",
      description = "Menus, pop-ups, tooltips, dropdowns and cards take the see-through \
                     amount below. They draw inside Discord's window, where Windows cannot \
                     blur the chat behind them, so HaloCord lays every see-through menu \
                     colour on a solid Mocha backing and words behind never show through. \
                     Off makes every menu solid in the colour above",
      default = true
   )]
   menu_glass:   bool,
   #[setting(
      key = "menuGlassOpacity",
      title = "Menu glass amount",
      description = "How much of the menu colour shows over HaloCord's solid backing, 80 to \
                     100 percent. 100 is the menu colour exactly as above. Below 80, words \
                     behind a menu could read through it, so 80 is the lowest it goes",
      default = 100.0
   )]
   menu_glass_opacity: f64,
   #[setting(
      key = "accent",
      title = "Accent",
      description = "Buttons, links and selected items",
      default = "#89b4fa"
   )]
   accent:       String,
   #[setting(key = "text", title = "Text", description = "Normal text", default = "#cdd6f4")]
   text:         String,
   #[setting(
      key = "textMuted",
      title = "Muted text",
      description = "Timestamps, hints and quiet channels",
      default = "#7f849c"
   )]
   text_muted:   String,
   #[setting(
      key = "border",
      title = "Borders",
      description = "Lines between panels",
      default = "#45475a"
   )]
   border:       String,
   #[setting(
      key = "stateColours",
      title = "Mocha button and list states",
      description = "Sets the colours Discord uses for buttons, list rows, tick boxes, switches, \
                     text boxes and scrollbars when you point at, press or pick them. Off keeps \
                     Discord's own, which are light greys and white",
      default = true
   )]
   state_colours: bool,
   #[setting(
      key = "control",
      title = "Button fill",
      description = "Inside every button. It stays the same when you point at or press it",
      default = "#1e1e2e"
   )]
   control:       String,
   #[setting(
      key = "controlEdge",
      title = "Button edge",
      description = "A button's edge at rest, and the edge of text boxes and tick boxes",
      default = "#45475a"
   )]
   control_edge:  String,
   #[setting(
      key = "hoverEdge",
      title = "Pointing edge",
      description = "The edge of a button you point at, and of the text box you type in",
      default = "#89b4fa"
   )]
   hover_edge:    String,
   #[setting(
      key = "pressedEdge",
      title = "Pressed edge",
      description = "The edge of a button while it is pressed",
      default = "#cba6f7"
   )]
   pressed_edge:  String,
   #[setting(
      key = "selected",
      title = "Selected",
      description = "Ticked boxes and switches when you point at them, and a main button you point at",
      default = "#b4befe"
   )]
   selected:      String,
   #[setting(
      key = "rowHover",
      title = "Row you point at",
      description = "The wash behind a channel, member or menu row under the pointer (#rrggbbaa sets see-through)",
      default = "#3132448c"
   )]
   row_hover:     String,
   #[setting(
      key = "rowSelected",
      title = "Open row",
      description = "The wash behind the channel or settings page that is open",
      default = "#45475aa6"
   )]
   row_selected:  String,
   #[setting(
      key = "danger",
      title = "Danger buttons",
      description = "Delete, leave and block buttons, and the do-not-disturb dot",
      default = "#f38ba8"
   )]
   danger:        String,
   #[setting(
      key = "success",
      title = "Good news",
      description = "Joined and saved messages, and the online dot",
      default = "#a6e3a1"
   )]
   success:       String,
   #[setting(
      key = "warning",
      title = "In-between notices",
      description = "Slow down warnings, and the idle dot",
      default = "#f9e2af"
   )]
   warning:       String,
   #[setting(
      key = "solidButtons",
      title = "Solid main buttons",
      description = "Fill main buttons like Download and Save with the accent, the way Discord does. \
                     Off gives them the button fill with an accent edge and label",
      default = false
   )]
   solid_buttons: bool,
   #[setting(
      key = "extraColours",
      title = "More Discord colours",
      description = "Any other Discord colour by name, one per line, like --text-link: #f5c2e7. \
                     These win over everything above",
      default = "",
      multiline
   )]
   extra_colours: String,
   #[setting(
      key = "useDefaults",
      title = "Use the default Mocha colours",
      description = "Ignores every colour above and uses the default Mocha colours, without losing what you typed. \
                     Turn it off to get your colours back",
      default = false
   )]
   use_defaults:  bool,
   #[setting(
      key = "radius",
      title = "Corner roundness",
      description = "1 is Discord's own corners, 0 is square, up to 3. Anything but 1 turns on \
                     HaloCord's corner reshaper, which can leave white boxes and see-through \
                     holes around buttons on Windows",
      default = 1.0
   )]
   radius:        f64,
   #[setting(
      key = "stayDark",
      title = "Stay dark on a light Discord",
      description = "Tells HaloCord this is a dark theme, so when Discord itself is set to light \
                     every colour the Mocha palette leaves unspecified is turned dark too, and nothing shows \
                     white. Off leaves those colours as Discord's light ones",
      default = true
   )]
   stay_dark:     bool,
}

impl Options {
   /// The palette, the state colours (when on) and the extra lines. The
   /// pop-out colour carries the glass amount, and the floating tokens the
   /// token map does not name take it too, ahead of the user's own lines.
   fn look(self) -> (Palette, Option<States>, String) {
      let radius_scale = self.radius;
      let glass_opacity = self.menu_glass_opacity.round().clamp(0.0, 100.0) as u32;
      if self.use_defaults {
         let mut palette = hcs_logic::mocha_palette(radius_scale);
         palette.popout =
            logic::glass_popout(&palette.popout, self.menu_glass, glass_opacity);
         let states = self.state_colours.then(States::mocha);
         let extra = logic::floating_lines(&palette.popout);
         return (palette, states, extra);
      }
      let popout = logic::glass_popout(&self.popout, self.menu_glass, glass_opacity);
      let palette = Palette {
         bg_tertiary: self.bg_tertiary,
         bg_secondary: self.bg_secondary,
         bg_primary: self.bg_primary,
         bg_elevated: self.bg_elevated,
         popout: popout.clone(),
         accent: self.accent,
         text: self.text,
         text_muted: self.text_muted,
         border: self.border,
         radius_scale,
      };
      let states = self.state_colours.then_some(States {
         control:       self.control,
         control_edge:  self.control_edge,
         hover_edge:    self.hover_edge,
         pressed_edge:  self.pressed_edge,
         selected:      self.selected,
         row_hover:     self.row_hover,
         row_selected:  self.row_selected,
         danger:        self.danger,
         success:       self.success,
         warning:       self.warning,
         solid_buttons: self.solid_buttons,
      });
      let extra = format!("{}\n{}", logic::floating_lines(&popout), self.extra_colours);
      (palette, states, extra)
   }
}

thread_local! {
   static SHOWN: RefCell<Option<Look>> = const { RefCell::new(None) };
}

fn apply(options: Options) -> Result<(), String> {
   let stay_dark = options.stay_dark;
   let (palette, states, extra) = options.look();
   let mut css = hcs_logic::theme_css_with(&palette, states.as_ref(), &extra);
   if stay_dark {
      css.insert_str(0, hcs_logic::DARK_MODE_TAG);
   }
   // The old look goes first, so dropping it cannot take back the new one.
   SHOWN.set(None);
   match theme_css(&css) {
      Ok(look) => {
         SHOWN.set(Some(look));
         Ok(())
      },
      Err(LookError::Failed(why)) => {
         write(Level::Warn, &why);
         Err(why)
      },
      // Desktop Sunbird refuses this too when it cannot find the colour table
      // in the running Discord build.
      Err(LookError::NotOnThisPlatform) => {
         Err("HaloCord cannot recolour this Discord build yet".to_owned())
      },
   }
}

struct MochaLook;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [],
   description: "Catppuccin Mocha colours for HaloCord, with matching button, list and \
                 switch states, every colour adjustable",
   version: "0.6.0",
   author: "DavidHiFi",
)]
impl Plugin for MochaLook {
   async fn init() -> Result<(), String> {
      apply(Options::load())
   }

   async fn setting_changed(_key: OptionsKey, settings: Options) {
      let _ = apply(settings);
   }
}
