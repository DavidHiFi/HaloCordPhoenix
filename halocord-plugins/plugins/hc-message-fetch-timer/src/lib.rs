mod logic;

use std::{
   cell::RefCell,
   collections::HashMap,
};

use exports::sunbird::plugin::{
   discord_write_handler::RequestVerdict,
   ui_handler::Event,
};
use sunbird::plugin::{
   discord::{
      Interceptor,
      Method,
      Request,
      Route,
   },
   discord_write::{
      intercept_requests,
      intercept_responses,
   },
   entities::Body,
   host::now,
   log::{
      Level,
      write,
   },
   types::{
      Icon,
      Place,
   },
   ui::{
      Button,
      ButtonStyle,
      Component,
      Decorator,
      Glyph,
      GlyphArt,
      Mounted,
      Node,
      Piece,
      Rendered,
      current_place,
      decorate,
      mount,
      toast,
   },
};
use sunbird_sdk::{
   Decoration,
   Slot,
};

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Location {
   #[choice(value = "chatbar", label = "Chat bar")]
   ChatBar,
   #[choice(value = "headerbar", label = "Header bar")]
   HeaderBar,
   #[choice(value = "channeltoolbar", label = "Channel toolbar")]
   ChannelToolbar,
   #[choice(value = "channelname", label = "Beside the channel's name")]
   ChannelName,
   #[choice(value = "disabled", label = "Disabled")]
   Disabled,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(key = "location", title = "Where", description = "Where to show the time", default = Location::ChatBar)]
   location:   Location,
   #[setting(key = "showIcon", title = "Show fetch time icon", description = "Show the fetch time for channels that have one", default = true)]
   show_icon:  bool,
   #[setting(key = "showMs", title = "Show milliseconds", description = "Show milliseconds in timing", default = true)]
   show_ms:    bool,
   #[setting(key = "iconColor", title = "Icon colour", description = "Hex colour of the time beside a channel's name, like #a6e3a1", default = "#a6e3a1")]
   icon_color: String,
}

const GREEN: u32 = 0xFF00_D166;
const CLOCK: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill-rule="evenodd" d="M12 2a10 10 0 1 0 0 20a10 10 0 1 0 0-20zm-1 5h2v5.4l3.6 2.1l-1 1.7L11 13.6z"/></svg>"#;

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {
   Button,
   Row,
   Sent,
   Back,
}

#[derive(Default)]
struct State {
   /// When each channel's messages request went out.
   started: HashMap<u64, u64>,
   /// How long each channel's first load took in ms, and when it finished.
   timed:   HashMap<u64, (u64, u64)>,
   channel: Option<u64>,
   button:  Option<(Node, Mounted)>,
}

const KEEP: usize = 100;

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
   static ROW: RefCell<Option<Decorator>> = const { RefCell::new(None) };
   static HOOKS: RefCell<Vec<Interceptor>> = const { RefCell::new(Vec::new()) };
}

fn messages() -> Route {
   Route {
      method:   Some(Method::Get),
      endpoint: sunbird_sdk::Api::Messages.into(),
   }
}

fn redraw(id: Option<u64>) {
   ROW.with_borrow(|row| {
      if let Some(row) = row {
         row.invalidate(id);
      }
   });
}

/// Shows the open channel's time on the button, or takes the button away when there is none.
fn show(options: &Options) {
   let slot = match options.location {
      Location::ChatBar => Some(Slot::ComposerActions),
      Location::HeaderBar | Location::ChannelToolbar => Some(Slot::HeaderActions),
      Location::ChannelName | Location::Disabled => None,
   };
   STATE.with_borrow_mut(|state| {
      let text = state
         .channel
         .and_then(|channel| state.timed.get(&channel))
         .and_then(|(took, _)| logic::took(*took, options.show_ms))
         .filter(|_| options.show_icon);
      let (Some(slot), Some(label)) = (slot, text) else {
         state.button = None;
         return;
      };
      let button = Component::Button(Button {
         label,
         icon: Some(Icon::Mana("Clock".to_owned())),
         style: ButtonStyle::Ghost,
         active: false,
         disabled: false,
      });
      if let Some((node, _)) = &state.button {
         let _ = node.update(&button);
         return;
      }
      let made = Node::create(Hook::Button.into(), &button).and_then(|node| {
         let mounted = mount(slot.name(), &node)?;
         Ok((node, mounted))
      });
      match made {
         Ok(made) => state.button = Some(made),
         Err(err) => write(Level::Warn, &format!("hc-message-fetch-timer: no button: {}", err.name())),
      }
   });
}

