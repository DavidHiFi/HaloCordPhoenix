//! What HaloCord-Sunbird plugins compute, apart from the Sunbird calls, so
//! `cargo test` checks it on the host. Each plugin crate depends on this one.

pub mod audio;
pub mod base64;
pub mod json;
pub mod links;
pub mod local;
pub mod mana;
pub mod permissions;
pub mod roles;
pub mod time;
pub mod voice;

/// How a user is mentioned in a message.
#[must_use]
pub fn mention(user: u64) -> String {
   format!("<@{user}>")
}

/// Where a user's profile link points.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkStyle {
   /// `https://discord.com/users/<id>`, opens in any browser or client.
   Web,
   /// `discord://-/users/<id>`, opens straight in the desktop client.
   App,
}

/// Wraps a link in `<` `>`, which Discord shows as a plain link with no preview card.
#[must_use]
pub fn no_preview(url: &str) -> String {
   format!("<{url}>")
}

#[must_use]
pub fn user_url(user: u64, style: LinkStyle) -> String {
   match style {
      LinkStyle::Web => format!("https://discord.com/users/{user}"),
      LinkStyle::App => format!("discord://-/users/{user}"),
   }
}

/// How several copied links are joined.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Separator {
   NewLine,
   Space,
}

impl Separator {
   const fn text(self) -> &'static str {
      match self {
         Self::NewLine => "\n",
         Self::Space => " ",
      }
   }
}

/// Joins links in order, dropping blanks and repeats.
#[must_use]
pub fn join_links<I, S>(links: I, separator: Separator) -> Option<String>
where
   I: IntoIterator<Item = S>,
   S: AsRef<str>,
{
   let mut kept: Vec<String> = Vec::new();
   for link in links {
      let link = link.as_ref().trim();
      if !link.is_empty() && !kept.iter().any(|seen| seen == link) {
         kept.push(link.to_owned());
      }
   }
   (!kept.is_empty()).then(|| kept.join(separator.text()))
}

mod stickers;
pub use stickers::{StickerFormat, clamp_size, sticker_url};

/// What `insert-composer` types for a mention, with a space after it when asked.
#[must_use]
pub fn mention_insert(user: u64, trailing_space: bool) -> String {
   let mut text = mention(user);
   if trailing_space {
      text.push(' ');
   }
   text
}

/// The values a Sunbird desktop theme can set, plus the floating surface.
#[derive(Clone, Debug, PartialEq)]
pub struct Palette {
   pub bg_tertiary:  String,
   pub bg_secondary: String,
   pub bg_primary:   String,
   pub bg_elevated:  String,
   /// Menus, pop-outs, tooltips, modals and cards: the surfaces over content.
   pub popout:       String,
   pub accent:       String,
   pub text:         String,
   pub text_muted:   String,
   pub border:       String,
   pub radius_scale: f64,
}

/// MochaCord's colours: Catppuccin Mocha surfaces with MochaCord's blue accent.
/// The popout is its acrylic popup fill, the Mocha base the glass is tinted with.
pub const MOCHA: [(&str, &str); 9] = [
   ("bgTertiary", "#11111b"),
   ("bgSecondary", "#181825"),
   ("bgPrimary", "#1e1e2e"),
   ("bgElevated", "#313244"),
   ("accent", "#89b4fa"),
   ("text", "#cdd6f4"),
   ("textMuted", "#7f849c"),
   ("border", "#45475a"),
   ("popout", "#1e1e2e"),
];

/// Discord's own corners. Any other scale turns on Sunbird's corner
/// reshaper, which re-cuts every rounded box on screen and on Windows can
/// leave white boxes and see-through holes around buttons.
pub const MOCHA_RADIUS: f64 = 1.0;

/// How buttons, list rows, switches, inputs, status marks and scrollbars look
/// in each state. Sunbird's short theme names leave these at Discord's own
/// values, which are light greys and whites made for Discord's palette.
#[derive(Clone, Debug, PartialEq)]
pub struct States {
   /// Button fill, the same at rest, hover and press.
   pub control:       String,
   /// A button's edge at rest.
   pub control_edge:  String,
   /// The edge on hover, and an input's focus edge.
   pub hover_edge:    String,
   /// The edge while pressed.
   pub pressed_edge:  String,
   /// The selected and checked colour, and a main button's hover.
   pub selected:      String,
   /// The wash behind a list row under the pointer.
   pub row_hover:     String,
   /// The wash behind the open or selected list row.
   pub row_selected:  String,
   /// Delete, leave and other danger buttons, and the do-not-disturb mark.
   pub danger:        String,
   /// Joined, saved and other good news, and the online mark.
   pub success:       String,
   /// Slow down and other in-between notices, and the idle mark.
   pub warning:       String,
   /// Main buttons filled with the accent, the way Discord draws them.
   pub solid_buttons: bool,
}

