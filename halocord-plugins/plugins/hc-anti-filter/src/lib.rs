mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::{
   messages_handler::Verdict,
   ui_handler,
};
use logic::Mode;
use sunbird::plugin::{
   commands::{
      Argument,
      Command,
      Outcome,
      Parameter,
      ParameterKind,
      Value,
      declare,
   },
   host::now,
   log::{
      Level,
      write,
   },
   messages::{
      SendHook,
      hook_send,
   },
   settings::{
      self,
      Value as SettingValue,
   },
   types::{
      Icon,
      Place,
   },
   ui::{
      Button,
      ButtonStyle,
      Component,
      Mounted,
      Node,
      mount,
      toast,
   },
};
use sunbird_sdk::Slot;

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Location {
   #[choice(value = "chatbar", label = "Beside the message box")]
   ChatBar,
   #[choice(value = "headerbar", label = "In the title bar")]
   HeaderBar,
   #[choice(value = "channeltoolbar", label = "In the channel header")]
   ChannelToolbar,
   #[choice(value = "disabled", label = "Nowhere")]
   Disabled,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Style {
   #[choice(value = "zerowidth", label = "Zero-Width")]
   ZeroWidth,
   #[choice(value = "light", label = "Light (math letters)")]
   Light,
   #[choice(value = "middle", label = "Middle (lookalike letters)")]
   Middle,
   #[choice(value = "extended", label = "Extended (lookalikes plus marks)")]
   Extended,
   #[choice(value = "tryhard", label = "Tryhard (random invisible marks)")]
   Tryhard,
   #[choice(value = "finalboss", label = "Final Boss (invisible between every letter)")]
   FinalBoss,
   #[choice(value = "fraktur", label = "Fraktur (gothic)")]
   Fraktur,
   #[choice(value = "squared", label = "Squared")]
   Squared,
   #[choice(value = "circled", label = "Circled")]
   Circled,
   #[choice(value = "boldItalic", label = "Bold italic")]
   BoldItalic,
   #[choice(value = "custom1", label = "Custom style 1")]
   Custom1,
   #[choice(value = "custom2", label = "Custom style 2")]
   Custom2,
   #[choice(value = "custom3", label = "Custom style 3")]
   Custom3,
   #[choice(value = "fullWidth", label = "Full width")]
   FullWidth,
   #[choice(value = "strikethrough", label = "Strikethrough")]
   Strikethrough,
   #[choice(value = "invisibleSeparator", label = "Invisible separator")]
   InvisibleSeparator,
   #[choice(value = "undetected", label = "Undetected")]
   Undetected,
}

impl Style {
   fn mode(self) -> Mode {
      match self {
         Style::ZeroWidth => Mode::ZeroWidth,
         Style::Light => Mode::Light,
         Style::Middle => Mode::Middle,
         Style::Extended => Mode::Extended,
         Style::Tryhard => Mode::Tryhard,
         Style::FinalBoss => Mode::FinalBoss,
         Style::Fraktur => Mode::Fraktur,
         Style::Squared => Mode::Squared,
         Style::Circled => Mode::Circled,
         Style::BoldItalic => Mode::BoldItalic,
         Style::Custom1 => Mode::Custom1,
         Style::Custom2 => Mode::Custom2,
         Style::Custom3 => Mode::Custom3,
         Style::FullWidth => Mode::FullWidth,
         Style::Strikethrough => Mode::Strikethrough,
         Style::InvisibleSeparator => Mode::InvisibleSeparator,
         Style::Undetected => Mode::Undetected,
      }
   }

   fn label(self) -> &'static str {
      match self {
         Style::ZeroWidth => "Zero-Width",
         Style::Light => "Light",
         Style::Middle => "Middle",
         Style::Extended => "Extended",
         Style::Tryhard => "Tryhard",
         Style::FinalBoss => "Final Boss",
         Style::Fraktur => "Fraktur",
         Style::Squared => "Squared",
         Style::Circled => "Circled",
         Style::BoldItalic => "Bold Italic",
         Style::Custom1 => "Custom Style 1",
         Style::Custom2 => "Custom Style 2",
         Style::Custom3 => "Custom Style 3",
         Style::FullWidth => "Full Width",
         Style::Strikethrough => "Strikethrough",
         Style::InvisibleSeparator => "Invisible Separator",
         Style::Undetected => "Undetected",
      }
   }
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "location",
      title = "Where the button goes",
      description = "Beside the message box, in the title bar, in the channel header, or nowhere",
      default = Location::ChatBar
   )]
   location:   Location,
   #[setting(
      key = "isEnabled",
      title = "Rewrite my messages",
      description = "Send messages in lookalike letters so filters miss the words. The button turns this off and on",
      default = false
   )]
   is_enabled: bool,
   #[setting(
      key = "mode",
      title = "Style",
      description = "Lookalike letters, or invisible marks hidden in the words. Links, emoji and mentions stay as typed",
      default = Style::ZeroWidth
   )]
   mode:       Style,
}

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {
   Button,
   Send,
   Command,
}