/// Draws beside the channel names only while the setting asks for it.
fn place(options: &Options) {
   ROW.set(None);
   if options.location == Location::ChannelName {
      match decorate(Hook::Row.into(), Decoration::ChannelEnd.name(), 0) {
         Ok(row) => ROW.set(Some(row)),
         Err(err) => write(Level::Warn, &format!("hc-message-fetch-timer: {}", err.name())),
      }
   }
   STATE.with_borrow_mut(|state| state.button = None);
   show(options);
}

struct MessageFetchTimer;

#[sunbird_sdk::plugin(
   settings: Options,
   tags: Hook,
   grants: [discord_write],
   description: "Shows how long a channel's messages took to load, in the chat bar, the header or beside the channel's name. Only watches; it never changes or sends a request",
   version: "0.2.1",
   author: "DavidHiFi",
)]
impl Plugin for MessageFetchTimer {
   async fn init() -> Result<(), String> {
      HOOKS.set(vec![
         intercept_requests(Hook::Sent.into(), &messages()),
         intercept_responses(Hook::Back.into(), &messages()),
      ]);
      STATE.with_borrow_mut(|state| state.channel = current_place().channel);
      place(&Options::load());
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      if matches!(key, OptionsKey::Location) {
         place(&settings);
      } else {
         show(&settings);
         redraw(None);
      }
   }

   async fn place_changed(place: Place) {
      STATE.with_borrow_mut(|state| state.channel = place.channel);
      show(&Options::load());
   }

   async fn ui_event(_tag: Hook, event: Event, _place: Place) {
      let timed = STATE.with_borrow(|state| state.channel.and_then(|channel| state.timed.get(&channel).copied()));
      if let (Event::Press, Some((took, at))) = (event, timed) {
         toast(&format!("Messages loaded in {took}ms ({})", logic::ago(now().saturating_sub(at))));
      }
   }

   fn discord_request(_tag: Hook, request: Request, _body: &Body) -> RequestVerdict {
      if let Some(channel) = request.channel {
         STATE.with_borrow_mut(|state| {
            if !state.timed.contains_key(&channel) {
               state.started.entry(channel).or_insert_with(now);
            }
         });
      }
      RequestVerdict::Keep
   }

   async fn discord_rewrite_response(
      _tag: Hook,
      request: Request,
      status: u16,
      _body: &Body,
   ) -> Option<sunbird::plugin::discord::Response> {
      let channel = request.channel?;
      let at = now();
      STATE.with_borrow_mut(|state| {
         let started = state.started.remove(&channel)?;
         if (200..300).contains(&status) {
            if state.timed.len() >= KEEP {
               let oldest = state.timed.iter().min_by_key(|(_, (_, at))| *at).map(|(id, _)| *id);
               oldest.and_then(|id| state.timed.remove(&id));
            }
            state.timed.insert(channel, (at.saturating_sub(started), at));
         }
         Some(())
      })?;
      redraw(Some(channel));
      if STATE.with_borrow(|state| state.channel == Some(channel)) {
         show(&Options::load());
      }
      None
   }

   fn render(_tag: Hook, id: u64) -> Option<Rendered> {
      let options = Options::load();
      if !options.show_icon {
         return None;
      }
      let (took, _) = STATE.with_borrow(|state| state.timed.get(&id).copied())?;
      Some(Rendered {
         pieces: vec![Piece {
            text:  logic::took(took, options.show_ms)?,
            color: Some(logic::color(&options.icon_color).unwrap_or(GREEN)),
            icons: vec![Glyph {
               art:   GlyphArt::Svg(CLOCK.to_owned()),
               color: None,
               uri:   None,
            }],
         }],
         tint:   None,
      })
   }
}
