//! Mimic Troll (TestCord's mimicTroll): copy a person's messages into the chat
//! as you, after a delay, with the original's content filter in front.
//!
//! Right-click a person to start or stop mimicking them. Their messages are
//! re-sent from your account after the delay setting. Blocked content is not
//! copied; the blocked-response setting is sent instead. It starts switched off
//! because it sends messages as you.

mod logic;

use std::{
   cell::RefCell,
   collections::{
      HashMap,
      HashSet,
      VecDeque,
   },
};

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
      defer,
      now,
      sleep,
   },
   json::Value,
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
      toast,
   },
};
use sunbird_sdk::Event;

const PROCESSED_MOST: usize = 5000;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "isEnabled",
      title = "Mimic on",
      description = "Copy mimicked people's messages. Turning this off also clears the waiting queue",
      default = true
   )]
   on:                bool,
   #[setting(
      key = "delay",
      title = "Delay (ms)",
      description = "How long to wait before sending each copied message (500 to 10000)",
      default = 1000.0
   )]
   delay:             f64,
   #[setting(
      key = "messageTemplate",
      title = "Message template",
      description = "The copied words go where {mimic} is written",
      default = "{mimic}"
   )]
   template:          String,
   #[setting(
      key = "showMimicStatus",
      title = "Say when it changes",
      description = "Show a short note when mimicking starts or stops for someone",
      default = true
   )]
   status:            bool,
   #[setting(
      key = "customBlockedWords",
      title = "Extra blocked words",
      description = "More words to block, split by commas, on top of the built-in list",
      default = ""
   )]
   custom:            String,
   #[setting(
      key = "blockedResponse",
      title = "Blocked reply",
      description = "Sent instead when a copied message holds blocked words",
      default = "Nice try buddy"
   )]
   blocked_response:  String,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Mimic,
   Unmimic,
   Send,
   Messages,
}

#[derive(Default)]
struct State {
   hooks:     Vec<Subscription>,
   rows:      Vec<Action>,
   me:        Option<u64>,
   targets:   HashSet<u64>,
   names:     HashMap<u64, String>,
   processed: Vec<u64>,
   queue:     VecDeque<(u64, String)>,
   sending:   bool,
   dice:      u64,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

fn id(json: &Value, key: &str) -> Option<u64> {
   let value = json.get(key)?;
   value.unsigned().or_else(|| value.text()?.parse().ok())
}

fn name_of(user: u64) -> String {
   STATE
      .with_borrow(|state| state.names.get(&user).cloned())
      .unwrap_or_else(|| format!("User {user}"))
}

fn custom_words(options: &Options) -> Vec<String> {
   options.custom.split(',').map(|word| word.trim().to_owned()).filter(|word| !word.is_empty()).collect()
}

fn rows() -> Result<(), String> {
   let row = |label: &str| MenuAction {
      row:         Choice { label: label.to_owned(), icon: None, danger: false },
      priority:    0,
      conditional: true,
      children:    Vec::new(),
   };
   let menu = |err: sunbird::plugin::ui::UiError| format!("menu row: {}", err.name());
   let placed = vec![
      add_menu_action(Hook::Mimic.into(), MenuTarget::User, &row("Mimic this person (filtered)")).map_err(menu)?,
      add_menu_action(Hook::Unmimic.into(), MenuTarget::User, &row("Stop mimicking this person")).map_err(menu)?,
   ];
   STATE.with_borrow_mut(|state| state.rows = placed);
   Ok(())
}

async fn pump() {
   let busy = STATE.with_borrow_mut(|state| {
      let busy = state.sending;
      state.sending = true;
      busy
   });
   if busy {
      return;
   }
   loop {
      let item = STATE.with_borrow_mut(|state| state.queue.pop_front());
      let Some((channel, content)) = item else {
         STATE.with_borrow_mut(|state| state.sending = false);
         return;
      };
      let options = Options::load();
      sleep(u32::try_from(logic::delay_ms(options.delay)).unwrap_or(1000)).await;
      let request = Write {
         method: WriteMethod::Post,
         path:   format!("/channels/{channel}/messages"),
         body:   Some(format!("{{\"content\":{}}}", logic::quoted(&content))),
      };
      if let Err(err) = send(request).await {
         write(Level::Warn, &format!("mimic-troll: could not send: {}", err.name()));
      }
      let extra = STATE.with_borrow_mut(|state| {
         state.dice = state.dice.wrapping_mul(0x5851_F42D_4C18_6F8B).wrapping_add(0x1405_7B7E_F767_814F);
         200 + (state.dice >> 33) % 500
      });
      sleep(u32::try_from(extra).unwrap_or(200)).await;
   }
}

fn kick() {
   defer(Hook::Send.into(), 0);
}

struct MimicTroll;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway, discord_write],
   enabled: false,
   warning: "Sends messages as you, copying another person's messages after a delay",
   description: "Right-click a person to copy their messages into chat as you, with a content filter",
   version: "0.1.0",
   author: "HaloCord (from TestCord's MimicTroll by dot and x2b)",
   tags: Hook,
)]
impl Plugin for MimicTroll {
   async fn init() -> Result<(), String> {
      STATE.with_borrow_mut(|state| {
         state.me = current_user();
         state.dice = now();
      });
      let all = Filter { channel: None, guild: None, author: None };
      let hook = subscribe(Hook::Messages.into(), Event::MessageCreate.name(), all).map_err(|err| err.name().to_owned())?;
      STATE.with_borrow_mut(|state| state.hooks = vec![hook]);
      rows()
   }