const ICON_OFF: &str = concat!(
   r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor">"#,
   r#"<path d="M12 2C6.48 2 2 6.48 2 12s4.48 10 10 10 10-4.48 10-10S17.52 2 12 2zm0 18c-4.42 0-8-3.58-8-8s3.58-8 8-8 8 3.58 8 8-3.58 8-8 8z"/></svg>"#
);
const ICON_ON: &str = concat!(
   r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor">"#,
   r#"<path d="M12 2C6.48 2 2 6.48 2 12s4.48 10 10 10 10-4.48 10-10S17.52 2 12 2zm-2 15l-5-5 1.41-1.41L10 14.17l7.59-7.59L19 8l-9 9z"/></svg>"#
);

#[derive(Default)]
struct State {
   _send:    Option<SendHook>,
   _command: Option<Command>,
   button:   Option<(Node, Mounted)>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn look(on: bool, style: Style) -> Component {
   let label = if on {
      format!("AntiFilter: ON ({})", style.label())
   } else {
      "AntiFilter: OFF".to_owned()
   };
   Component::Button(Button {
      label,
      icon: Some(if matches!(Options::load().location, Location::HeaderBar | Location::ChannelToolbar) {
         // The header bar draws only Discord's own icons.
         Icon::Mana("Filter".to_owned())
      } else {
         Icon::Svg(if on { ICON_ON } else { ICON_OFF }.to_owned())
      }),
      style: ButtonStyle::Icon,
      active: on,
      disabled: false,
   })
}

/// The title bar is where HaloCord put header buttons. A Sunbird without that row has the channel
/// header.
fn attach(slot: Slot, title_bar: bool, node: &Node) -> Result<Mounted, sunbird::plugin::ui::UiError> {
   if title_bar && let Ok(mounted) = mount("title-bar", node) {
      return Ok(mounted);
   }
   mount(slot.name(), node)
}

fn sync_button(location: Location, on: bool, style: Style) {
   STATE.with_borrow_mut(|state| {
      state.button = None;
      let slot = match location {
         Location::ChatBar => Slot::ComposerActions,
         Location::HeaderBar | Location::ChannelToolbar => Slot::HeaderActions,
         Location::Disabled => return,
      };
      let made = Node::create(Hook::Button.into(), &look(on, style))
         .map_err(|err| err.name().to_owned())
         .and_then(|node| attach(slot, matches!(location, Location::HeaderBar), &node).map(|mounted| (node, mounted)).map_err(|err| err.name().to_owned()));
      match made {
         Ok(button) => state.button = Some(button),
         Err(err) => write(Level::Info, &format!("hc-anti-filter: no button: {err}")),
      }
   });
}

fn refresh_button(on: bool, style: Style) {
   STATE.with_borrow(|state| {
      if let Some((node, _)) = &state.button {
         let _ = node.update(&look(on, style));
      }
   });
}

struct AntiFilter;

#[sunbird_sdk::plugin(
   tags: Hook,
   settings: Options,
   grants: [messages],
   description: "Sends your words in lookalike letters or with hidden invisible marks",
   version: "0.1.4",
   author: "HaloCord (from TestCord's AntiFilter)",
)]
impl Plugin for AntiFilter {
   async fn init() -> Result<(), String> {
      let options = Options::load();
      let parameters = [Parameter {
         name: "message".to_owned(),
         description: "The words to rewrite, shown back to only you".to_owned(),
         kind: ParameterKind::Text,
         required: true,
      }];
      let command = declare(Hook::Command.into(), "antifilter", "Rewrite words with invisible marks", None, &parameters)
         .inspect_err(|err| write(Level::Info, &format!("hc-anti-filter: no /antifilter: {err:?}")))
         .ok();
      STATE.with_borrow_mut(|state| {
         state._send = Some(hook_send(Hook::Send.into()));
         state._command = command;
      });
      sync_button(options.location, options.is_enabled, options.mode);
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      match key {
         OptionsKey::Location => sync_button(options.location, options.is_enabled, options.mode),
         OptionsKey::IsEnabled => refresh_button(options.is_enabled, options.mode),
         OptionsKey::Mode => refresh_button(options.is_enabled, options.mode),
      }
   }

   async fn ui_event(tag: Hook, event: ui_handler::Event, _place: Place) {
      if !matches!((tag, event), (Hook::Button, ui_handler::Event::Press)) {
         return;
      }
      let options = Options::load();
      let on = !options.is_enabled;
      if settings::set("isEnabled", &SettingValue::Switch(on)) {
         refresh_button(on, options.mode);
         toast(if on { "AntiFilter ON" } else { "AntiFilter OFF" });
      }
   }

   fn send(_tag: Hook, text: String, _place: Place) -> Verdict {
      let options = Options::load();
      if !options.is_enabled || text.is_empty() {
         return Verdict::Keep;
      }
      let changed = logic::transform(&text, options.mode.mode(), now() ^ 0x5EED);
      if changed == text {
         Verdict::Keep
      } else {
         Verdict::Replace(changed)
      }
   }

   async fn command_with(_tag: Hook, arguments: Vec<Argument>, _place: Place) -> Outcome {
      let text = arguments
         .iter()
         .find(|argument| argument.name == "message")
         .and_then(|argument| match &argument.value {
            Value::Text(text) => Some(text.clone()),
            _ => None,
         })
         .unwrap_or_default();
      Outcome::Reply(logic::transform(&text, Mode::ZeroWidth, now() ^ 0x5EED))
   }
}
