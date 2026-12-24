mod logic;

use std::cell::RefCell;

use logic::Step;
use sunbird::plugin::{
   discord::get,
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   gateway::{
      Filter,
      GatewayError,
      Payload,
      Subscription,
      subscribe,
   },
   host::{
      current_user,
      defer,
   },
   json::{
      Kind,
      Value,
   },
   log::{
      Level,
      write,
   },
   storage,
};
use sunbird_sdk::Event;

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Status {
   #[choice(value = "online", label = "Online")]
   Online,
   #[choice(value = "idle", label = "Idle")]
   Idle,
   #[choice(value = "dnd", label = "Do Not Disturb")]
   Dnd,
   #[choice(value = "invisible", label = "Invisible")]
   Invisible,
}

impl Status {
   fn value(self) -> &'static str {
      match self {
         Self::Online => "online",
         Self::Idle => "idle",
         Self::Dnd => "dnd",
         Self::Invisible => "invisible",
      }
   }
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "statusToSet",
      title = "Status in a call",
      description = "Status to set while in a voice channel.",
      default = Status::Dnd
   )]
   status_to_set:    Status,
   #[setting(
      key = "restoreOnLeave",
      title = "Put it back after",
      description = "Set your old status again when you leave the voice channel",
      default = true
   )]
   restore_on_leave: bool,
}

/// The status you had before the call, kept on disk so a restart mid-call can
/// still put it back.
const SAVED: &str = "saved";

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Ready,
   Voice,
   ChannelStatus,
   Apply,
}

#[derive(Default)]
struct State {
   me:       Option<u64>,
   in_voice: bool,
   busy:     bool,
   again:    bool,
   hooks:    Vec<Subscription>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

fn id(json: &Value, key: &str) -> Option<u64> {
   let value = json.get(key)?;
   value
      .text()
      .and_then(|text| text.parse().ok())
      .or_else(|| value.unsigned())
}

fn items(json: &Value, key: &str) -> Vec<Value> {
   json
      .get(key)
      .filter(|list| list.kind() == Kind::Array)
      .map(|list| list.items())
      .unwrap_or_default()
}

fn has_channel(state: &Value) -> bool {
   state
      .get("channel_id")
      .is_some_and(|channel| channel.kind() != Kind::Null)
}

fn saved() -> Option<String> {
   Value::parse(&storage::get(SAVED)?)?
      .text()
      .filter(|saved| logic::valid(saved))
}

/// Your status as the account's settings hold it.
async fn current() -> Option<String> {
   let response = get("/users/@me/settings".to_owned()).await.ok()?;
   if response.status != 200 {
      write(
         Level::Warn,
         &format!("could not read your status ({})", response.status),
      );
      return None;
   }
   Value::parse(&response.body)?.get("status")?.text()
}

async fn put(status: &str) -> bool {
   let body = format!("{{\"status\":{}}}", hcs_logic::json::string(status));
   let request = Write {
      method: WriteMethod::Patch,
      path:   "/users/@me/settings".to_owned(),
      body:   Some(body),
   };
   match send(request).await {
      Ok(response) if (200..300).contains(&response.status) => true,
      Ok(response) => {
         write(
            Level::Warn,
            &format!("Discord would not set the status ({})", response.status),
         );
         false
      },
      Err(err) => {
         write(
            Level::Warn,
            &format!("could not set the status: {}", err.name()),
         );
         false
      },
   }
}

/// Brings your status in line with whether you are in a call. One run at a
/// time, so a burst of voice events makes at most one more pass.
async fn apply() {
   let running = STATE.with_borrow_mut(|state| {
      state.again = true;
      std::mem::replace(&mut state.busy, true)
   });
   if running {
      return;
   }
   while STATE.with_borrow_mut(|state| std::mem::take(&mut state.again)) {
      let Some(now) = current().await else { continue };
      let options = Options::load();
      let in_voice = STATE.with_borrow(|state| state.in_voice);
      let saved = saved();
      let target = options.status_to_set.value();
      match logic::step(
         in_voice,
         &now,
         target,
         saved.as_deref(),
         options.restore_on_leave,
      ) {
         Step::Set { status, saved } => {
            if put(&status).await
               && let Err(err) = storage::set(SAVED, &hcs_logic::json::string(&saved))
            {
               write(
                  Level::Warn,
                  &format!("could not keep your old status: {}", err.name()),
               );
            }
         },
         Step::Restore(status) => {
            if put(&status).await {
               storage::delete(SAVED);
            }
         },
         Step::Forget => storage::delete(SAVED),
         Step::Nothing => {},
      }
   }
   STATE.with_borrow_mut(|state| state.busy = false);
}

struct StatusWhileActive;

#[sunbird_sdk::plugin(
   settings: Options,
   tags: Hook,
   grants: [gateway, discord_read, discord_write],
   enabled: false,
   warning: "Changes your online status when you join or leave a voice channel",
   description: "Automatically updates your online status when in a voice channel.",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for StatusWhileActive {
   async fn init() -> Result<(), String> {
      let all = || {
         Filter {
            channel: None,
            guild:   None,
            author:  None,
         }
      };
      let gateway = |err: GatewayError| err.name().to_owned();
      let mut hooks = vec![
         subscribe(Hook::Ready.into(), Event::Ready.name(), all()).map_err(gateway)?,
         subscribe(Hook::Voice.into(), Event::VoiceStateUpdate.name(), all()).map_err(gateway)?,
      ];
      match subscribe(
         Hook::ChannelStatus.into(),
         "VOICE_CHANNEL_STATUS_UPDATE",
         all(),
      ) {
         Ok(hook) => hooks.push(hook),
         Err(err) => {
            write(
               Level::Warn,
               &format!("VOICE_CHANNEL_STATUS_UPDATE: {}", err.name()),
            )
         },
      }
      STATE.with_borrow_mut(|state| {
         state.me = current_user();
         state.hooks = hooks;
      });
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, _settings: Options) {
      if STATE.with_borrow(|state| state.in_voice) {
         apply().await;
      }
   }

   async fn gateway_event(tag: Hook, payload: &Payload) {
      let json = payload.json();
      let changed = STATE.with_borrow_mut(|state| {
         match tag {
            Hook::Ready => {
               state.me = json
                  .get("user")
                  .and_then(|user| id(&user, "id"))
                  .or(state.me);
               let me = state.me;
               state.in_voice = items(&json, "guilds").iter().any(|guild| {
                  items(guild, "voice_states")
                     .iter()
                     .any(|voice| id(voice, "user_id") == me && has_channel(voice))
               });
               // Out of a call with a status still kept means Discord closed
               // mid-call.
               !state.in_voice && saved().is_some()
            },
            Hook::Voice => {
               if state.me.is_none() || id(&json, "user_id") != state.me {
                  return false;
               }
               state.in_voice = has_channel(&json);
               true
            },
            Hook::ChannelStatus => state.in_voice,
            Hook::Apply => false,
         }
      });
      if changed {
         defer(Hook::Apply.into(), 0);
      }
   }

   async fn deferred(tag: Hook, _id: u64) {
      if tag == Hook::Apply {
         apply().await;
      }
   }
}