/// MochaCord's state colours: base fill, surface1 edge, blue hover, mauve
/// press, lavender selected, red danger, green success, yellow warning.
pub const MOCHA_STATES: [(&str, &str); 10] = [
   ("control", "#1e1e2e"),
   ("controlEdge", "#45475a"),
   ("hoverEdge", "#89b4fa"),
   ("pressedEdge", "#cba6f7"),
   ("selected", "#b4befe"),
   ("rowHover", "#3132448c"),
   ("rowSelected", "#45475aa6"),
   ("danger", "#f38ba8"),
   ("success", "#a6e3a1"),
   ("warning", "#f9e2af"),
];

/// MochaCord's own palette with the given corner scale.
#[must_use]
pub fn mocha_palette(radius_scale: f64) -> Palette {
   let value = |i: usize| MOCHA[i].1.to_owned();
   Palette {
      bg_tertiary: value(0),
      bg_secondary: value(1),
      bg_primary: value(2),
      bg_elevated: value(3),
      accent: value(4),
      text: value(5),
      text_muted: value(6),
      border: value(7),
      popout: value(8),
      radius_scale,
   }
}

impl States {
   #[must_use]
   pub fn mocha() -> Self {
      let value = |i: usize| MOCHA_STATES[i].1.to_owned();
      Self {
         control:       value(0),
         control_edge:  value(1),
         hover_edge:    value(2),
         pressed_edge:  value(3),
         selected:      value(4),
         row_hover:     value(5),
         row_selected:  value(6),
         danger:        value(7),
         success:       value(8),
         warning:       value(9),
         solid_buttons: false,
      }
   }
}

/// `#rgb`, `#rrggbb` or `#rrggbbaa`, lower-cased, else `None`.
#[must_use]
pub fn hex_colour(text: &str) -> Option<String> {
   let text = text.trim();
   let digits = text.strip_prefix('#')?;
   let ok = matches!(digits.len(), 3 | 6 | 8) && digits.chars().all(|c| c.is_ascii_hexdigit());
   ok.then(|| format!("#{}", digits.to_ascii_lowercase()))
}

/// The radius scale Sunbird is given, kept between square and very round.
#[must_use]
pub fn radius(scale: f64) -> f64 {
   if scale.is_finite() { scale.clamp(0.0, 3.0) } else { 1.0 }
}

fn colour_or(value: &str, fallback: &str) -> String {
   hex_colour(value).unwrap_or_else(|| fallback.to_owned())
}

/// Put before a theme's CSS, this tells Sunbird the theme is dark, so on a
/// light Discord it turns every colour the theme does not name dark too.
pub const DARK_MODE_TAG: &str = "/* @mode dark */\n";

/// The CSS Sunbird's `theme-css` takes. A colour that is not a hex colour
/// falls back to its MochaCord default, so a typo or a cleared box never
/// blanks the client. The corner scale is left out at 1, so Sunbird's corner
/// reshaper stays off.
#[must_use]
pub fn theme_css(palette: &Palette) -> String {
   theme_css_with(palette, None, "")
}

