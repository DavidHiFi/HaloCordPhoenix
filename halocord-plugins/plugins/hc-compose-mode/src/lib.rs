//! Compose Mode (TestCord's ComposeMode): while it is on, Enter in the message box
//! starts a new line and Ctrl+Enter (Command+Enter on macOS) sends, held through
//! Sunbird's `ctrl-enter-send` switch. The original also had a message-box right-click
//! toggle; Sunbird menus have no such spot, so the button and the setting are the way.

mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler;
use logic::Spot;
use sunbird::plugin::{
   log::{
      Level,
      write,
   },
   settings::{
      self,
      Value as SettingValue,
   },
   tweaks::{
      Held,
      take,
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
      UiError,
      mount,
      toast,
   },
};
use sunbird_sdk::Slot;

/// Sunbird's switch name, as `sunbird_sdk::Tweak::CtrlEnterSend` spells it.
const TWEAK: &str = "ctrl-enter-send";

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

impl Location {
   fn name(self) -> &'static str {
      match self {
         Location::ChatBar => "chatbar",
         Location::HeaderBar => "headerbar",
         Location::ChannelToolbar => "channeltoolbar",
         Location::Disabled => "disabled",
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
      key = "showIcon",
      title = "Show the button beside the message box",
      description = "Only for the message box spot. The title bar and channel header buttons always show",
      default = false
   )]
   show_icon:  bool,
   #[setting(
      key = "isEnabled",
      title = "Compose mode",
      description = "Enter starts a new line and Ctrl+Enter sends. The button turns this off and on",
      default = true
   )]
   is_enabled: bool,
}

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {
   Button,
}

const ICON: &str = concat!(
   r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor">"#,
   r#"<path d="M3 5h18v14H3zM7 8v8M12 8v8M17 8v8M7 16h5"/></svg>"#
);
const ICON_OFF: &str = concat!(
   r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="currentColor">"#,
   r#"<path d="M3 5h18v14H3zM7 8v8M12 8v8M17 8v8M7 16h5M4 4l16 16" stroke="currentColor" stroke-width="2"/></svg>"#
);

#[derive(Default)]
struct State {
   held:   Option<Held>,
   button: Option<(Node, Mounted)>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn look(on: bool) -> Component {
   Component::Button(Button {
      label:    if on { "Compose Mode (on)".to_owned() } else { "Compose Mode (off)".to_owned() },
      icon:     Some(if matches!(Options::load().location, Location::HeaderBar | Location::ChannelToolbar) {
         // The header bar draws only Discord's own icons.
         Icon::Mana("Pencil".to_owned())
      } else {
         Icon::Svg(if on { ICON } else { ICON_OFF }.to_owned())
      }),
      style:    ButtonStyle::Icon,
      active:   on,
      disabled: false,
   })
}

fn hold(on: bool) {
   STATE.with_borrow_mut(|state| {
      state.held = None;
      if !on {
         return;
      }
      match take(TWEAK) {
         Ok(held) => state.held = Some(held),
         Err(err) => {
            let why = match err {
               UiError::NotFoundInThisBuild => "needs the newer HaloCord build".to_owned(),
               UiError::NotOnThisPlatform => "does not work on this device".to_owned(),
               _ => format!("HaloCord refused it ({})", err.name()),
            };
            write(Level::Warn, &format!("hc-compose-mode: Enter still sends: {why}"));
         },
      }
   });
}

/// The title bar is where HaloCord put header buttons. A Sunbird without that row has the channel
/// header.
fn attach(slot: Slot, title_bar: bool, node: &Node) -> Result<Mounted, sunbird::plugin::ui::UiError> {
   if title_bar && let Ok(mounted) = mount("title-bar", node) {
      return Ok(mounted);
   }
   mount(slot.name(), node)
}

fn sync_button(options: &Options) {
   STATE.with_borrow_mut(|state| {
      state.button = None;
      let slot = match logic::spot(options.location.name(), options.show_icon) {
         Spot::Composer => Slot::ComposerActions,
         Spot::Header => Slot::HeaderActions,
         Spot::Hidden => return,
      };
      let made = Node::create(Hook::Button.into(), &look(options.is_enabled))
         .map_err(|err| err.name().to_owned())
         .and_then(|node| attach(slot, matches!(options.location, Location::HeaderBar), &node).map(|mounted| (node, mounted)).map_err(|err| err.name().to_owned()));
      match made {
         Ok(button) => state.button = Some(button),
         Err(err) => write(Level::Info, &format!("hc-compose-mode: no button: {err}")),
      }
   });
}

fn refresh_button(on: bool) {
   STATE.with_borrow(|state| {
      if let Some((node, _)) = &state.button {
         let _ = node.update(&look(on));
      }
   });
}

struct ComposeMode;

#[sunbird_sdk::plugin(
   tags: Hook,
   settings: Options,
   grants: [],
   description: "Enter starts a new line instead of sending; Ctrl+Enter sends",
   version: "0.1.2",
   author: "HaloCord (from TestCord's ComposeMode)",
)]
impl Plugin for ComposeMode {
   async fn init() -> Result<(), String> {
      let options = Options::load();
      hold(options.is_enabled);
      sync_button(&options);
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      match key {
         OptionsKey::IsEnabled => {
            hold(options.is_enabled);
            refresh_button(options.is_enabled);
         },
         OptionsKey::Location | OptionsKey::ShowIcon => sync_button(&options),
      }
   }

   async fn ui_event(tag: Hook, event: ui_handler::Event, _place: Place) {
      if !matches!((tag, event), (Hook::Button, ui_handler::Event::Press)) {
         return;
      }
      let on = !Options::load().is_enabled;
      if settings::set("isEnabled", &SettingValue::Switch(on)) {
         hold(on);
         refresh_button(on);
         toast(if on {
            "Compose Mode on. Enter starts a new line, Ctrl+Enter sends"
         } else {
            "Compose Mode off. Enter sends again"
         });
      }
   }
}
