mod logic;
mod tracker;

use std::cell::RefCell;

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
   host::current_user,
   log::{
      Level,
      write,
   },
   settings,
   ui::{
      Action,
      Choice,
      MenuAction,
      MenuTarget,
      add_menu_action,
      toast,
   },
};
use tracker::{
   EVENTS,
   Tracker,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(key = "followMeUserId", title = "Following me", description = "The user ID pulled along with you. Set by the Follow Me row on people; empty means no one follows you", default = "")]
   followed: String,
}

const FOLLOW_ME: u32 = 1;
const STOP: u32 = 2;
/// Gateway hooks are `READ + index` into `EVENTS`.
const READ: u32 = 100;

#[derive(Default)]
struct State {
   tracker: Tracker,
   hooks:   Vec<Subscription>,
   rows:    Vec<Action>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

fn row(tag: u32, label: &str) -> Option<Action> {
   add_menu_action(tag, MenuTarget::User, &MenuAction {
      row:         Choice {
         label:  label.to_owned(),
         icon:   None,
         danger: false,
      },
      priority:    0,
      conditional: true,
      children:    Vec::new(),
   })
   .inspect_err(|err| write(Level::Info, &format!("hc-follow-me: no menu row: {}", err.name())))
   .ok()
}

fn seat_of(tracker: &Tracker, user: u64) -> Option<(u64, u64)> {
   tracker.seats.find(user).map(|(guild, seat)| (guild, seat.channel))
}

/// Moves `user` into `channel` of `guild`, when this account may move people there.
async fn move_them(guild: u64, channel: u64, user: u64) {
   let request = Write {
      method: WriteMethod::Patch,
      path:   format!("/guilds/{guild}/members/{user}"),
      body:   Some(format!("{{\"channel_id\":\"{channel}\"}}")),
   };
   match send(request).await {
      Ok(response) if response.status < 300 => {},
      Ok(response) => {
         write(
            Level::Info,
            &format!("hc-follow-me: move refused ({})", response.status),
         );
      },
      Err(_) => write(Level::Info, "hc-follow-me: move failed"),
   }
}

fn set_target(user: Option<u64>) {
   let text = user.map(|id| id.to_string()).unwrap_or_default();
   if !settings::set("followMeUserId", &settings::Value::Text(text)) {
      toast("Follow Me: could not save who follows you");
   }
}

struct FollowMe;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway, discord_write],
   description: "Pulls a chosen person along with you between voice channels",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for FollowMe {
   async fn init() -> Result<(), String> {
      let mut hooks = Vec::with_capacity(EVENTS.len());
      for (index, event) in (0u32..).zip(EVENTS) {
         let hook = subscribe(READ + index, event, Filter { channel: None, guild: None, author: None }).map_err(|err| err.name().to_owned())?;
         hooks.push(hook);
      }
      let rows = [row(FOLLOW_ME, "Follow Me"), row(STOP, "Stop Follow Me")].into_iter().flatten().collect();
      STATE.with_borrow_mut(|state| {
         state.hooks = hooks;
         state.rows = rows;
      });
      Ok(())
   }

   fn menu_action_visible(tag: u32, _target: MenuTarget, id: u64) -> bool {
      let following = logic::target(&Options::load().followed) == Some(id);
      if tag == FOLLOW_ME { !following && current_user() != Some(id) } else { following }
   }

   async fn menu_action(tag: u32, _child: Option<u32>, _target: MenuTarget, id: u64) {
      if tag == STOP {
         set_target(None);
         toast("Stopped Follow Me");
         return;
      }
      set_target(Some(id));
      toast("Follow Me: they will follow you between voice channels");
      let (mine, theirs) = STATE.with_borrow(|state| {
         (
            current_user().and_then(|me| seat_of(&state.tracker, me)),
            seat_of(&state.tracker, id),
         )
      });
      if let Some((guild, channel)) = logic::move_to(mine, theirs) {
         move_them(guild, channel, id).await;
      }
   }

   async fn gateway_event(tag: u32, payload: &Payload) {
      let Some(index) = tag.checked_sub(READ) else {
         return;
      };
      let json = payload.json();
      let (moved, me) = STATE.with_borrow_mut(|state| {
         let moved = state.tracker.read(index as usize, &json);
         (moved, current_user())
      });
      let Some(target) = logic::target(&Options::load().followed) else {
         return;
      };
      let involves = moved.iter().any(|moved| Some(moved.user) == me || moved.user == target);
      if !involves {
         return;
      }
      let (mine, theirs) = STATE.with_borrow(|state| {
         (
            me.and_then(|me| seat_of(&state.tracker, me)),
            seat_of(&state.tracker, target),
         )
      });
      if let Some((guild, channel)) = logic::move_to(mine, theirs) {
         move_them(guild, channel, target).await;
      }
   }
}
