//! Custom Idle (Vencord's CustomIdle): sets how long before Discord goes idle, or turns auto-idle
//! off, and can keep you idle when you come back until you press "Exit idle".
//!
//! The plugin keeps the idle state itself: it watches the time since your last input, tells the
//! client to go idle or online through its own `set_idle` command, and corrects any presence the
//! client's own 10 minute timer sends that disagrees.

mod logic;

use std::cell::{
   Cell,
   RefCell,
};

use exports::sunbird::plugin::{
   gateway_send_handler::Verdict,
   ui_handler::Event,
};
use logic::Presence;
use sunbird::plugin::{
   discord_write::command,
   gateway_send::{
      SendHook,
      intercept,
   },
   host::{
      defer,
      now,
      sleep,
   },
   json::Value,
   log::{
      Level,
      write,
   },
   types::{
      Icon,
      Place,
   },
   ui::{
      Panel,
      PanelButton,
      UserPanel,
      add_user_panel,
      seconds_since_input,
   },
};
use sunbird_sdk::SendOp;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "idleTimeout",
      title = "Idle timeout",
      description = "Minutes before Discord goes idle (0 to disable auto-idle)",
      default = 10.0
   )]
   idle_timeout:   f64,
   #[setting(
      key = "remainInIdle",
      title = "Remain in idle",
      description = "When you come back to Discord, remain idle until you confirm you want to go online",
      default = true
   )]
   remain_in_idle: bool,
}

const SEND: u32 = 1;
const LOOP: u32 = 2;
const EXIT: u32 = 3;
const STAY: u32 = 4;

#[derive(Default)]
struct State {
   _send:  Option<SendHook>,
   /// Whether the plugin holds you idle.
   idle:   bool,
   /// Back at the keyboard but kept idle until "Exit idle".
   held:   bool,
   /// The status you picked yourself, read from what the client sends.
   chosen: Option<String>,
   notice: Option<UserPanel>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
   /// Bumped to stop the running timer loop, as when the timeout changes.
   static RUN: Cell<u64> = const { Cell::new(0) };
}

async fn run(name: &str, args: &str) {
   if let Err(err) = command(name.to_owned(), args.to_owned()).await {
      write(Level::Warn, &format!("hc-custom-idle: {name}: {err}"));
   }
}

/// Moves the client to `idle` and sends the presence again, so the intercept can shape it.
async fn set_idle(idle: bool) {
   STATE.with_borrow_mut(|state| state.idle = idle);
   run("set_idle", &format!("{{\"idle\":{idle}}}")).await;
   run("publish_presence", "{}").await;
}

fn welcome() -> Panel {
   Panel {
      image:    None,
      title:    "Welcome back!".to_owned(),
      subtitle: "Click the button to go online.\nClick the X to stay idle until reload.".to_owned(),
      progress: None,
      buttons:  vec![
         PanelButton {
            tag:    EXIT,
            label:  "Exit idle".to_owned(),
            icon:   None,
            active: true,
         },
         PanelButton {
            tag:    STAY,
            label:  "Stay idle".to_owned(),
            icon:   Some(Icon::Mana("XSmall".to_owned())),
            active: false,
         },
      ],
   }
}

async fn back() {
   if !Options::load().remain_in_idle {
      set_idle(false).await;
      return;
   }
   let notice = add_user_panel(Some(&welcome()))
      .map_err(|err| write(Level::Warn, &format!("hc-custom-idle: no notice: {}", err.name())))
      .ok();
   STATE.with_borrow_mut(|state| {
      state.held = true;
      state.notice = notice;
   });
}

fn since_input() -> u64 {
   seconds_since_input().unwrap_or(0)
}

/// Goes idle after the timeout and notices the return, until `RUN` moves on from `run_id`.
async fn timer(run_id: u64) {
   loop {
      if RUN.get() != run_id {
         return;
      }
      let (idle, held) = STATE.with_borrow(|state| (state.idle, state.held));
      if held {
         return;
      }
      if idle {
         if logic::came_back(since_input()) {
            back().await;
            if STATE.with_borrow(|state| state.held) {
               return;
            }
         }
         sleep(u32::try_from(logic::BACK_CHECK * 1000).unwrap_or(u32::MAX)).await;
         continue;
      }
      let Some(timeout) = logic::timeout_secs(Options::load().idle_timeout) else {
         return;
      };
      match logic::online_step(timeout, since_input()) {
         None => set_idle(true).await,
         Some(wait) => sleep(u32::try_from(wait * 1000).unwrap_or(u32::MAX)).await,
      }
   }
}

fn restart_timer() {
   RUN.set(RUN.get() + 1);
   defer(LOOP, RUN.get());
}

fn shaped(d: &str) -> Option<String> {
   let json = Value::parse(d)?;
   let sent = Presence {
      status: json.get("status")?.text()?,
      afk:    json.get("afk").and_then(|afk| afk.boolean()).unwrap_or(false),
   };
   let fixed = STATE.with_borrow_mut(|state| {
      if let Some(chosen) = logic::chosen(&sent) {
         state.chosen = Some(chosen.to_owned());
      }
      let chosen = state.chosen.as_deref().unwrap_or("online");
      logic::fix(&sent, state.idle, chosen)
   })?;
   json.set("status", &format!("\"{}\"", fixed.status));
   json.set("afk", &fixed.afk.to_string());
   json.set("since", &if fixed.afk { now().to_string() } else { "0".to_owned() });
   Some(json.to_text())
}

struct CustomIdle;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway_send, discord_write],
   enabled: false,
   description: "Allows you to set the time before Discord goes idle (or disable auto-idle)",
   version: "0.1.0",
   author: "HaloCord (from Vencord's CustomIdle by newwares)",
)]
impl Plugin for CustomIdle {
   async fn init() -> Result<(), String> {
      let send = intercept(SEND, SendOp::PresenceUpdate.op()).map_err(|err| format!("{err:?}"))?;
      STATE.with_borrow_mut(|state| state._send = Some(send));
      restart_timer();
      Ok(())
   }

   fn gateway_send(_tag: u32, op: u32, d: String) -> Verdict {
      if op != SendOp::PresenceUpdate.op() {
         return Verdict::Keep;
      }
      shaped(&d).map_or(Verdict::Keep, Verdict::Replace)
   }

   async fn deferred(tag: u32, id: u64) {
      if tag == LOOP {
         timer(id).await;
      }
   }

   async fn setting_changed(_key: OptionsKey, _options: Options) {
      restart_timer();
   }

   async fn ui_event(tag: u32, event: Event, _place: Place) {
      if !matches!(event, Event::Press) {
         return;
      }
      match tag {
         EXIT => {
            STATE.with_borrow_mut(|state| {
               state.held = false;
               state.notice = None;
            });
            set_idle(false).await;
            restart_timer();
         },
         STAY => STATE.with_borrow_mut(|state| state.notice = None),
         _ => {},
      }
   }
}