/// `theme_css`, plus every state colour when `states` is given, plus the
/// extra `--token: #colour` lines the user typed, which win over everything.
#[must_use]
pub fn theme_css_with(palette: &Palette, states: Option<&States>, extra: &str) -> String {
   let values = [
      ("bg-tertiary", &palette.bg_tertiary, MOCHA[0].1),
      ("bg-secondary", &palette.bg_secondary, MOCHA[1].1),
      ("bg-primary", &palette.bg_primary, MOCHA[2].1),
      ("bg-elevated", &palette.bg_elevated, MOCHA[3].1),
      ("accent-color", &palette.accent, MOCHA[4].1),
      ("text-normal", &palette.text, MOCHA[5].1),
      ("text-muted", &palette.text_muted, MOCHA[6].1),
      ("ui-border-color", &palette.border, MOCHA[7].1),
   ];
   let mut css = String::from(":root {");
   for (name, value, fallback) in values {
      css.push_str(&format!(" --{name}: {};", colour_or(value, fallback)));
   }
   if let Some(states) = states {
      for (name, colour) in state_tokens(palette, states) {
         css.push_str(&format!(" --{name}: {colour};"));
      }
   }
   // The surfaces and text the short names above do not reach. Without these
   // every unnamed token keeps the base theme's colour, white on the light one.
   for (name, colour) in mana::tokens(palette, states) {
      css.push_str(&format!(" --{name}: {colour};"));
   }
   for (name, colour) in extra_tokens(extra) {
      css.push_str(&format!(" --{name}: {colour};"));
   }
   let scale = radius(palette.radius_scale);
   if (scale - 1.0).abs() > 0.001 {
      css.push_str(&format!(" --radius-scale: {scale};"));
   }
   css.push_str(" }");
   css
}

/// Discord's own state colours, set to `states`.
#[must_use]
pub fn state_tokens(palette: &Palette, states: &States) -> Vec<(String, String)> {
   let s = |i: usize, value: &str| colour_or(value, MOCHA_STATES[i].1);
   let control = s(0, &states.control);
   let edge = s(1, &states.control_edge);
   let hover = s(2, &states.hover_edge);
   let pressed = s(3, &states.pressed_edge);
   let selected = s(4, &states.selected);
   let row_hover = s(5, &states.row_hover);
   let row_selected = s(6, &states.row_selected);
   let danger = s(7, &states.danger);
   let accent = colour_or(&palette.accent, MOCHA[4].1);
   let text = colour_or(&palette.text, MOCHA[5].1);
   let deep = colour_or(&palette.bg_secondary, MOCHA[1].1);
   let clear = "#00000000".to_owned();

   let mut out: Vec<(String, String)> = Vec::new();
   let mut set = |name: &str, colour: &str| out.push((name.to_owned(), colour.to_owned()));
   let rest_hover_press = ["default", "hover", "active"];

   // Grey buttons, like Cancel and Later: one fill, the edge shows the state.
   for (state, edge_colour) in rest_hover_press.iter().zip([&edge, &hover, &pressed]) {
      set(&format!("control-secondary-background-{state}"), &control);
      set(&format!("control-secondary-border-{state}"), edge_colour);
      set(&format!("control-secondary-text-{state}"), &text);
      set(&format!("control-secondary-icon-{state}"), &text);
   }

   // Main buttons, like Download and Save.
   let (fill, ink) = if states.solid_buttons {
      ([accent.clone(), selected.clone(), pressed.clone()], [deep.clone(), deep.clone(), deep.clone()])
   } else {
      ([control.clone(), control.clone(), control.clone()], [accent.clone(), selected.clone(), pressed.clone()])
   };
   let primary_edges = [&accent, &selected, &pressed];
   for (i, state) in rest_hover_press.iter().enumerate() {
      set(&format!("control-primary-background-{state}"), &fill[i]);
      set(&format!("control-primary-border-{state}"), primary_edges[i]);
      set(&format!("control-primary-text-{state}"), &ink[i]);
      set(&format!("control-primary-icon-{state}"), &ink[i]);
   }
   set("button-filled-brand-background", &fill[0]);
   set("button-filled-brand-background-hover", &fill[1]);
   set("button-filled-brand-background-active", &fill[2]);
   set("button-filled-brand-text", &ink[0]);

   // Danger buttons, both the filled and the quiet kind.
   for kind in ["primary", "secondary"] {
      for (state, edge_colour) in rest_hover_press.iter().zip([&danger, &selected, &pressed]) {
         let ink = if *state == "default" { &danger } else { edge_colour };
         set(&format!("control-critical-{kind}-background-{state}"), &control);
         set(&format!("control-critical-{kind}-border-{state}"), edge_colour);
         set(&format!("control-critical-{kind}-text-{state}"), ink);
         set(&format!("control-critical-{kind}-icon-{state}"), ink);
      }
   }

   // List rows: channels, members, settings pages, menus.
   set("interactive-background-default", &clear);
   set("interactive-background-hover", &row_hover);
   set("interactive-background-active", &row_selected);
   set("interactive-background-selected", &row_selected);

   // Text boxes: the edge turns blue on hover and while typing.
   set("input-border-default", &edge);
   set("input-border-hover", &hover);
   set("input-border-active", &hover);

   // Tick boxes and round picks: Mocha box, accent when on.
   for kind in ["checkbox", "radio"] {
      set(&format!("{kind}-background-default"), &deep);
      set(&format!("{kind}-background-hover"), &deep);
      set(&format!("{kind}-background-active"), &deep);
      set(&format!("{kind}-border-default"), &edge);
      set(&format!("{kind}-border-hover"), &hover);
      set(&format!("{kind}-border-active"), &pressed);
      set(&format!("{kind}-background-selected-default"), &accent);
      set(&format!("{kind}-background-selected-hover"), &selected);
      set(&format!("{kind}-border-selected-default"), &accent);
      set(&format!("{kind}-border-selected-hover"), &selected);
   }

   // Switches: a surface track when off, the accent when on.
   set("switch-background-default", &edge);
   set("switch-background-hover", &edge);
   set("switch-background-active", &edge);
   set("switch-border-default", &edge);
   set("switch-border-hover", &hover);
   set("switch-background-selected-default", &accent);
   set("switch-background-selected-hover", &selected);
   set("switch-border-selected-default", &accent);
   set("switch-border-selected-hover", &selected);

   // Scrollbars: a surface thumb on a clear track.
   for name in ["scrollbar-auto-thumb", "scrollbar-thin-thumb", "scrollbar-auto-scrollbar-color-thumb"] {
      set(name, &edge);
   }
   for name in ["scrollbar-auto-track", "scrollbar-thin-track", "scrollbar-auto-scrollbar-color-track"] {
      set(name, &clear);
   }
   out
}

