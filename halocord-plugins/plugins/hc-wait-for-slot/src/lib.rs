mod logic;
mod tracker;

use std::cell::RefCell;

use logic::Slot;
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
   ui::{
      Action,
      Choice,
      MenuAction,
      MenuTarget,
      add_menu_action,
      choose,
      play_sound,
      toast,
   },
   voice,
};
use tracker::{
   EVENTS,
   Tracker,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(key = "autoJoin", title = "Join as soon as a spot opens", description = "Get straight in when someone leaves, instead of asking first", default = false)]
   auto_join: bool,
   #[setting(key = "notificationSound", title = "Play a sound when a spot opens", description = "A short chime when the channel you are queueing for has room again", default = true)]
   sound:     bool,
}

const JOIN_QUEUE: u32 = 1;
const LEAVE_QUEUE: u32 = 2;
/// Gateway hooks are `READ + index` into `EVENTS`.
const READ: u32 = 100;

#[derive(Default)]
struct State {
   tracker: Tracker,
   hooks:   Vec<Subscription>,
   rows:    Vec<Action>,
   /// The voice channel being queued for, if any.
   waiting: Option<u64>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

fn row(tag: u32, label: &str) -> Option<Action> {
   add_menu_action(tag, MenuTarget::Channel, &MenuAction {
      row:         Choice {
         label:  label.to_owned(),
         icon:   None,
         danger: false,
      },
      priority:    0,
      conditional: true,
      children:    Vec::new(),
   })
   .inspect_err(|err| write(Level::Info, &format!("hc-wait-for-slot: no menu row: {}", err.name())))
   .ok()
}

/// Whether `channel` is a limited voice channel that is full right now.
fn is_full(state: &State, channel: u64) -> bool {
   state.tracker.rooms.get(&channel).is_some_and(|room| {
      room.user_limit > 0 && state.tracker.seats.users(channel).len() as u64 >= room.user_limit
   })
}

struct WaitForSlot;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway, voice],
   description: "Queues for a full voice channel and joins when a spot opens",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for WaitForSlot {
   async fn init() -> Result<(), String> {
      let mut hooks = Vec::with_capacity(EVENTS.len());
      for (index, event) in (0u32..).zip(EVENTS) {
         let hook = subscribe(READ + index, event, Filter { channel: None, guild: None, author: None }).map_err(|err| err.name().to_owned())?;
         hooks.push(hook);
      }
      let rows = [row(JOIN_QUEUE, "Join Queue"), row(LEAVE_QUEUE, "Leave Queue")].into_iter().flatten().collect();
      STATE.with_borrow_mut(|state| {
         state.hooks = hooks;
         state.rows = rows;
      });
      Ok(())
   }

   fn menu_action_visible(tag: u32, _target: MenuTarget, id: u64) -> bool {
      STATE.with_borrow(|state| {
         if state.waiting == Some(id) {
            tag == LEAVE_QUEUE
         } else {
            tag == JOIN_QUEUE && is_full(state, id)
         }
      })
   }

   async fn menu_action(tag: u32, _child: Option<u32>, _target: MenuTarget, id: u64) {
      STATE.with_borrow_mut(|state| {
         state.waiting = if tag == JOIN_QUEUE { Some(id) } else { None };
      });
      toast(if tag == JOIN_QUEUE {
         "Wait for Slot: queueing for that channel"
      } else {
         "Wait for Slot: left the queue"
      });
   }

   async fn gateway_event(tag: u32, payload: &Payload) {
      let Some(index) = tag.checked_sub(READ) else {
         return;
      };
      let json = payload.json();
      let opened = STATE.with_borrow_mut(|state| {
         let _ = state.tracker.read(index as usize, &json);
         let channel = state.waiting?;
         let Some(room) = state.tracker.rooms.get(&channel) else {
            state.waiting = None;
            return None;
         };
         let count = state.tracker.seats.users(channel).len();
         match logic::slot(room.user_limit, count) {
            Slot::Keep => None,
            Slot::Clear => {
               state.waiting = None;
               None
            },
            Slot::Open => {
               state.waiting = None;
               Some((room.guild, channel, room.name.clone()))
            },
         }
      });
      let Some((guild, channel, name)) = opened else {
         return;
      };
      let options = Options::load();
      if options.sound {
         let _ = play_sound(Some(&logic::wav()), 100);
      }
      let join_it = options.auto_join
         || choose(
            Some("A spot opened up".to_owned()),
            Some(format!("{name} has a free spot")),
            vec![Choice {
               label:  "Join voice".to_owned(),
               icon:   None,
               danger: false,
            }],
         )
         .await
         == Some(0);
      if join_it {
         match voice::join(Some(guild), channel).await {
            Ok(()) => {},
            Err(err) => {
               write(Level::Info, &format!("hc-wait-for-slot: {}", err.name()));
               toast("Wait for Slot: could not join that channel");
            },
         }
      }
   }
}
