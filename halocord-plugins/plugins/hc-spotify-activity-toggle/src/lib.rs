mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler::Event;
use sunbird::plugin::{
   discord::get,
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   json::Value as Json,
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
   #[choice(value = "PANEL", label = "Next to Mute/Deafen")]
   Account,
   #[choice(value = "header", label = "Top right of the channel header")]
   Header,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "location",
      title = "Where the button goes",
      description = "The account row at the bottom left, or the channel header",
      default = Location::Account
   )]
   location: Location,
   #[setting(
      key = "onColor",
      title = "Colour while shown",
      description = "Colour of the logo while Spotify shows on your profile, as #rrggbb",
      default = "#b5bac1"
   )]
   on:       String,
   #[setting(
      key = "offColor",
      title = "Colour while hidden",
      description = "Colour of the crossed-out logo while Spotify is hidden, as #rrggbb",
      default = "#ed4245"
   )]
   off:      String,
   #[setting(
      key = "toast",
      title = "Say when it changes",
      description = "Show a short note after each press",
      default = true
   )]
   toast:    bool,
}

struct State {
   account: String,
   show:    bool,
   button:  Option<Mounted>,
}

thread_local! {
   static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn look(show: bool, options: &Options) -> Component {
   let on = logic::colour(&options.on, "#b5bac1");
   let off = logic::colour(&options.off, "#ed4245");
   Component::Button(Button {
      label:    logic::label(show).to_owned(),
      icon:     Some(if matches!(options.location, Location::Header) {
         // The header bar draws only Discord's own icons.
         Icon::Mana("SpotifyNeutral".to_owned())
      } else {
         Icon::Svg(logic::icon(show, on, off))
      }),
      style:    ButtonStyle::Icon,
      active:   !show,
      disabled: false,
   })
}

fn draw() {
   let options = Options::load();
   let Some(show) = STATE.with_borrow(|state| state.as_ref().map(|state| state.show)) else {
      return;
   };
   let slot = match options.location {
      Location::Account => Slot::AccountActions.name(),
      Location::Header => Slot::HeaderActions.name(),
   };
   STATE.with_borrow_mut(|state| {
      if let Some(state) = state {
         state.button = None;
      }
   });
   let mounted = Node::create(0, &look(show, &options)).and_then(|node| mount(slot, &node));
   match mounted {
      Ok(mounted) => STATE.with_borrow_mut(|state| {
         if let Some(state) = state {
            state.button = Some(mounted);
         }
      }),
      Err(err) => toast(&format!("Spotify Activity Toggle has no button: {}", err.name())),
   }
}

/// The Spotify connection's account id and whether it shows, if one is linked.
async fn spotify() -> Option<(String, bool)> {
   let response = get("/users/@me/connections".to_owned()).await.ok()?;
   if response.status != 200 {
      return None;
   }
   Json::parse(&response.body)?.items().into_iter().find_map(|connection| {
      if connection.get("type")?.text()? != "spotify" {
         return None;
      }
      let show = connection.get("show_activity").and_then(|value| value.boolean());
      Some((connection.get("id")?.text()?, show.unwrap_or(true)))
   })
}

async fn flip() {
   let Some((account, show)) = STATE.with_borrow(|state| {
      state.as_ref().map(|state| (state.account.clone(), !state.show))
   }) else {
      return;
   };
   let write = Write {
      method: WriteMethod::Patch,
      path:   logic::connection_path(&account),
      body:   Some(logic::body(show)),
   };
   match send(write).await {
      Ok(response) if (200..300).contains(&response.status) => {
         STATE.with_borrow_mut(|state| {
            if let Some(state) = state {
               state.show = show;
            }
         });
         draw();
         if Options::load().toast {
            toast(logic::toast_text(show));
         }
      },
      Ok(response) => toast(&format!("Discord answered {}", response.status)),
      Err(err) => toast(&format!("Could not change it: {}", err.name())),
   }
}

struct SpotifyActivityToggle;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [discord_read, discord_write],
   description: "Adds a button that shows or hides your Spotify activity on your profile",
   version: "0.1.2",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for SpotifyActivityToggle {
   async fn init() -> Result<(), String> {
      let Some((account, show)) = spotify().await else {
         toast("Spotify Activity Toggle found no Spotify account linked to Discord");
         return Ok(());
      };
      STATE.set(Some(State { account, show, button: None }));
      draw();
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, _options: Options) {
      draw();
   }

   async fn ui_event(_tag: u32, event: Event, _place: Place) {
      if matches!(event, Event::Press) {
         flip().await;
      }
   }
}