/// The `--token: #colour` pairs in what the user typed, one per line or split
/// by `;`. Anything else is skipped, so a stray word cannot break the theme.
#[must_use]
pub fn extra_tokens(text: &str) -> Vec<(String, String)> {
   text
      .split([';', '\n'])
      .filter_map(|line| {
         let (name, value) = line.split_once(':')?;
         let name = name.trim().strip_prefix("--")?.to_ascii_lowercase();
         let ok = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
         if !ok {
            return None;
         }
         Some((name, hex_colour(value)?))
      })
      .collect()
}

#[cfg(test)]
mod tests {
   use super::*;

   fn mocha() -> Palette {
      Palette {
         bg_tertiary:  MOCHA[0].1.into(),
         bg_secondary: MOCHA[1].1.into(),
         bg_primary:   MOCHA[2].1.into(),
         bg_elevated:  MOCHA[3].1.into(),
         accent:       MOCHA[4].1.into(),
         text:         MOCHA[5].1.into(),
         text_muted:   MOCHA[6].1.into(),
         border:       MOCHA[7].1.into(),
         popout:       MOCHA[8].1.into(),
         radius_scale: MOCHA_RADIUS,
      }
   }

   #[test]
   fn mentions_and_links() {
      assert_eq!(mention(80351110224678912), "<@80351110224678912>");
      assert_eq!(mention_insert(1, true), "<@1> ");
      assert_eq!(mention_insert(1, false), "<@1>");
      assert_eq!(user_url(42, LinkStyle::Web), "https://discord.com/users/42");
      assert_eq!(user_url(42, LinkStyle::App), "discord://-/users/42");
      assert_eq!(no_preview("https://discord.com/users/42"), "<https://discord.com/users/42>");
   }

   #[test]
   fn joins_links_without_blanks_or_repeats() {
      let links = ["https://a/1.png", " ", "https://a/2.mp4", "https://a/1.png"];
      assert_eq!(
         join_links(links, Separator::NewLine).as_deref(),
         Some("https://a/1.png\nhttps://a/2.mp4")
      );
      assert_eq!(
         join_links(links, Separator::Space).as_deref(),
         Some("https://a/1.png https://a/2.mp4")
      );
      assert_eq!(join_links(Vec::<String>::new(), Separator::Space), None);
   }

