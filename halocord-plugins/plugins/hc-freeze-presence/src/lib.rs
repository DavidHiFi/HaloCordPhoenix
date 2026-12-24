use std::cell::RefCell;

use exports::sunbird::plugin::{
   rewrite_handler::Verdict,
   ui_handler,
};
use sunbird::plugin::{
   gateway::{
      Filter,
      Payload,
      Subscription,
   },
   host::current_user,
   json::Value,
   log::{
      Level,
      write,
   },
   rewrite::intercept,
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
use sunbird_sdk::Slot;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "freezeList",
      title = "Freeze statuses",
      description = "Stop status dots and activities changing while you look, so the member list stops jumping around",
      default = false
   )]
   freeze: bool,
   #[setting(
      key = "fakeAllOnline",
      title = "Show everyone as online",
      description = "Paint every status Discord sends you green, apart from your own. Only you see this",
      default = false
   )]
   online: bool,
   #[setting(key = "button", title = "Show a freeze button", description = "A button in the channel header that freezes and unfreezes statuses", default = false)]
   button: bool,
}

const LIVE: u32 = 1;
const BUTTON: u32 = 2;

const STATUS_EVENTS: [&str; 2] = ["PRESENCE_UPDATE", "GUILD_MEMBER_LIST_UPDATE"];

#[derive(Default)]
struct State {
   hooks:  Vec<Subscription>,
   button: Option<(Node, Mounted)>,
   /// Starts from the setting; the header button flips it until the setting changes.
   frozen: bool,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn look(frozen: bool) -> Component {
   Component::Button(Button {
      label:    if frozen { "Statuses frozen" } else { "Freeze statuses" }.to_owned(),
      icon:     Some(Icon::Mana("Clock".to_owned())),
      style:    ButtonStyle::Icon,
      active:   frozen,
      disabled: false,
   })
}

impl State {
   /// Listens only while one of the switches needs it.
   fn watch(&mut self, options: &Options) {
      let wanted = self.frozen || options.online;
      if !wanted {
         self.hooks.clear();
         return;
      }
      if !self.hooks.is_empty() {
         return;
      }
      let all = Filter { channel: None, guild: None, author: None };
      for event in STATUS_EVENTS {
         match intercept(LIVE, event, all) {
            Ok(hook) => self.hooks.push(hook),
            Err(err) => write(Level::Info, &format!("cannot watch {event}: {}", err.name())),
         }
      }
   }

   fn show(&mut self, options: &Options) {
      if !options.button {
         self.button = None;
         return;
      }
      if let Some((node, _)) = &self.button {
         let _ = node.update(&look(self.frozen));
         return;
      }
      match Node::create(BUTTON, &look(self.frozen)).map_err(|err| err.to_string()).and_then(|node| {
         mount(Slot::HeaderActions.name(), &node)
            .map(|mounted| (node, mounted))
            .map_err(|err| err.name().to_owned())
      }) {
         Ok(held) => self.button = Some(held),
         Err(err) => write(Level::Info, &format!("no header button: {err}")),
      }
   }
}

/// Paints one presence object online, unless it is the user's own.
fn paint(presence: &Value, me: Option<&str>) {
   let user = presence.get("user").and_then(|user| user.get("id")).and_then(|id| id.text());
   if user.is_some() && user.as_deref() == me {
      return;
   }
   presence.set("status", "\"online\"");
   presence.set("client_status", r#"{"desktop":"online"}"#);
}

/// Paints the presences inside a member list update.
fn paint_list(json: &Value, me: Option<&str>) {
   let Some(ops) = json.get("ops") else {
      return;
   };
   for op in ops.items() {
      let rows = op.get("items").map(|items| items.items()).unwrap_or_default();
      for row in rows.into_iter().chain(op.get("item")) {
         if let Some(presence) = row.get("member").and_then(|member| member.get("presence")) {
            paint(&presence, me);
         }
      }
   }
}

struct FreezePresence;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [rewrite],
   description: "Stop statuses changing while you look, or show everyone as online",
   version: "0.1.0",
   author: "HaloCord (from TestCord's FreezePresence by nnenaza)",
)]
impl Plugin for FreezePresence {
   async fn init() -> Result<(), String> {
      let options = Options::load();
      STATE.with_borrow_mut(|state| {
         state.frozen = options.freeze;
         state.watch(&options);
         state.show(&options);
      });
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      STATE.with_borrow_mut(|state| {
         if key == OptionsKey::Freeze {
            state.frozen = options.freeze;
         }
         state.watch(&options);
         state.show(&options);
      });
   }

   async fn ui_event(_tag: u32, event: ui_handler::Event, _place: Place) {
      if let ui_handler::Event::Press = event {
         let options = Options::load();
         STATE.with_borrow_mut(|state| {
            state.frozen = !state.frozen;
            state.watch(&options);
            state.show(&options);
         });
      }
   }

   fn rewrite(_tag: u32, payload: &Payload) -> Verdict {
      let options = Options::load();
      let presence = payload.event() == "PRESENCE_UPDATE";
      if presence && STATE.with_borrow(|state| state.frozen) {
         return Verdict::Drop;
      }
      if options.online {
         let me = current_user().map(|id| id.to_string());
         let json = payload.json();
         if presence {
            paint(&json, me.as_deref());
         } else {
            paint_list(&json, me.as_deref());
         }
      }
      Verdict::Keep
   }
}