   async fn setting_changed(key: OptionsKey, _options: Options) {
      if key == OptionsKey::On {
         STATE.with_borrow_mut(|state| state.queue.clear());
      }
   }

   async fn deferred(tag: Hook, _id: u64) {
      if tag == Hook::Send {
         pump().await;
      }
   }

   fn menu_action_visible(tag: Hook, target: MenuTarget, user: u64) -> bool {
      if target != MenuTarget::User {
         return false;
      }
      let (me, active) = STATE.with_borrow(|state| (state.me, state.targets.contains(&user)));
      if me == Some(user) {
         return false;
      }
      match tag {
         Hook::Mimic => !active,
         Hook::Unmimic => active,
         Hook::Send | Hook::Messages => false,
      }
   }

   async fn menu_action(tag: Hook, _child: Option<u32>, target: MenuTarget, user: u64) {
      if target != MenuTarget::User {
         return;
      }
      let options = Options::load();
      match tag {
         Hook::Mimic => {
            STATE.with_borrow_mut(|state| {
               state.targets.insert(user);
            });
            if options.status {
               toast(&format!("Started mimicking {} with content filtering", name_of(user)));
            }
         },
         Hook::Unmimic => {
            STATE.with_borrow_mut(|state| {
               state.targets.remove(&user);
            });
            if options.status {
               toast(&format!("Stopped mimicking {}", name_of(user)));
            }
         },
         Hook::Send | Hook::Messages => {},
      }
   }

   async fn gateway_event(tag: Hook, payload: &Payload) {
      if tag != Hook::Messages {
         return;
      }
      let options = Options::load();
      if !options.on {
         return;
      }
      let json = payload.json();
      let Some(author) = json.get("author") else { return };
      let Some(user) = id(&author, "id") else { return };
      let username = author
         .get("global_name")
         .and_then(|name| name.text())
         .filter(|name| !name.is_empty())
         .or_else(|| author.get("username").and_then(|name| name.text()));
      if let Some(username) = username {
         STATE.with_borrow_mut(|state| {
            state.names.insert(user, username.to_owned());
         });
      }
      let active = STATE.with_borrow(|state| state.targets.contains(&user));
      if !active {
         return;
      }
      let bot = author.get("bot").and_then(|bot| bot.boolean()).unwrap_or(false);
      if bot || json.get("type").and_then(|kind| kind.unsigned()).is_some_and(|kind| kind != 0) {
         return;
      }
      let content = payload.content().unwrap_or_default();
      if content.trim().is_empty() {
         return;
      }
      let Some(message) = id(&json, "id") else { return };
      let dup = STATE.with_borrow_mut(|state| logic::remember(&mut state.processed, message, PROCESSED_MOST));
      if dup {
         return;
      }
      let Some(channel) = id(&json, "channel_id") else { return };
      let custom = custom_words(&options);
      let outgoing = if logic::contains_blocked(&content, &custom) {
         options.blocked_response.clone()
      } else {
         logic::templated(&options.template, &content)
      };
      STATE.with_borrow_mut(|state| state.queue.push_back((channel, outgoing)));
      kick();
   }
}