   #[test]
   fn sticker_links() {
      assert_eq!(
         sticker_url(7, StickerFormat::Png, Some(160)),
         "https://media.discordapp.net/stickers/7.png?size=256"
      );
      assert_eq!(
         sticker_url(7, StickerFormat::Apng, None),
         "https://media.discordapp.net/stickers/7.png"
      );
      assert_eq!(
         sticker_url(7, StickerFormat::Gif, Some(4096)),
         "https://media.discordapp.net/stickers/7.gif?size=4096"
      );
      assert_eq!(
         sticker_url(7, StickerFormat::Lottie, Some(512)),
         "https://discord.com/stickers/7.json"
      );
      assert_eq!(clamp_size(1), 16);
      assert_eq!(clamp_size(9000), 4096);
      assert_eq!(clamp_size(512), 512);
   }

   #[test]
   fn colours() {
      assert_eq!(hex_colour(" #ABCDEF ").as_deref(), Some("#abcdef"));
      assert_eq!(hex_colour("#fff").as_deref(), Some("#fff"));
      assert_eq!(hex_colour("#11223344").as_deref(), Some("#11223344"));
      assert_eq!(hex_colour("red"), None);
      assert_eq!(hex_colour("#12345"), None);
      assert_eq!(hex_colour("#gggggg"), None);
   }

   #[test]
   fn mocha_theme_css() {
      let css = theme_css(&mocha());
      for line in [
         "--bg-tertiary: #11111b;",
         "--bg-secondary: #181825;",
         "--bg-primary: #1e1e2e;",
         "--bg-elevated: #313244;",
         "--accent-color: #89b4fa;",
         "--text-normal: #cdd6f4;",
         "--text-muted: #7f849c;",
         "--ui-border-color: #45475a;",
         "--modal-background: #1e1e2e;",
         "--panel-bg: #181825;",
         "--text-default: #cdd6f4;",
      ] {
         assert!(css.contains(line), "{line} is missing");
      }
      assert!(css.starts_with(":root { "));
      assert!(css.ends_with(" }"));
   }

   /// The owner's old MochaCord configuration: the token lines of his
   /// MochaCord.theme.css, the one the plugin replaces.
   const OLD_THEME: &str = "\
--bg-tertiary: #11111b
--bg-secondary: #181825
--bg-primary: #1e1e2e
--bg-elevated: #313244
--accent-color: #89b4fa
--text-normal: #cdd6f4
--text-muted: #7f849c
--ui-border-color: #45475a
--control-secondary-background-default: #1e1e2e
--control-secondary-border-default: #45475a
--control-secondary-text-default: #cdd6f4
--control-secondary-icon-default: #cdd6f4
--control-secondary-background-hover: #1e1e2e
--control-secondary-border-hover: #89b4fa
--control-secondary-text-hover: #cdd6f4
--control-secondary-icon-hover: #cdd6f4
--control-secondary-background-active: #1e1e2e
--control-secondary-border-active: #cba6f7
--control-secondary-text-active: #cdd6f4
--control-secondary-icon-active: #cdd6f4
--control-primary-background-default: #1e1e2e
--control-primary-border-default: #89b4fa
--control-primary-text-default: #89b4fa
--control-primary-icon-default: #89b4fa
--control-primary-background-hover: #1e1e2e
--control-primary-border-hover: #b4befe
--control-primary-text-hover: #b4befe
--control-primary-icon-hover: #b4befe
--control-primary-background-active: #1e1e2e
--control-primary-border-active: #cba6f7
--control-primary-text-active: #cba6f7
--control-primary-icon-active: #cba6f7
--button-filled-brand-background: #1e1e2e
--button-filled-brand-background-hover: #1e1e2e
--button-filled-brand-background-active: #1e1e2e
--button-filled-brand-text: #89b4fa
--control-critical-primary-background-default: #1e1e2e
--control-critical-primary-border-default: #f38ba8
--control-critical-primary-text-default: #f38ba8
--control-critical-primary-icon-default: #f38ba8
--control-critical-primary-background-hover: #1e1e2e
--control-critical-primary-border-hover: #b4befe
--control-critical-primary-text-hover: #b4befe
--control-critical-primary-icon-hover: #b4befe
--control-critical-primary-background-active: #1e1e2e
--control-critical-primary-border-active: #cba6f7
--control-critical-primary-text-active: #cba6f7
--control-critical-primary-icon-active: #cba6f7
--control-critical-secondary-background-default: #1e1e2e
--control-critical-secondary-border-default: #f38ba8
--control-critical-secondary-text-default: #f38ba8
--control-critical-secondary-icon-default: #f38ba8
--control-critical-secondary-background-hover: #1e1e2e
--control-critical-secondary-border-hover: #b4befe
--control-critical-secondary-text-hover: #b4befe
--control-critical-secondary-icon-hover: #b4befe
--control-critical-secondary-background-active: #1e1e2e
--control-critical-secondary-border-active: #cba6f7
--control-critical-secondary-text-active: #cba6f7
--control-critical-secondary-icon-active: #cba6f7
--interactive-background-default: #00000000
--interactive-background-hover: #3132448c
--interactive-background-active: #45475aa6
--interactive-background-selected: #45475aa6
--input-border-default: #45475a
--input-border-hover: #89b4fa
--input-border-active: #89b4fa
--checkbox-background-default: #181825
--checkbox-background-hover: #181825
--checkbox-background-active: #181825
--checkbox-border-default: #45475a
--checkbox-border-hover: #89b4fa
--checkbox-border-active: #cba6f7
--checkbox-background-selected-default: #89b4fa
--checkbox-background-selected-hover: #b4befe
--checkbox-border-selected-default: #89b4fa
--checkbox-border-selected-hover: #b4befe
--radio-background-default: #181825
--radio-background-hover: #181825
--radio-background-active: #181825
--radio-border-default: #45475a
--radio-border-hover: #89b4fa
--radio-border-active: #cba6f7
--radio-background-selected-default: #89b4fa
--radio-background-selected-hover: #b4befe
--radio-border-selected-default: #89b4fa
--radio-border-selected-hover: #b4befe
--switch-background-default: #45475a
--switch-background-hover: #45475a
--switch-background-active: #45475a
--switch-border-default: #45475a
--switch-border-hover: #89b4fa
--switch-background-selected-default: #89b4fa
--switch-background-selected-hover: #b4befe
--switch-border-selected-default: #89b4fa
--switch-border-selected-hover: #b4befe
--scrollbar-auto-thumb: #45475a
--scrollbar-thin-thumb: #45475a
--scrollbar-auto-scrollbar-color-thumb: #45475a
--scrollbar-auto-track: #00000000
--scrollbar-thin-track: #00000000
--scrollbar-auto-scrollbar-color-track: #00000000
";

