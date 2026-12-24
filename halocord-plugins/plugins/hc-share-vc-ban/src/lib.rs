mod logic;

use std::cell::RefCell;

use logic::{
   Allowed,
   Rate,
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
      sleep,
   },
   json::Value,
   log::{
      Level,
      write,
   },
   storage,
   ui::{
      Action as Row,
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
      key = "isEnabled",
      title = "Turned on",
      description = "Enable ShareBanPerm plugin",
      default = true
   )]
   enabled:       bool,
   #[setting(
      key = "commandPrefix",
      title = "Command prefix",
      description = "The short word trusted people start a voice ban with, like !vb",
      default = "!vb"
   )]
   prefix:        String,
   #[setting(
      key = "voiceBanCommand",
      title = "Ban command",
      description = "The command posted for them, like !voice-ban. The target's id is added after it",
      default = "!voice-ban"
   )]
   ban_command:   String,
   #[setting(
      key = "delay",
      title = "Wait before posting",
      description = "Milliseconds to wait before posting each ban command",
      default = 1000.0
   )]
   delay:         f64,
   #[setting(
      key = "spamProtectionWindow",
      title = "Rate limit window",
      description = "Seconds trusted people share for the command limit",
      default = 30.0
   )]
   window:        f64,
   #[setting(
      key = "maxCommandsPerWindow",
      title = "Commands per window",
      description = "How many ban commands one person may post inside the window",
      default = 3.0
   )]
   max_commands:  f64,
   #[setting(
      key = "showStatusMessages",
      title = "Say what happens",
      description = "Show short notes when a command posts or is turned away",
      default = true
   )]
   status:        bool,
   #[setting(
      key = "requireVoiceChannel",
      title = "Voice chats only",
      description = "Only accept commands posted in a voice channel's text chat",
      default = true
   )]
   voice_only:    bool,
}

const KEY: &str = "allowed";
const ROW: u32 = 5;

struct State {
   hooks:   Vec<Subscription>,
   row:     Option<Row>,
   allowed: Allowed,
   rate:    Rate,
   queue:   Vec<(u64, String)>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State {
      hooks: Vec::new(),
      row: None,
      allowed: Allowed::default(),
      rate: Rate::default(),
      queue: Vec::new(),
   });
}

fn snowflake(value: &Value) -> Option<u64> {
   value.unsigned().or_else(|| value.text()?.parse().ok())
}

fn field(json: &Value, key: &str) -> Option<u64> {
   json.get(key).and_then(|value| snowflake(&value))
}

fn save() {
   let text = STATE.with_borrow(|state| state.allowed.encode());
   if storage::set(KEY, &text).is_err() {
      write(Level::Info, "hc-share-vc-ban: could not save the trusted people");
   }
}

fn say(enabled: bool, text: &str) {
   if enabled {
      toast(text);
   }
}

async fn drain(options: &Options) {
   loop {
      let next = STATE.with_borrow_mut(|state| {
         if state.queue.is_empty() {
            None
         } else {
            Some(state.queue.remove(0))
         }
      });
      let Some((channel, command)) = next else {
         return;
      };
      let body = format!("{{\"content\":{},\"tts\":false,\"flags\":0}}", logic::quoted(&command));
      match send(Write {
         method: WriteMethod::Post,
         path:   format!("/channels/{channel}/messages"),
         body:   Some(body),
      })
      .await
      {
         Ok(reply) if reply.status < 300 => say(options.status, &format!("Share VC Ban: posted {command}")),
         Ok(reply) => write(Level::Warn, &format!("hc-share-vc-ban: posting said {}", reply.status)),
         Err(err) => write(Level::Warn, &format!("hc-share-vc-ban: posting failed: {err:?}")),
      }
      let wait = logic::seconds_ms(options.delay, 500.0, 10_000.0) + 200 + (now() % 500);
      sleep(u32::try_from(wait.min(u32::MAX as u64)).unwrap_or(1_000)).await;
   }
}

