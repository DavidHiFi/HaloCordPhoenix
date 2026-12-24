mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler::Event as UiEvent;
use logic::Info;
use sunbird::plugin::{
   commands::{
      Argument,
      Command,
      Outcome,
      declare,
   },
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::current_user,
   http::{
      Method,
      Request,
      fetch,
   },
   json::Value as Json,
   types::{
      Icon,
      Place,
   },
   ui::{
      Align,
      Button,
      ButtonStyle,
      Component,
      Mounted,
      Node,
      Space,
      Stack,
      Text,
      TextStyle,
      mount,
      notify,
      open_page,
      toast,
   },
};
use sunbird_sdk::{
   Event,
   Slot,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "notifyOnConnect",
      title = "Say where on joining",
      description = "Show the voice server's address and place after you join a voice channel",
      default = true
   )]
   notify: bool,
   #[setting(
      key = "showIcon",
      title = "Button in the title bar",
      description = "Show a Voice Server Info button at the top right, beside the window buttons",
      default = true
   )]
   icon:   bool,
   #[setting(
      key = "sticky",
      title = "Keep the note up",
      description = "Leave the join note on screen until you close it",
      default = false
   )]
   sticky: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
enum Hook {
   Command,
   Button,
   Page,
}

const VOICE_SERVER_UPDATE: &str = "VOICE_SERVER_UPDATE";

