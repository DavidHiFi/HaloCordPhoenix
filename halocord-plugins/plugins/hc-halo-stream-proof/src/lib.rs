//! StreamProof: keeps Halo's stream preview, the still people see before they watch, from being
//! uploaded, and puts HaloCord's privacy toggle in the title bar or account panel.
//!
//! - Phoenix sends the preview with `POST /streams/{key}/preview`; while "Hide your stream's
//!   preview" is on, that request is dropped before it leaves.
//! - The shield holds Sunbird's `streamer-mode` switch, so Discord's own Streamer Mode (hidden
//!   invites, personal details, sounds and notifications) is on while it is pressed. Pressed again,
//!   Streamer Mode goes back off unless something else still holds it or it was changed by hand
//!   since. A Sunbird without that switch answers `not-found-in-this-build`, and the shield says it
//!   needs the newer build instead of failing.
//! - While the shield is on and "Black out your stream" is on, it also holds Sunbird's
//!   `hide-from-capture` switch, so Discord's windows show black in screen shares, recordings and
//!   screenshots (the original's Native Content Protection). An older Sunbird without that switch
//!   only logs it once.

mod logic;

use std::cell::{
   Cell,
   RefCell,
};

use exports::sunbird::plugin::{
   discord_write_handler::RequestVerdict,
   ui_handler::Event as UiEvent,
};
use logic::{Placement, Press};
use sunbird::plugin::{
   discord::{
      Endpoint,
      Interceptor,
      Method,
      Pattern,
      Request,
      Route,
   },
   discord_write::intercept_requests,
   entities::Body,
   log::{
      Level,
      write,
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

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "hidePreview",
      title = "Hide your stream's preview",
      description = "No still of your stream is uploaded, so people see no preview before they \
                     watch. Wins over StreamEnhancer's custom preview. A still already uploaded \
                     stays until the stream ends",
      default = false
   )]
   hide_preview:  bool,
   #[setting(
      key = "headerShield",
      title = "Shield in the title bar",
      description = "A shield button in the title bar that turns Discord's Streamer Mode on, and \
                     back off on a second press. Needs a HaloCord with the Streamer Mode switch for \
                     plugins",
      default = true
   )]
   header_shield: bool,
   #[setting(
      key = "showAccountShortcut",
      title = "StreamProof in the account panel",
      description = "Move the StreamProof toggle beside the account controls. Turn this off to use your title bar setting again",
      default = false
   )]
   show_account_shortcut: bool,
   #[setting(
      key = "blackoutStream",
      title = "Black out your stream",
      description = "While the shield is on, Discord's windows show black in your screen share, \
                     recordings and screenshots, so nothing in Discord leaks if you share a whole \
                     screen. Windows 10 2004 or later",
      default = true
   )]
   blackout_stream: bool,
}

const EYE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M2 12s3.5-7 10-7 10 7 10 7-3.5 7-10 7-10-7-10-7Z"/><circle cx="12" cy="12" r="3"/></svg>"#;
const EYE_OFF: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M3 3l18 18M10.6 5.1a10 10 0 0 1 1.4-.1c6.5 0 10 7 10 7a19 19 0 0 1-3.3 4.3M6.1 6.1C3.5 8.4 2 12 2 12s3.5 7 10 7c2 0 3.7-.7 5.2-1.7"/></svg>"#;

struct Shown {
   placement: Placement,
   _mounted: Mounted,
   node:     Node,
}

thread_local! {
   static HOOK: RefCell<Option<Interceptor>> = const { RefCell::new(None) };
   static DROPPED: Cell<u32> = const { Cell::new(0) };
   static SHOWN: RefCell<Option<Shown>> = const { RefCell::new(None) };
   static HELD: RefCell<Option<Held>> = const { RefCell::new(None) };
   static BLACKOUT: RefCell<Option<Held>> = const { RefCell::new(None) };
   static BLACKOUT_REFUSED: Cell<bool> = const { Cell::new(false) };
}

fn holding() -> bool {
   HELD.with_borrow(Option::is_some)
}

/// Holds or lets go of `hide-from-capture` to match the shield and the setting.
fn sync_blackout(setting: bool) {
   let want = logic::wants_blackout(holding(), setting);
   if !want {
      if BLACKOUT.take().is_some() {
         write(Level::Info, "stream-proof: Discord shows in captures again");
      }
      return;
   }
   if BLACKOUT.with_borrow(Option::is_some) {
      return;
   }
   match take(logic::BLACKOUT_TWEAK) {
      Ok(held) => {
         BLACKOUT.set(Some(held));
         write(Level::Info, "stream-proof: Discord blacked out in captures");
      },
      Err(err) => {
         if !BLACKOUT_REFUSED.replace(true) {
            write(Level::Warn, &format!("stream-proof: no blackout: {}", err.name()));
         }
      },
   }
}