fn place_row() {
   let placed = add_menu_action(
      ROW,
      MenuTarget::User,
      &MenuAction {
         row:         Choice {
            label:  "Share Ban Permission".to_owned(),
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

struct ShareVcBan;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway, discord_write],
   description: "Lets people you trust post a voice ban command with one short message",
   version: "0.2.0",
   author: "SirPhantom89",
   enabled: false,
   warning: "Posts a ban command on your account for each trusted person's command",
)]
impl Plugin for ShareVcBan {
   async fn init() -> Result<(), String> {
      let saved = storage::get(KEY).as_deref().map(Allowed::decode).unwrap_or_default();
      STATE.with_borrow_mut(|state| state.allowed = saved);
      let hook = subscribe(
         0,
         Event::MessageCreate.name(),
         Filter { channel: None, guild: None, author: None },
      )
      .map_err(|err| format!("message watch: {}", err.name()))?;
      STATE.with_borrow_mut(|state| state.hooks = vec![hook]);
      place_row();
      Ok(())
   }

   async fn gateway_event(_tag: u32, payload: &Payload) {
      let options = Options::load();
      if !options.enabled {
         return;
      }
      let me = current_user();
      let json = payload.json();
      let Some(author) = json.get("author").and_then(|one| field(&one, "id")) else {
         return;
      };
      let bot = json.get("author").and_then(|one| one.get("bot")).and_then(|one| one.boolean()).unwrap_or(false);
      let kind = json.get("type").and_then(|one| one.unsigned()).unwrap_or(1);
      let content = json.get("content").and_then(|one| one.text()).unwrap_or_default();
      if bot || kind != 0 || content.trim().is_empty() {
         return;
      }
      let trusted = STATE.with_borrow(|state| state.allowed.has(author));
      if !trusted || Some(author) == me {
         return;
      }
      let Some(channel) = field(&json, "channel_id") else {
         return;
      };
      if options.voice_only {
         let ok = match get(format!("/channels/{channel}")).await {
            Ok(reply) if reply.status < 300 => {
               let body = Value::parse(&reply.body);
               let is_voice = body.as_ref().and_then(|one| one.get("type")).and_then(|one| one.unsigned()) == Some(2);
               let has_parent = body.as_ref().and_then(|one| one.get("parent_id")).is_some_and(|one| snowflake(&one).is_some());
               is_voice || has_parent
            },
            _ => false,
         };
         if !ok {
            say(options.status, "Share VC Ban: voice ban commands only work in voice channel text chats");
            return;
         }
      }
      let Some(target) = logic::target(&content, &options.prefix) else {
         if content.trim_start().starts_with(options.prefix.trim()) {
            say(options.status, &format!("Share VC Ban: usage is {} <user id>", options.prefix.trim()));
         }
         return;
      };
      #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped first")]
      let max = options.max_commands.clamp(1.0, 10.0) as u32;
      let may = STATE.with_borrow_mut(|state| state.rate.try_run(author, now(), options.window, max));
      if !may {
         let left = STATE.with_borrow(|state| state.rate.cooldown_secs(author, now(), options.window));
         say(options.status, &format!("Share VC Ban: rate limited, {left} seconds left"));
         return;
      }
      let command = format!("{} {target}", options.ban_command.trim());
      STATE.with_borrow_mut(|state| state.queue.push((channel, command.clone())));
      say(options.status, &format!("Share VC Ban: posting {command} for {target}"));
      drain(&options).await;
   }

   fn menu_action_visible(_tag: u32, target: MenuTarget, id: u64) -> bool {
      target == MenuTarget::User && Options::load().enabled && current_user().is_some_and(|me| me != id)
   }

   fn menu_children(_tag: u32, _target: MenuTarget, _id: u64) -> Vec<Choice> {
      Vec::new()
   }

   async fn menu_action(_tag: u32, _child: Option<u32>, target: MenuTarget, id: u64) {
      if target != MenuTarget::User || current_user().is_none_or(|me| me == id) {
         return;
      }
      let now_trusted = STATE.with_borrow_mut(|state| state.allowed.toggle(id));
      save();
      say(
         Options::load().status,
         if now_trusted { "Granted voice ban permission" } else { "Removed voice ban permission" },
      );
   }
}