   #[test]
   fn defaults_match_the_old_mochacord_theme() {
      let wanted = extra_tokens(OLD_THEME);
      assert_eq!(wanted.len(), 102, "the old theme has 102 token lines");
      let css = theme_css_with(&mocha(), Some(&States::mocha()), "");
      for (name, colour) in wanted {
         assert!(css.contains(&format!("--{name}: {colour};")), "--{name} is not {colour}");
      }
   }

   #[test]
   fn shipped_theme_file_is_dark_and_complete() {
      // themes/MochaCord.theme.css is the file the Themes tab loads. It must
      // pin dark mode and name every token theme_css_with sets, or an unnamed
      // token keeps Discord's own colour, white on a light Discord.
      const THEME: &str = include_str!("../../../themes/MochaCord.theme.css");
      assert!(THEME.contains("@mode dark"), "the theme file does not pin dark mode");
      assert!(!THEME.contains("radius-scale"), "the theme file reshapes corners");
      let palette = mocha();
      let states = States::mocha();
      let mut expected: Vec<(String, String)> = [
         ("bg-tertiary", &palette.bg_tertiary),
         ("bg-secondary", &palette.bg_secondary),
         ("bg-primary", &palette.bg_primary),
         ("bg-elevated", &palette.bg_elevated),
         ("accent-color", &palette.accent),
         ("text-normal", &palette.text),
         ("text-muted", &palette.text_muted),
         ("ui-border-color", &palette.border),
      ]
      .into_iter()
      .map(|(name, colour)| (name.to_owned(), colour_or(colour, "#000000")))
      .collect();
      expected.extend(state_tokens(&palette, &states));
      expected.extend(mana::tokens(&palette, Some(&states)));
      for (name, colour) in &expected {
         let line = format!("--{name}: {colour};");
         assert!(THEME.contains(&line), "{line} is missing from the theme file");
         assert!(
            !matches!(colour.as_str(), "#fff" | "#ffffff" | "#ffffffff"),
            "{name} is white"
         );
      }
      for (name, colour) in extra_tokens(THEME) {
         assert!(
            expected.iter().any(|(n, c)| n == &name && c == &colour),
            "--{name}: {colour} in the theme file is not a MochaCord colour"
         );
      }
   }

