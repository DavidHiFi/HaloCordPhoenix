mod logic;

use std::cell::RefCell;

use logic::Outgoing;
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
   json::Value,
   ui::{
      Action,
      Choice,
      MenuAction,
      MenuTarget,
      add_menu_action,
      toast,
   },
};
use sunbird_sdk::Event;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "label",
      title = "Row label",
      description = "The row on a person's right-click menu while your friend request to them is open",
      default = "Cancel Outgoing Friend Request"
   )]
   label:  String,
   #[setting(key = "danger", title = "Red row", description = "Draw the row in red, like Discord's own remove rows", default = true)]
   danger: bool,
   #[setting(key = "toastDone", title = "Say when done", description = "A short note once the request is cancelled", default = true)]
   done:   bool,
}

const READY: u32 = 1;
const ADD: u32 = 2;
const UPDATE: u32 = 3;
const REMOVE: u32 = 4;
const ROW: u32 = 10;

#[derive(Default)]
struct State {
   hooks:    Vec<Subscription>,
   row:      Option<Action>,
   outgoing: Outgoing,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn id(value: &Value) -> Option<u64> {
   value.text().and_then(|text| text.parse().ok()).or_else(|| value.unsigned())
}

/// The person a relationship entry is about, from its `id`, `user_id` or `user.id`.
fn person(entry: &Value) -> Option<u64> {
   entry
      .get("user_id")
      .as_ref()
      .and_then(id)
      .or_else(|| entry.get("id").as_ref().and_then(id))
      .or_else(|| entry.get("user").and_then(|user| id(&user.get("id")?)))
}

fn kind(entry: &Value) -> Option<u64> {
   entry.get("type").and_then(|kind| kind.unsigned())
}

fn place_row(options: &Options) {
   let row = MenuAction {
      row:         Choice { label: options.label.clone(), icon: None, danger: options.danger },
      priority:    0,
      conditional: true,
      children:    Vec::new(),
   };
   let placed = match add_menu_action(ROW, MenuTarget::User, &row) {
      Ok(placed) => Some(placed),
      Err(err) => {
         toast(&format!("Cancel Friend Request: no person menu row here ({})", err.name()));
         None
      },
   };
   STATE.with_borrow_mut(|state| state.row = placed);
}

struct CancelFriendRequest;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway, discord_write],
   description: "Cancel a friend request you sent from the person's right-click menu",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
   warning: "Cancels the friend request on your account the moment you press the row",
)]
impl Plugin for CancelFriendRequest {
   async fn init() -> Result<(), String> {
      let all = || Filter { channel: None, guild: None, author: None };
      let gateway = |err: sunbird::plugin::gateway::GatewayError| err.name().to_owned();
      let mut hooks = Vec::new();
      for (tag, event) in [
         (READY, Event::Ready.name()),
         (ADD, Event::RelationshipAdd.name()),
         (UPDATE, Event::RelationshipUpdate.name()),
         (REMOVE, Event::RelationshipRemove.name()),
      ] {
         hooks.push(subscribe(tag, event, all()).map_err(gateway)?);
      }
      STATE.with_borrow_mut(|state| state.hooks = hooks);
      place_row(&Options::load());
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, settings: Options) {
      STATE.with_borrow_mut(|state| state.row = None);
      place_row(&settings);
   }

   async fn gateway_event(tag: u32, payload: &Payload) {
      let json = payload.json();
      STATE.with_borrow_mut(|state| match tag {
         READY => {
            let list = json.get("relationships").map(|list| list.items()).unwrap_or_default();
            state.outgoing.reset(list.iter().filter_map(|entry| Some((person(entry)?, kind(entry)?))));
         },
         ADD | UPDATE => {
            if let Some(who) = person(&json) {
               state.outgoing.set(who, kind(&json));
            }
         },
         REMOVE => {
            if let Some(who) = person(&json) {
               state.outgoing.set(who, None);
            }
         },
         _ => {},
      });
   }

   fn menu_action_visible(_tag: u32, target: MenuTarget, id: u64) -> bool {
      target == MenuTarget::User && STATE.with_borrow(|state| state.outgoing.has(id))
   }

   fn menu_children(_tag: u32, _target: MenuTarget, _id: u64) -> Vec<sunbird::plugin::ui::Choice> {
      Vec::new()
   }

   async fn menu_action(_tag: u32, _child: Option<u32>, _target: MenuTarget, id: u64) {
      if !STATE.with_borrow(|state| state.outgoing.has(id)) {
         return;
      }
      match send(Write { method: WriteMethod::Delete, path: logic::route(id), body: None }).await {
         Ok(response) if response.status < 300 => {
            STATE.with_borrow_mut(|state| state.outgoing.set(id, None));
            if Options::load().done {
               toast("Friend request cancelled");
            }
         },
         Ok(response) => toast(&format!("Could not cancel the request: {}", logic::refusal(response.status))),
         Err(err) => toast(&format!("Cancel Friend Request: {}", err.name())),
      }
   }
}
