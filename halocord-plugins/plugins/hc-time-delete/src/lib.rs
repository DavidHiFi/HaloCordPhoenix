//! Time Delete, from TestCord: while it is on, each message you send is deleted after the delay
//! you set. A clock button in the header turns it on or off, red while it is on.

mod logic;

use std::{
   cell::RefCell,
   collections::HashMap,
};

use exports::sunbird::plugin::ui_handler;
use sunbird::plugin::{
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::{
      current_user,
      defer,
      now,
      sleep,
   },
   log::{
      Level,
      write,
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
   },
};
use sunbird_sdk::{
   Event,
   Slot,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "isActive",
      title = "Timed deletion",
      description = "Toggle timed deletion on or off.",
      default = false
   )]
   active:  bool,
   #[setting(
      key = "delaySeconds",
      title = "Delay",
      description = "Delay before deleting your sent messages in seconds.",
      default = 5.0
   )]
   seconds: f64,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Messages,
   Delete,
   Button,
}

#[derive(Default)]
struct State {
   events: Option<Subscription>,
   button: Option<(Node, Mounted)>,
   /// Messages waiting to go, by id: their channel and when they go.
   due:    HashMap<u64, (u64, u64)>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn look(active: bool) -> Component {
   Component::Button(Button {
      label:    logic::label(active).to_owned(),
      // The header bar draws only Discord's own icons.
      icon:     Some(Icon::Mana("Clock".to_owned())),
      style:    ButtonStyle::Icon,
      active,
      disabled: false,
   })
}

fn place_button(state: &mut State, active: bool) {
   if let Some((node, _)) = &state.button {
      let _ = node.update(&look(active));
      return;
   }
   let made = Node::create(Hook::Button.into(), &look(active)).and_then(|node| {
      mount(Slot::HeaderActions.name(), &node).map(|mounted| (node, mounted))
   });
   match made {
      Ok(held) => state.button = Some(held),
      Err(err) => write(Level::Info, &format!("time-delete: no button: {}", err.name())),
   }
}

struct TimeDelete;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   tags: Hook,
   grants: [gateway, discord_write],
   enabled: false,
   description: "Automatically deletes your sent messages after a configurable delay.",
   version: "0.1.0",
   author: "HaloCord (from TestCord's TimeDelete by x2b)",
)]
impl Plugin for TimeDelete {
   async fn init() -> Result<(), String> {
      let events = subscribe(
         Hook::Messages.into(),
         Event::MessageCreate.name(),
         Filter { channel: None, guild: None, author: None },
      )
      .map_err(|err| err.name().to_owned())?;
      let active = Options::load().active;
      STATE.with_borrow_mut(|state| {
         state.events = Some(events);
         place_button(state, active);
      });
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      if matches!(key, OptionsKey::Active) {
         STATE.with_borrow_mut(|state| place_button(state, options.active));
      }
   }

   async fn gateway_event(_tag: Hook, payload: &Payload) {
      let options = Options::load();
      if !options.active {
         return;
      }
      let Some(message) = payload.message() else {
         return;
      };
      let (Some(id), Some(channel)) = (message.id(), message.channel()) else {
         return;
      };
      let mine = message.author().and_then(|author| author.id());
      if mine.is_none() || mine != current_user() {
         return;
      }
      let at = now() + logic::delay_ms(options.seconds);
      let fresh = STATE.with_borrow_mut(|state| state.due.insert(id, (channel, at)).is_none());
      if fresh {
         defer(Hook::Delete.into(), id);
      }
   }

   async fn deferred(_tag: Hook, id: u64) {
      let Some((_, at)) = STATE.with_borrow(|state| state.due.get(&id).copied()) else {
         return;
      };
      sleep(u32::try_from(at.saturating_sub(now())).unwrap_or(u32::MAX)).await;
      let Some((channel, _)) = STATE.with_borrow_mut(|state| state.due.remove(&id)) else {
         return;
      };
      let path = format!("/channels/{channel}/messages/{id}");
      if let Err(err) = send(Write { method: WriteMethod::Delete, path, body: None }).await {
         write(Level::Warn, &format!("time-delete: failed to delete message {id} ({err:?})"));
      }
   }

   async fn ui_event(_tag: Hook, event: ui_handler::Event, _place: Place) {
      if let ui_handler::Event::Press = event {
         let active = !Options::load().active;
         let _ = settings::set("isActive", &SettingValue::Switch(active));
         STATE.with_borrow_mut(|state| place_button(state, active));
      }
   }
}
