//! EquiTweaks (Equicord): small tweaks, each behind its own switch and all off at first. These are
//! the ones Sunbird can do; the others change parts of the old web client or need a hook it lacks.

mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::{
   messages_handler::Verdict,
   ui_handler::Event,
};
use logic::Standing;
use sunbird::plugin::{
   discord::{
      Endpoint,
      Interceptor,
      Method,
      Pattern,
      Request,
      Response,
      Route,
      get,
   },
   discord_write::intercept_responses,
   entities::Body,
   json::Value,
   messages::{
      SendHook,
      hook_send,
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
      open_url,
      toast,
   },
};
use sunbird_sdk::Slot;

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Send,
   Onboarding,
   Standing,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "noBulletPoints",
      title = "No bullet points",
      description = "Stops you from typing markdown bullet points (stinky)",
      default = false
   )]
   no_bullets:    bool,
   #[setting(
      key = "noOnboarding",
      title = "No onboarding",
      description = "Skips the server onboarding by gaslighting it",
      default = false
   )]
   no_onboarding: bool,
   #[setting(
      key = "accountStandingButton",
      title = "Account standing button",
      description = "Show an account standing button in the header bar",
      default = false
   )]
   standing:      bool,
}

#[derive(Default)]
struct State {
   #[expect(dead_code, reason = "held so the send hook stays registered")]
   send:       Option<SendHook>,
   #[expect(dead_code, reason = "held so the answers keep being changed")]
   onboarding: Option<Interceptor>,
   button:     Option<(Node, Mounted)>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

fn look(standing: Standing) -> Component {
   let icon = if standing == Standing::AllGood { "Shield" } else { "Warning" };
   Component::Button(Button {
      label:    standing.label().to_owned(),
      icon:     Some(Icon::Mana(icon.to_owned())),
      style:    ButtonStyle::Icon,
      active:   false,
      disabled: false,
   })
}

/// Reads the account's standing and redraws the button with it.
async fn refresh() {
   let Ok(response) = get("/safety-hub/@me".to_owned()).await else {
      return;
   };
   let standing = Value::parse(&response.body)
      .and_then(|hub| hub.get("account_standing")?.get("state")?.unsigned());
   STATE.with_borrow(|state| {
      if let Some((node, _)) = &state.button {
         let _ = node.update(&look(Standing::from_state(standing)));
      }
   });
}

fn sync(options: &Options) {
   STATE.set(State {
      send:       options.no_bullets.then(|| hook_send(Hook::Send.into())),
      onboarding: options.no_onboarding.then(|| {
         intercept_responses(Hook::Onboarding.into(), &Route {
            method:   Some(Method::Get),
            endpoint: Endpoint::Path(Pattern {
               prefix: "/guilds/".to_owned(),
               suffix: Some("/onboarding".to_owned()),
            }),
         })
      }),
      button:     None,
   });
   if !options.standing {
      return;
   }
   let button = Node::create(Hook::Standing.into(), &look(Standing::AllGood)).and_then(|node| {
      let mounted = mount(Slot::HeaderActions.name(), &node)?;
      Ok((node, mounted))
   });
   match button {
      Ok(button) => STATE.with_borrow_mut(|state| state.button = Some(button)),
      Err(err) => toast(&format!("EquiTweaks could not add its button: {}", err.name())),
   }
}

struct EquiTweaks;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [messages, discord_read, discord_write],
   enabled: false,
   description: "A collection of small tweaks and fixes for Discord.",
   version: "0.1.0",
   author: "HaloCord (from Equicord's EquiTweaks by thororen and others)",
   tags: Hook,
)]
impl Plugin for EquiTweaks {
   async fn init() -> Result<(), String> {
      let options = Options::load();
      sync(&options);
      if options.standing {
         refresh().await;
      }
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, options: Options) {
      sync(&options);
      if options.standing {
         refresh().await;
      }
   }

   fn send(_tag: Hook, text: String, _place: Place) -> Verdict {
      logic::no_bullets(&text).map_or(Verdict::Keep, Verdict::Replace)
   }

   async fn discord_rewrite_response(
      _tag: Hook,
      _request: Request,
      status: u16,
      body: &Body,
   ) -> Option<Response> {
      let onboarding = body.json().filter(|_| status == 200)?;
      onboarding.set("enabled", "false");
      Some(Response { status, body: onboarding.to_text() })
   }

   async fn ui_event(_tag: Hook, event: Event, _place: Place) {
      if matches!(event, Event::Press) {
         if let Err(err) = open_url("discord://-/settings/account-standing") {
            toast(&format!("Could not open Account Standing: {}", err.name()));
         }
         refresh().await;
      }
   }
}