#[derive(Default)]
struct State {
   _command: Option<Command>,
   _events:  Vec<Subscription>,
   button:   Option<Mounted>,
   page:     Option<Mounted>,
   /// The voice host Discord last handed out, cleared on leaving voice.
   host:     Option<String>,
   /// The host the join note was last shown for, so a reconnect to it says nothing.
   noted:    Option<String>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

async fn get_json(url: String) -> Result<Json, String> {
   let request = Request { method: Method::Get, url, headers: Vec::new(), body: None };
   let response = fetch(request).await.map_err(|err| format!("{err:?}"))?;
   if response.status != 200 {
      return Err(format!("the lookup answered {}", response.status));
   }
   Json::parse(&String::from_utf8_lossy(&response.body)).ok_or_else(|| "no JSON".to_owned())
}

async fn resolve(host: &str) -> Result<Vec<String>, String> {
   let json = get_json(logic::dns_url(host)).await?;
   let mut addresses: Vec<String> = Vec::new();
   for answer in json.get("Answer").map(|list| list.items()).unwrap_or_default() {
      if answer.get("type").and_then(|kind| kind.unsigned()) == Some(1)
         && let Some(ip) = answer.get("data").and_then(|data| data.text())
         && !addresses.contains(&ip)
      {
         addresses.push(ip);
      }
   }
   if addresses.is_empty() {
      return Err("the voice server name did not resolve to an IPv4 address".to_owned());
   }
   Ok(addresses)
}

async fn place(ip: &str) -> Result<Info, String> {
   let json = get_json(logic::lookup_url(ip)).await?;
   let text = |keys: &[&str]| {
      keys.iter()
         .find_map(|key| json.get(key)?.text().filter(|text| !text.trim().is_empty()))
         .unwrap_or_default()
   };
   let number = |key: &str| json.get(key)?.number();
   let timezone = json
      .get("timeZones")
      .and_then(|list| list.items().into_iter().find_map(|zone| zone.text()))
      .unwrap_or_else(|| text(&["timeZone", "timezone"]));
   let ip_found = text(&["ipAddress", "ip"]);
   if ip_found.is_empty() {
      return Err("the lookup did not know that address".to_owned());
   }
   Ok(Info {
      ip: ip_found,
      city: text(&["cityName", "city"]),
      region: text(&["regionName", "region"]),
      country: text(&["countryName", "country"]),
      organization: text(&["asnOrganization", "organization", "org"]),
      timezone,
      coordinates: number("latitude").zip(number("longitude")),
   })
}

async fn current() -> Result<(String, Vec<String>, Info), String> {
   let Some(host) = STATE.with_borrow(|state| state.host.clone()) else {
      return Err("Join a voice channel first".to_owned());
   };
   let addresses = resolve(&host).await?;
   let info = place(&addresses[0]).await?;
   Ok((host, addresses, info))
}

async fn report() -> String {
   match current().await {
      Ok((host, addresses, info)) => logic::card(&host, &addresses, &info),
      Err(err) => format!("Voice Server Info: {err}"),
   }
}

fn sync_button(options: &Options) {
   STATE.with_borrow_mut(|state| state.button = None);
   if !options.icon {
      return;
   }
   let look = Component::Button(Button {
      label:    "Voice Server Info".to_owned(),
      icon:     Some(Icon::Mana("Server".to_owned())),
      style:    ButtonStyle::Icon,
      active:   false,
      disabled: false,
   });
   match Node::create(Hook::Button as u32, &look)
      .and_then(|node| mount("title-bar", &node).or_else(|_| mount(Slot::HeaderActions.name(), &node)))
   {
      Ok(mounted) => STATE.with_borrow_mut(|state| state.button = Some(mounted)),
      Err(err) => toast(&format!("Voice Server Info has no button: {}", err.name())),
   }
}

async fn open() {
   let text = report().await;
   let column = Stack { gap: Space::Md, align: Align::Stretch, wrap: false };
   let page = Node::create(Hook::Page as u32, &Component::Column(column)).and_then(|root| {
      let body = Text { value: text, style: TextStyle::Code, color: None };
      root.insert(&Node::create(Hook::Page as u32, &Component::Text(body))?, None);
      open_page("Voice Server Info", &root)
   });
   match page {
      Ok(mounted) => STATE.with_borrow_mut(|state| state.page = Some(mounted)),
      Err(err) => toast(&format!("Voice Server Info could not open: {}", err.name())),
   }
}

async fn on_join() {
   let options = Options::load();
   let Some(host) = STATE.with_borrow(|state| state.host.clone()) else {
      return;
   };
   if !options.notify || STATE.with_borrow(|state| state.noted.as_ref() == Some(&host)) {
      return;
   }
   STATE.with_borrow_mut(|state| state.noted = Some(host.clone()));
   if let Ok((_, _, info)) = current().await
      && STATE.with_borrow(|state| state.host.as_ref() == Some(&host))
   {
      notify("Voice server connected", Some(&logic::notice(&info)), options.sticky);
   }
}

struct VoiceServerInfo;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway, http],
   description: "Shows the address, place and owner of the voice server you are connected to",
   version: "0.1.2",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for VoiceServerInfo {
   async fn init() -> Result<(), String> {
      let filter = || Filter { channel: None, guild: None, author: None };
      let events = vec![
         subscribe(0, VOICE_SERVER_UPDATE, filter())?,
         subscribe(1, Event::VoiceStateUpdate.name(), filter())?,
      ];
      let command = declare(
         Hook::Command as u32,
         "voiceserver",
         "Show the voice server you are connected to",
         None,
         &[],
      )
      .map_err(|err| format!("{err:?}"))?;
      STATE.with_borrow_mut(|state| {
         state._events = events;
         state._command = Some(command);
      });
      sync_button(&Options::load());
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      if matches!(key, OptionsKey::Icon) {
         sync_button(&options);
      }
   }

   async fn gateway_event(tag: u32, payload: &Payload) {
      let json = payload.json();
      if tag == 0 {
         let host = json.get("endpoint").and_then(|value| value.text());
         let host = host.as_deref().and_then(logic::hostname);
         let joined = host.is_some();
         STATE.with_borrow_mut(|state| state.host = host);
         if joined {
            on_join().await;
         }
         return;
      }
      let mine = json.get("user_id").and_then(|value| value.text()?.parse::<u64>().ok());
      let left = json.get("channel_id").is_none_or(|value| value.text().is_none());
      if mine.is_some() && mine == current_user() && left {
         STATE.with_borrow_mut(|state| {
            state.host = None;
            state.noted = None;
         });
      }
   }

   async fn command_with(_tag: u32, _arguments: Vec<Argument>, _place: Place) -> Outcome {
      Outcome::Reply(report().await)
   }

   async fn ui_event(tag: u32, event: UiEvent, _place: Place) {
      if tag == Hook::Button as u32 && matches!(event, UiEvent::Press) {
         open().await;
      } else if tag == Hook::Page as u32 && matches!(event, UiEvent::Dismissed) {
         STATE.with_borrow_mut(|state| state.page = None);
      }
   }
}
