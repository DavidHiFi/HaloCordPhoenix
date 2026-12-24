mod logic;

use std::cell::RefCell;

use logic::{
   Action,
   Guard,
   Mine,
   Rules,
};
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
   host::{
      current_user,
      now,
   },
   json::Value,
   log::{
      Level,
      write,
   },
   ui::{
      Action as Row,
      Choice,
      MenuAction,
      MenuTarget,
      add_menu_action,
      toast,
   },
   voice,
};
use sunbird_sdk::Event;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "reconnect",
      title = "Reconnect if disconnected",
      description = "Join your pinned channel again when voice drops you out of it",
      default = true
   )]
   reconnect:     bool,
   #[setting(
      key = "autoUnmute",
      title = "Auto-unmute",
      description = "Turn the server mute off when someone server-mutes you",
      default = true
   )]
   auto_unmute:   bool,
   #[setting(
      key = "autoUndeafen",
      title = "Auto-undeafen",
      description = "Turn the server deafen off when someone server-deafens you",
      default = true
   )]
   auto_undeafen: bool,
   #[setting(
      key = "moveToPinned",
      title = "Move back to pinned",
      description = "Return to your pinned channel when someone moves you to another one",
      default = true
   )]
   move_to_pinned: bool,
   #[setting(
      key = "cooldown",
      title = "Wait between actions",
      description = "Seconds to wait after acting before the guard can act again",
      default = 2.0
   )]
   cooldown:      f64,
}

const ROW: u32 = 7;

struct State {
   hooks: Vec<Subscription>,
   row:   Option<Row>,
   guard: Guard,
}

thread_local! {
   static STATE: RefCell<State> = const { RefCell::new(State { hooks: Vec::new(), row: None, guard: Guard::new() }) };
}

fn snowflake(value: &Value) -> Option<u64> {
   value.unsigned().or_else(|| value.text()?.parse().ok())
}

fn field(json: &Value, key: &str) -> Option<u64> {
   json.get(key).and_then(|value| snowflake(&value))
}

fn place_row() {
   let placed = add_menu_action(
      ROW,
      MenuTarget::Channel,
      &MenuAction {
         row:         Choice {
            label:  "Pin to Channel".to_owned(),
            icon:   None,
            danger: false,
         },
         priority:    0,
         conditional: true,
         children:    Vec::new(),
      },
   )
   .ok();
   STATE.with_borrow_mut(|state| state.row = placed);
}

fn rules(options: &Options) -> Rules {
   Rules {
      reconnect:      options.reconnect,
      auto_unmute:    options.auto_unmute,
      auto_undeafen:  options.auto_undeafen,
      move_to_pinned: options.move_to_pinned,
   }
}

async fn patch_member(guild: u64, me: u64, body: &str) {
   let _ = send(Write {
      method: WriteMethod::Patch,
      path:   format!("/guilds/{guild}/members/{me}"),
      body:   Some(body.to_owned()),
   })
   .await;
}

async fn act(actions: Vec<Action>, me: Option<u64>, guiltless_guild: Option<u64>) {
   for action in actions {
      match action {
         Action::Rejoin(channel) | Action::MoveBack(channel) => {
            let guild = guiltless_guild;
            let _ = voice::join(guild, channel).await;
            let note = if matches!(action, Action::Rejoin(_)) {
               "Pin to Voice Channel: you've been reconnected"
            } else {
               "Pin to Voice Channel: you were moved back"
            };
            toast(note);
         },
         Action::Unmute(guild) => {
            if let Some(me) = me {
               patch_member(guild, me, "{\"mute\":false}").await;
               toast("Pin to Voice Channel: unmuted");
            }
         },
         Action::Undeafen(guild) => {
            if let Some(me) = me {
               patch_member(guild, me, "{\"deaf\":false}").await;
               toast("Pin to Voice Channel: undeafened");
            }
         },
      }
   }
}

fn mine_of(json: &Value, me: Option<u64>) -> Option<Mine> {
   if field(json, "user_id") != me {
      return None;
   }
   Some(Mine {
      guild:        field(json, "guild_id"),
      channel:      field(json, "channel_id"),
      server_mute:  json.get("mute").and_then(|value| value.boolean()).unwrap_or(false),
      server_deaf:  json.get("deaf").and_then(|value| value.boolean()).unwrap_or(false),
   })
}

struct PinToVoice;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway, voice, discord_write],
   description: "Right-click a voice channel to pin it, and be put back when moved or dropped",
   version: "0.1.0",
   author: "SirPhantom89",
)]
impl Plugin for PinToVoice {
   async fn init() -> Result<(), String> {
      let all = || Filter { channel: None, guild: None, author: None };
      let mut hooks = Vec::new();
      for (tag, event) in [(1, Event::VoiceStateUpdate.name()), (2, Event::VoiceStateUpdateBatch.name())] {
         match subscribe(tag, event, all()) {
            Ok(hook) => hooks.push(hook),
            Err(err) => write(Level::Info, &format!("hc-pin-to-voice: could not watch voice ({})", err.name())),
         }
      }
      if hooks.is_empty() {
         return Err("voice events cannot be watched in this build".to_owned());
      }
      STATE.with_borrow_mut(|state| state.hooks = hooks);
      place_row();
      Ok(())
   }

   async fn gateway_event(tag: u32, payload: &Payload) {
      let options = Options::load();
      let me = current_user();
      let json = payload.json();
      let events: Vec<Mine> = if tag == 2 {
         json.get("voice_states")
            .map(|list| list.items().iter().filter_map(|one| mine_of(one, me)).collect())
            .unwrap_or_default()
      } else {
         mine_of(&json, me).into_iter().collect()
      };
      let wait = logic::cooldown_ms(options.cooldown);
      let mut pending: Vec<(Vec<Action>, Option<u64>)> = Vec::new();
      for event in events {
         let guild = event.guild;
         let acts = STATE.with_borrow_mut(|state| state.guard.on_mine(event, rules(&options), now(), wait));
         if !acts.is_empty() {
            pending.push((acts, guild));
         }
      }
      for (acts, guild) in pending {
         act(acts, me, guild).await;
      }
   }

   fn menu_action_visible(_tag: u32, target: MenuTarget, _id: u64) -> bool {
      target == MenuTarget::Channel
   }

   fn menu_children(_tag: u32, _target: MenuTarget, _id: u64) -> Vec<Choice> {
      Vec::new()
   }

   async fn menu_action(_tag: u32, _child: Option<u32>, target: MenuTarget, id: u64) {
      if target != MenuTarget::Channel {
         return;
      }
      match get(format!("/channels/{id}")).await {
         Ok(response) if response.status < 300 => {
            let body = Value::parse(&response.body);
            let kind = body.as_ref().and_then(|one| one.get("type")).and_then(|one| one.unsigned()).unwrap_or(0);
            if kind != 2 {
               toast("Pin to Voice Channel: that is not a voice channel");
               return;
            }
            let name = body
               .as_ref()
               .and_then(|one| one.get("name"))
               .and_then(|one| one.text())
               .unwrap_or_else(|| "channel".to_owned());
            let pinned = STATE.with_borrow_mut(|state| {
               state.guard.toggle_pin(id);
               state.guard.pinned()
            });
            match pinned {
               Some(_) => toast(&format!("Pin to Voice Channel: pinned to {name}")),
               None => toast("Pin to Voice Channel: channel unpinned"),
            }
         },
         Ok(_) => toast("Pin to Voice Channel: could not read that channel"),
         Err(err) => toast(&format!("Pin to Voice Channel: {err:?}")),
      }
   }
}