fn look(placement: Placement, on: bool) -> Component {
   let (label, icon, style) = match placement {
      Placement::Header => (logic::shield_label(on), Icon::Mana("Shield".to_owned()), ButtonStyle::Icon),
      Placement::Account if on => ("Disable StreamProof", Icon::Svg(EYE_OFF.to_owned()), ButtonStyle::Danger),
      Placement::Account => ("Enable StreamProof", Icon::Svg(EYE.to_owned()), ButtonStyle::Icon),
   };
   Component::Button(Button {
      label:    label.to_owned(),
      icon:     Some(icon),
      style,
      active:   on,
      disabled: false,
   })
}

fn redraw() {
   let on = holding();
   SHOWN.with_borrow(|shown| {
      if let Some(shown) = shown {
         let _ = shown.node.update(&look(shown.placement, on));
      }
   });
}

fn show(placement: Option<Placement>) {
   if SHOWN.with_borrow(|shown| shown.as_ref().is_some_and(|shown| Some(shown.placement) == placement)) {
      return;
   }
   SHOWN.set(None);
   let Some(placement) = placement else {
      // The shield going away lets Streamer Mode go too, as a press would.
      if HELD.take().is_some() {
         write(Level::Info, "stream-proof: shield removed, Streamer Mode let go");
      }
      BLACKOUT.set(None);
      return;
   };
   let placed = Node::create(placement as u32, &look(placement, holding())).and_then(|node| {
      let mounted = match placement {
         Placement::Header => mount("title-bar", &node).or_else(|_| mount(Slot::HeaderActions.name(), &node)),
         Placement::Account => mount(Slot::AccountActions.name(), &node),
      }?;
      Ok(Shown { placement, _mounted: mounted, node })
   });
   match placed {
      Ok(shown) => SHOWN.set(Some(shown)),
      Err(err) => write(Level::Warn, &format!("stream-proof: no {placement:?} shortcut: {}", err.name())),
   }
}

fn press() {
   match logic::press(holding()) {
      Press::Release => {
         HELD.set(None);
         write(Level::Info, "stream-proof: shield off, Streamer Mode let go");
         toast(logic::RELEASED);
      },
      Press::Take => match take(logic::TWEAK) {
         Ok(held) => {
            HELD.set(Some(held));
            write(Level::Info, "stream-proof: shield on, Streamer Mode held");
            toast(logic::TAKEN);
         },
         Err(err) => {
            let missing = matches!(err, UiError::NotFoundInThisBuild);
            write(Level::Warn, &format!("stream-proof: Streamer Mode refused: {}", err.name()));
            toast(&logic::refused(missing, err.name()));
         },
      },
   }
   sync_blackout(Options::load().blackout_stream);
   redraw();
}

struct StreamProof;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [discord_write],
   description: "StreamProof: hide your Go Live preview from others and toggle Streamer Mode and capture protection from the title bar or account panel",
   version: "0.3.1",
   author: "Halo",
)]
impl Plugin for StreamProof {
   async fn init() -> Result<(), String> {
      let hook = intercept_requests(0, &Route {
         method:   Some(Method::Post),
         endpoint: Endpoint::Path(Pattern {
            prefix: "/streams/".to_owned(),
            suffix: Some("/preview".to_owned()),
         }),
      });
      HOOK.set(Some(hook));
      let options = Options::load();
      show(logic::placement(options.show_account_shortcut, options.header_shield));
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      match key {
         OptionsKey::HeaderShield | OptionsKey::ShowAccountShortcut => {
            show(logic::placement(settings.show_account_shortcut, settings.header_shield));
         },
         OptionsKey::BlackoutStream => sync_blackout(settings.blackout_stream),
         _ => {},
      }
   }

   async fn ui_event(tag: u32, event: UiEvent, _place: Place) {
      if matches!(event, UiEvent::Press)
         && SHOWN.with_borrow(|shown| shown.as_ref().is_some_and(|shown| shown.placement as u32 == tag))
      {
         press();
      }
   }

   fn discord_request(_tag: u32, request: Request, _body: &Body) -> RequestVerdict {
      if request.method != Method::Post
         || !logic::is_preview_upload("POST", &request.path)
         || !Options::load().hide_preview
      {
         return RequestVerdict::Keep;
      }
      let count = DROPPED.get().saturating_add(1);
      DROPPED.set(count);
      if logic::log_drop(count) {
         write(Level::Info, &format!("stream-proof: kept your stream's preview from being uploaded ({count} so far)"));
      }
      RequestVerdict::Drop
   }
}
