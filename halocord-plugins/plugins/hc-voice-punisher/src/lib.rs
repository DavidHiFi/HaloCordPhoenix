mod logic;

use std::cell::RefCell;

use logic::Tracker;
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
      now,
      sleep,
   },
   json::Value,
   log::{
      Level,
      write,
   },
   ui::toast,
};
use sunbird_sdk::Event;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "targetChannelId",
      title = "Channel to watch",
      description = "Voice channel id to watch. Leave empty to watch the voice channel you are in now",
      default = ""
   )]
   target:        String,
   #[setting(
      key = "joinThreshold",
      title = "Joins before a ban",
      description = "How many times someone may join the watched channel inside the reset time before the ban command posts",
      default = 3.0
   )]
   threshold:     f64,
   #[setting(
      key = "resetTimeMinutes",
      title = "Reset time",
      description = "Minutes before the join count starts again",
      default = 1.0
   )]
   reset_minutes: f64,
   #[setting(
      key = "banCommand",
      title = "Ban command",
      description = "The command message posted to ban, like !voice-ban. The person's id is added after it",
      default = "!voice-ban"
   )]
   ban_command:   String,
   #[setting(
      key = "silentDelete",
      title = "Delete the command after",
      description = "Delete each ban command message once it has done its work",
      default = true
   )]
   silent_delete: bool,
   #[setting(
      key = "deleteDelay",
      title = "Wait before deleting",
      description = "Seconds to wait before deleting the ban command message",
      default = 1.5
   )]
   delete_delay:  f64,
}

struct State {
   hooks: Vec<Subscription>,
   tracker: Tracker,
   mine: Option<u64>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State { hooks: Vec::new(), tracker: Tracker::new(), mine: None });
}

fn snowflake(value: &Value) -> Option<u64> {
   value.unsigned().or_else(|| value.text()?.parse().ok())
}

fn field(json: &Value, key: &str) -> Option<u64> {
   json.get(key).and_then(|value| snowflake(&value))
}

async fn post_ban(channel: u64, user: u64, options: &Options) {
   let wait = STATE.with_borrow(|state| state.tracker.ban_wait_ms(now()));
   if wait > 0 {
      sleep(u32::try_from(wait.min(u32::MAX as u64)).unwrap_or(2_000)).await;
   }
   let body = logic::ban_body(&options.ban_command, user);
   let nonce = format!("p09{}", now());
   let sent = send(Write {
      method: WriteMethod::Post,
      path:   format!("/channels/{channel}/messages"),
      body:   Some(format!("{{\"content\":{},\"nonce\":{}}}", logic::quoted(&body), logic::quoted(&nonce))),
   })
   .await;
   match sent {
      Ok(reply) if reply.status < 300 => {
         toast(&format!("Voice Spam Ban: posted the ban command for {user}"));
         if options.silent_delete {
            let id = Value::parse(&reply.body).and_then(|one| one.get("id")).and_then(|value| snowflake(&value));
            if let Some(id) = id {
               sleep(u32::try_from(logic::seconds_ms(options.delete_delay, 0.0, 30.0)).unwrap_or(1_500)).await;
               let _ = send(Write {
                  method: WriteMethod::Delete,
                  path:   format!("/channels/{channel}/messages/{id}"),
                  body:   None,
               })
               .await;
            }
         }
      },
      Ok(reply) => write(Level::Warn, &format!("hc-voice-punisher: ban post said {}", reply.status)),
      Err(err) => write(Level::Warn, &format!("hc-voice-punisher: ban post failed: {err:?}")),
   }
}

struct VoicePunisher;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway, discord_write],
   description: "Posts your ban command when someone keeps rejoining a voice channel",
   version: "0.1.0",
   author: "dot",
   enabled: false,
   warning: "Posts a ban command message on your account when someone trips the join count",
)]
impl Plugin for VoicePunisher {
   async fn init() -> Result<(), String> {
      let mut hooks = Vec::new();
      for (tag, event) in [(1, Event::VoiceStateUpdate.name()), (2, Event::VoiceStateUpdateBatch.name())] {
         match subscribe(
            tag,
            event,
            Filter { channel: None, guild: None, author: None },
         ) {
            Ok(hook) => hooks.push(hook),
            Err(err) => write(Level::Info, &format!("hc-voice-punisher: could not watch voice ({})", err.name())),
         }
      }
      if hooks.is_empty() {
         return Err("voice events cannot be watched in this build".to_owned());
      }
      STATE.with_borrow_mut(|state| state.hooks = hooks);
      Ok(())
   }

   async fn gateway_event(tag: u32, payload: &Payload) {
      let options = Options::load();
      let me = current_user();
      let json = payload.json();
      let states: Vec<Value> = if tag == 2 {
         json.get("voice_states").map(|list| list.items()).unwrap_or_default()
      } else {
         vec![json]
      };
      let target: Option<u64> = options.target.trim().parse().ok();
      let mut to_ban: Vec<u64> = Vec::new();
      for state in &states {
         let user = field(state, "user_id");
         let channel = field(state, "channel_id");
         let old = field(state, "old_channel_id");
         if user == me {
            STATE.with_borrow_mut(|held| held.mine = channel);
            continue;
         }
         let Some(user) = user else { continue };
         let watched = target.or_else(|| STATE.with_borrow(|held| held.mine));
         let Some(watched) = watched else { continue };
         if channel != Some(watched) || old == Some(watched) {
            continue;
         }
         let threshold = {
            #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped first")]
            let value = options.threshold.clamp(1.0, 100.0) as u32;
            value
         };
         let reset_ms = logic::seconds_ms(options.reset_minutes.min(60.0) * 60.0, 1.0, 3_600_000.0);
         let hit = STATE.with_borrow_mut(|held| held.tracker.on_join(user, now(), threshold, reset_ms));
         if hit {
            to_ban.push(user);
         }
      }
      if let Some(watched) = target.or_else(|| STATE.with_borrow(|held| held.mine)) {
         for user in to_ban {
            post_ban(watched, user, &options).await;
         }
      }
   }
}
