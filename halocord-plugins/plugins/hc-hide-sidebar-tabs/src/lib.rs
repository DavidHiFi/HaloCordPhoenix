//! TestCord's HideSidebarTabs: hides the rows above the DM list, with a title
//! bar button to show them again.

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler::Event as UiEvent;
use sunbird::plugin::{
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   log::{
      Level,
      write,
   },
   storage,
   stores::{
      Cell,
      sql,
   },
   tweaks::{
      Held,
      hide,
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
use sunbird_sdk::Slot;

/// The rows hidden whatever happens.
const ROWS: [&str; 3] = ["dm.nitro", "dm.shop", "dm.quests"];
/// Hidden only while no friend request waits, as the original keeps a row
/// that shows a count.
const FRIENDS: &str = "dm.friends";
const KEY: &str = "hidden";

#[derive(Default)]
struct State {
   hidden:  bool,
   pending: bool,
   rows:    Vec<Held>,
   friends: Option<Held>,
   hooks:   Vec<Subscription>,
   button:  Option<(Node, Mounted)>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

fn look(hidden: bool) -> Component {
   Component::Button(Button {
      label:    if hidden { "Show sidebar tabs" } else { "Hide sidebar tabs" }.to_owned(),
      icon:     Some(Icon::Mana("ListView".to_owned())),
      style:    ButtonStyle::Icon,
      active:   hidden,
      disabled: false,
   })
}

fn held(id: &str) -> Option<Held> {
   hide(id)
      .inspect_err(|err| write(Level::Info, &format!("hc-hide-sidebar-tabs: {id}: {}", err.name())))
      .ok()
}

/// Takes or lets go of each row to match the saved state.
fn apply() {
   STATE.with_borrow_mut(|state| {
      if state.hidden {
         if state.rows.is_empty() {
            state.rows = ROWS.iter().filter_map(|id| held(id)).collect();
         }
         if state.pending {
            state.friends = None;
         } else if state.friends.is_none() {
            state.friends = held(FRIENDS);
         }
      } else {
         state.rows.clear();
         state.friends = None;
      }
      if let Some((node, _)) = &state.button {
         let _ = node.update(&look(state.hidden));
      }
   });
}

/// Whether a friend request from someone else waits.
async fn requests_waiting() -> bool {
   let query = "SELECT count(*) FROM relationships WHERE json_extract(CAST(v AS TEXT), '$.type') = 3";
   let Ok(rows) = sql(query.to_owned(), Vec::new()).await else {
      return false;
   };
   matches!(rows.rows.first().and_then(|row| row.first()), Some(Cell::Integer(n)) if *n > 0)
}

async fn recount() {
   let pending = requests_waiting().await;
   STATE.with_borrow_mut(|state| state.pending = pending);
   apply();
}

struct HideSidebarTabs;

#[sunbird_sdk::plugin(
   platform: "desktop",
   grants: [gateway],
   description: "Hides the Friends/Library/Nitro Home/Shop/Quests links in the DM sidebar; toggle from a top-bar button. Friends & Message Requests still show when they have a notification badge.",
   version: "0.1.0",
   author: "HaloCord (from TestCord's HideSidebarTabs by fagner)",
   enabled: false,
)]
impl Plugin for HideSidebarTabs {
   async fn init() -> Result<(), String> {
      // Hidden unless the button turned it off, as the original starts hidden.
      let hidden = storage::get(KEY).is_none_or(|text| text.trim() != "false");
      let mut hooks = Vec::new();
      for event in ["RELATIONSHIP_ADD", "RELATIONSHIP_REMOVE", "RELATIONSHIP_UPDATE"] {
         let all = Filter { channel: None, guild: None, author: None };
         if let Ok(hook) = subscribe(0, event, all) {
            hooks.push(hook);
         }
      }
      let button = Node::create(0, &look(hidden)).and_then(|node| {
         mount("title-bar", &node)
            .or_else(|_| mount(Slot::HeaderActions.name(), &node))
            .map(|mounted| (node, mounted))
      });
      STATE.with_borrow_mut(|state| {
         state.hidden = hidden;
         state.hooks = hooks;
         match button {
            Ok(button) => state.button = Some(button),
            Err(err) => write(Level::Info, &format!("hc-hide-sidebar-tabs: no button: {}", err.name())),
         }
      });
      recount().await;
      Ok(())
   }

   async fn gateway_event(_tag: u32, _payload: &Payload) {
      recount().await;
   }

   async fn ui_event(_tag: u32, event: UiEvent, _place: Place) {
      if !matches!(event, UiEvent::Press) {
         return;
      }
      let hidden = STATE.with_borrow_mut(|state| {
         state.hidden = !state.hidden;
         state.hidden
      });
      if let Err(err) = storage::set(KEY, if hidden { "true" } else { "false" }) {
         write(Level::Info, &format!("hc-hide-sidebar-tabs: not saved: {}", err.name()));
      }
      apply();
   }
}
