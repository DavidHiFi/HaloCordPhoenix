mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::{
   messages_handler::Verdict,
   ui_handler,
};
use sunbird::plugin::{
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

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "location",
      title = "Where the button goes",
      description = "Beside the message box, in the title bar, in the channel header, or nowhere",
      default = Location::ChatBar
   )]
   location:    Location,
   #[setting(
      key = "isEnabled",
      title = "Tidy my messages",
      description = "Fix typos and add a face or emoji as messages go out. The button turns this off and on",
      default = false
   )]
   is_enabled:  bool,
   #[setting(
      key = "useKaomoji",
      title = "Add a face",
      description = "Add a kaomoji like (◕‿◕) at the end, matching the mood of the message",
      default = false
   )]
   use_kaomoji: bool,
   #[setting(
      key = "useEmoji",
      title = "Add an emoji",
      description = "Add an emoji at the end, matching the mood of the message",
      default = false
   )]
   use_emoji:   bool,
   #[setting(
      key = "autocorrect",
      title = "Fix typos and capitals",
      description = "Fix common misspellings, capitalise the first letter, and end with a full stop",
      default = false
   )]
   autocorrect: bool,
}

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {
   Button,
   Send,
}

const ICON: &str = concat!(
   r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">"#,
   r#"<path d="M12 2a10 10 0 1 0 10 10 4 4 0 0 1-5-5 4 4 0 0 1-5-5"/><path d="M8.5 8.5v.01"/><path d="M16 15.5v.01"/><path d="M12 12v.01"/><path d="M11 17v.01"/><path d="M7 14v.01"/></svg>"#
);

#[derive(Default)]
struct State {
   _send:   Option<SendHook>,
   button:  Option<(Node, Mounted)>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn look(on: bool) -> Component {
   Component::Button(Button {
      label:    if on { "Writing tidy-up (on)".to_owned() } else { "Writing tidy-up (off)".to_owned() },
      icon:     Some(if matches!(Options::load().location, Location::HeaderBar | Location::ChannelToolbar) {
         // The header bar draws only Discord's own icons.
         Icon::Mana("MagicWand".to_owned())
      } else {
         Icon::Svg(ICON.to_owned())
      }),
      style:    ButtonStyle::Icon,
      active:   on,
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

fn sync_button(location: Location, on: bool) {
   STATE.with_borrow_mut(|state| {
      state.button = None;
      let slot = match location {
         Location::ChatBar => Slot::ComposerActions,
         Location::HeaderBar | Location::ChannelToolbar => Slot::HeaderActions,
         Location::Disabled => return,
      };
      let made = Node::create(Hook::Button.into(), &look(on))
         .map_err(|err| err.name().to_owned())
         .and_then(|node| attach(slot, matches!(location, Location::HeaderBar), &node).map(|mounted| (node, mounted)).map_err(|err| err.name().to_owned()));
      match made {
         Ok(button) => state.button = Some(button),
         Err(err) => write(Level::Info, &format!("hc-chatgpt-writing: no button: {err}")),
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

struct ChatGptWriting;

#[sunbird_sdk::plugin(
   tags: Hook,
   settings: Options,
   grants: [messages],
   description: "Tidy outgoing messages: typos, capitals, and a face or emoji to match the mood",
   version: "0.1.2",
   author: "HaloCord (from TestCord's ChatGPTWriting)",
)]
impl Plugin for ChatGptWriting {
   async fn init() -> Result<(), String> {
      let options = Options::load();
      STATE.with_borrow_mut(|state| state._send = Some(hook_send(Hook::Send.into())));
      sync_button(options.location, options.is_enabled);
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      match key {
         OptionsKey::Location => sync_button(options.location, options.is_enabled),
         OptionsKey::IsEnabled => refresh_button(options.is_enabled),
         _ => {},
      }
   }

   async fn ui_event(tag: Hook, event: ui_handler::Event, _place: Place) {
      if !matches!((tag, event), (Hook::Button, ui_handler::Event::Press)) {
         return;
      }
      let on = !Options::load().is_enabled;
      if settings::set("isEnabled", &SettingValue::Switch(on)) {
         refresh_button(on);
         toast(if on { "Writing tidy-up on" } else { "Writing tidy-up off" });
      }
   }

   fn send(_tag: Hook, text: String, place: Place) -> Verdict {
      let options = Options::load();
      if !options.is_enabled {
         return Verdict::Keep;
      }
      let seed = now() ^ place.channel.unwrap_or_default() << 9;
      match logic::enhance(&text, options.use_kaomoji, options.use_emoji, options.autocorrect, seed) {
         Some(changed) if changed != text => Verdict::Replace(changed),
         _ => Verdict::Keep,
      }
   }
}