   #[test]
   fn state_and_surface_tokens_do_not_overlap() {
      let palette = mocha();
      let states = States::mocha();
      let state: Vec<String> = state_tokens(&palette, &states)
         .into_iter()
         .map(|(name, _)| name)
         .collect();
      for (name, _) in mana::tokens(&palette, Some(&states)) {
         assert!(!state.contains(&name), "{name} is set twice");
      }
   }

   #[test]
   fn corner_scale_only_when_not_one() {
      let mut palette = mocha();
      assert!(!theme_css(&palette).contains("radius-scale"));
      palette.radius_scale = 1.0005;
      assert!(!theme_css(&palette).contains("radius-scale"));
      palette.radius_scale = 1.25;
      assert!(theme_css(&palette).contains("--radius-scale: 1.25;"));
   }

   #[test]
   fn bad_values_fall_back() {
      let mut palette = mocha();
      palette.accent = "not a colour".into();
      palette.radius_scale = f64::NAN;
      let css = theme_css(&palette);
      assert!(css.contains("--accent-color: #89b4fa;"));
      assert!(!css.contains("radius-scale"));
      palette.radius_scale = 99.0;
      assert!(theme_css(&palette).contains("--radius-scale: 3;"));
      palette.accent = String::new();
      assert!(theme_css(&palette).contains("--accent-color: #89b4fa;"));
   }

   fn token<'a>(tokens: &'a [(String, String)], name: &str) -> &'a str {
      tokens.iter().find(|(n, _)| n == name).map(|(_, c)| c.as_str()).unwrap_or("missing")
   }

   #[test]
   fn states_keep_one_fill_and_no_white() {
      let tokens = state_tokens(&mocha(), &States::mocha());
      for state in ["default", "hover", "active"] {
         assert_eq!(token(&tokens, &format!("control-secondary-background-{state}")), "#1e1e2e");
         assert_eq!(token(&tokens, &format!("control-primary-background-{state}")), "#1e1e2e");
      }
      assert_eq!(token(&tokens, "control-secondary-border-hover"), "#89b4fa");
      assert_eq!(token(&tokens, "control-secondary-border-active"), "#cba6f7");
      assert_eq!(token(&tokens, "control-primary-text-default"), "#89b4fa");
      assert_eq!(token(&tokens, "interactive-background-hover"), "#3132448c");
      assert_eq!(token(&tokens, "scrollbar-auto-track"), "#00000000");
      for (name, colour) in &tokens {
         assert!(!matches!(colour.as_str(), "#fff" | "#ffffff" | "#ffffffff"), "{name} is white");
      }
   }

   #[test]
   fn solid_buttons_fill_with_the_accent() {
      let states = States { solid_buttons: true, ..States::mocha() };
      let tokens = state_tokens(&mocha(), &states);
      assert_eq!(token(&tokens, "control-primary-background-default"), "#89b4fa");
      assert_eq!(token(&tokens, "control-primary-text-default"), "#181825");
      assert_eq!(token(&tokens, "control-secondary-background-hover"), "#1e1e2e");
   }

   #[test]
   fn bad_state_colours_fall_back() {
      let states = States { control: "white".into(), row_hover: String::new(), ..States::mocha() };
      let tokens = state_tokens(&mocha(), &states);
      assert_eq!(token(&tokens, "control-secondary-background-default"), "#1e1e2e");
      assert_eq!(token(&tokens, "interactive-background-hover"), "#3132448c");
   }

   #[test]
   fn extra_lines_win_and_junk_is_skipped() {
      let extra = "--text-link: #F5C2E7\nnonsense\n--bad name: #fff; --x: red; --mention-background: #89b4fa33";
      assert_eq!(extra_tokens(extra), vec![
         ("text-link".to_owned(), "#f5c2e7".to_owned()),
         ("mention-background".to_owned(), "#89b4fa33".to_owned()),
      ]);
      let css = theme_css_with(&mocha(), Some(&States::mocha()), extra);
      assert!(css.ends_with(" --text-link: #f5c2e7; --mention-background: #89b4fa33; }"));
      assert!(css.contains("--control-secondary-background-hover: #1e1e2e;"));
   }
}
