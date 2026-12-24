mod logic;
mod tracker;

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler::Event;
use sunbird::plugin::{
   discord::get,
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
   json::Value,
   log::{
      Level,
      write,
   },
   settings,
   types::Place,
   ui::{
      Action,
      Button,
      ButtonStyle,
      Choice,
      Component,
      MenuAction,
      MenuTarget,
      Mounted,
      Node,
      add_menu_action,
      mount,
      toast,
   },
};
use sunbird_sdk::Slot;
use tracker::{
   EVENTS,
   Tracker,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "disconnectUserId",
      title = "Person to disconnect",
      description = "The user ID disconnected whenever they join a voice channel. Set by the menu row on people; empty disconnects no one",
      default = ""
   )]
   target: String,
}

const SET: u32 = 1;
const CLEAR: u32 = 2;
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
   static HEADER: RefCell<Option<Mounted>> = const { RefCell::new(None) };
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
   .inspect_err(|err| write(Level::Info, &format!("hc-disconnect-user: no menu row: {}", err.name())))
   .ok()
}

fn set_target(user: Option<u64>) {
   let text = user.map_or_else(String::new, |id| id.to_string());
   if !settings::set("disconnectUserId", &settings::Value::Text(text)) {
      toast("Disconnect User: could not save who to disconnect");
   }
}

/// The header button naming the person being disconnected, like the web
/// original's toolbar icon. Pressing it stops the watching.
async fn sync_header(options: &Options) {
   HEADER.set(None);
   let Some(id) = logic::target(&options.target) else {
      return;
   };
   let name = match get(format!("/users/{id}")).await {
      Ok(reply) if (200..300).contains(&reply.status) => Value::parse(&reply.body)
         .and_then(|user| user.get("username").and_then(|name| name.text()))
         .unwrap_or_else(|| id.to_string()),
      _ => id.to_string(),
   };
   let button = Component::Button(Button {
      label:    format!("Disconnecting: {name}"),
      icon:     None,
      style:    ButtonStyle::Primary,
      active:   false,
      disabled: false,
   });
   let mounted = Node::create(0, &button).and_then(|node| mount(Slot::HeaderActions.name(), &node));
   match mounted {
      Ok(mounted) => HEADER.set(Some(mounted)),
      Err(err) => write(Level::Info, &format!("hc-disconnect-user: no header button: {}", err.name())),
   }
}

/// Disconnects `user` from voice in `guild` when you may move people there,
/// saying what happened the way the web original did.
async fn disconnect(guild: u64, user: u64) {
   let mine = get(format!("/guilds/{guild}/members/@me")).await;
   let allowed = mine
      .as_ref()
      .ok()
      .filter(|reply| (200..300).contains(&reply.status))
      .and_then(|reply| Value::parse(&reply.body))
      .and_then(|member| member.get("permissions").and_then(|bits| bits.text()))
      .is_some_and(|bits| logic::can_move(&bits));
   if !allowed {
      toast("Missing MOVE_MEMBERS permission to disconnect user");
      return;
   }
   let reply = send(Write {
      method: WriteMethod::Patch,
      path:   format!("/guilds/{guild}/members/{user}"),
      body:   Some(r#"{"channel_id":null}"#.to_owned()),
   })
   .await;
   match reply {
      Ok(reply) if (200..300).contains(&reply.status) => toast("User disconnected from voice"),
      Ok(reply) => toast(&format!("Failed to disconnect user ({})", reply.status)),
      Err(_) => toast("Network error while disconnecting user"),
   }
}

struct DisconnectUser;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway, discord_read, discord_write],
   description: "Disconnects a chosen person from voice every time they join one",
   version: "0.1.0",
   author: "DavidHiFi (from TestCord's DisconnectUser)",
   enabled: false,
   warning: "Disconnects other people from voice channels in servers where you can move people",
)]
impl Plugin for DisconnectUser {
   async fn init() -> Result<(), String> {
      let mut hooks = Vec::with_capacity(EVENTS.len());
      for (index, event) in (0u32..).zip(EVENTS) {
         let hook = subscribe(READ + index, event, Filter { channel: None, guild: None, author: None })
            .map_err(|err| err.name().to_owned())?;
         hooks.push(hook);
      }
      let rows = [row(SET, "Disconnect user"), row(CLEAR, "Stop disconnecting")]
         .into_iter()
         .flatten()
         .collect();
      STATE.with_borrow_mut(|state| {
         state.hooks = hooks;
         state.rows = rows;
      });
      sync_header(&Options::load()).await;
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      if key == OptionsKey::Target {
         sync_header(&options).await;
      }
   }

   async fn ui_event(_tag: u32, event: Event, _place: Place) {
      if matches!(event, Event::Press) {
         set_target(None);
         sync_header(&Options::load()).await;
         toast("Stopped disconnecting them");
      }
   }

   fn menu_action_visible(tag: u32, _target: MenuTarget, id: u64) -> bool {
      let watched = logic::target(&Options::load().target) == Some(id);
      if tag == SET { !watched && current_user() != Some(id) } else { watched }
   }

   async fn menu_action(tag: u32, _child: Option<u32>, _target: MenuTarget, id: u64) {
      if tag == CLEAR {
         set_target(None);
         sync_header(&Options::load()).await;
         toast("Stopped disconnecting them");
         return;
      }
      set_target(Some(id));
      sync_header(&Options::load()).await;
      toast("They will be disconnected when they join voice");
   }

   async fn gateway_event(tag: u32, payload: &Payload) {
      let Some(index) = tag.checked_sub(READ) else {
         return;
      };
      let json = payload.json();
      let moved = STATE.with_borrow_mut(|state| state.tracker.read(index as usize, &json));
      let Some(watched) = logic::target(&Options::load().target) else {
         return;
      };
      for moved in moved {
         let old = moved.old.map(|seat| seat.channel);
         let new = moved.new.map(|seat| seat.channel);
         if moved.guild != 0 && logic::joins(Some(watched), moved.user, old, new) {
            disconnect(moved.guild, moved.user).await;
         }
      }
   }
}
