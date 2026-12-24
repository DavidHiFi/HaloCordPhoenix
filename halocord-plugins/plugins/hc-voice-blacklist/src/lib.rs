mod logic;

use std::cell::{
   Cell,
   RefCell,
};
use std::collections::HashMap;

use logic::{
   Blacklist,
   Entry,
   Recently,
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
      defer,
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
      key = "muteUser",
      title = "Server mute",
      description = "Server-mute blacklisted people in the channel they are blacklisted from",
      default = true
   )]
   mute:       bool,
   #[setting(
      key = "deafenUser",
      title = "Server deafen",
      description = "Server-deafen blacklisted people too",
      default = true
   )]
   deafen:     bool,
   #[setting(
      key = "disconnectUser",
      title = "Disconnect",
      description = "Disconnect blacklisted people from the channel right after the mute and deafen",
      default = true
   )]
   disconnect: bool,
   #[setting(
      key = "monitorSpeed",
      title = "Check interval",
      description = "Milliseconds between blacklist checks. Joins are also caught the moment they happen",
      default = 1000.0
   )]
   interval:   f64,
}

const KEY: &str = "blacklist";
const ROW: u32 = 3;
/// How long one punished join stays punished, in milliseconds.
const QUIET_MS: u64 = 1_000;

struct State {
   hooks:    Vec<Subscription>,
   row:      Option<Row>,
   list:     Blacklist,
   recent:   Recently,
   voice:    HashMap<u64, (u64, u64)>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State {
      hooks: Vec::new(),
      row: None,
      list: Blacklist::default(),
      recent: Recently::default(),
      voice: HashMap::new(),
   });
   static RUN: Cell<u64> = const { Cell::new(0) };
}

fn snowflake(value: &Value) -> Option<u64> {
   value.unsigned().or_else(|| value.text()?.parse().ok())
}

fn field(json: &Value, key: &str) -> Option<u64> {
   json.get(key).and_then(|value| snowflake(&value))
}

fn save() {
   let text = STATE.with_borrow(|state| logic::encode(&state.list));
   if storage::set(KEY, &text).is_err() {
      write(Level::Info, "hc-voice-blacklist: could not save the blacklist");
   }
}

async fn apply(entry: Entry, guild: u64, options: &Options) {
   let already = STATE.with_borrow_mut(|state| state.recent.handled(entry.user, entry.channel, now(), QUIET_MS));
   if already {
      return;
   }
   let body = logic::mute_body(options.mute, options.deafen);
   if body != "{}" {
      let _ = send(Write {
         method: WriteMethod::Patch,
         path:   format!("/guilds/{guild}/members/{}", entry.user),
         body:   Some(body),
      })
      .await;
   }
   if options.disconnect {
      sleep(100).await;
      let _ = send(Write {
         method: WriteMethod::Patch,
         path:   format!("/guilds/{guild}/members/{}", entry.user),
         body:   Some("{\"channel_id\":null}".to_owned()),
      })
      .await;
   }
   write(Level::Info, &format!("Voice Blacklist: acted on {} in {}", entry.user, entry.channel));
}

async fn sweep(options: &Options) {
   let hits = STATE.with_borrow(|state| {
      let states: Vec<(u64, u64, u64)> = state.voice.iter().map(|(user, (guild, channel))| (*user, *guild, *channel)).collect();
      state.list.matching(&states)
   });
   for (entry, guild) in hits {
      apply(entry, guild, options).await;
   }
}

fn place_row() {
   let placed = add_menu_action(
      ROW,
      MenuTarget::User,
      &MenuAction {
         row:         Choice {
            label:  "Toggle this voice channel's blacklist".to_owned(),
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

struct VoiceBlacklist;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway, discord_write],
   description: "Server mutes, deafens and disconnects people blacklisted from a voice channel",
   version: "0.1.0",
   author: "SirPhantom89",
   enabled: false,
   warning: "Server-mutes, deafens and disconnects blacklisted people on your account",
)]
impl Plugin for VoiceBlacklist {
   async fn init() -> Result<(), String> {
      let saved = storage::get(KEY).as_deref().map(logic::decode).unwrap_or_default();
      STATE.with_borrow_mut(|state| state.list = saved);
      let mut hooks = Vec::new();
      for (tag, event) in [(1, Event::VoiceStateUpdate.name()), (2, Event::VoiceStateUpdateBatch.name())] {
         match subscribe(
            tag,
            event,
            Filter { channel: None, guild: None, author: None },
         ) {
            Ok(hook) => hooks.push(hook),
            Err(err) => write(Level::Info, &format!("hc-voice-blacklist: could not watch voice ({})", err.name())),
         }
      }
      if hooks.is_empty() {
         return Err("voice events cannot be watched in this build".to_owned());
      }
      STATE.with_borrow_mut(|state| state.hooks = hooks);
      place_row();
      let run = RUN.get() + 1;
      RUN.set(run);
      defer(0, run);
      Ok(())
   }

   async fn deferred(_tag: u32, run: u64) {
      loop {
         if RUN.get() != run {
            return;
         }
         let options = Options::load();
         sweep(&options).await;
         sleep(logic::interval_ms(options.interval)).await;
      }
   }

   async fn gateway_event(tag: u32, payload: &Payload) {
      let json = payload.json();
      let states: Vec<Value> = if tag == 2 {
         json.get("voice_states").map(|list| list.items()).unwrap_or_default()
      } else {
         vec![json]
      };
      for state in &states {
         let (Some(user), guild) = (field(state, "user_id"), field(state, "guild_id")) else {
            continue;
         };
         match field(state, "channel_id") {
            Some(channel) if guild.is_some() => {
               STATE.with_borrow_mut(|held| {
                  held.voice.insert(user, (guild.unwrap_or(0), channel));
               });
            },
            _ => {
               STATE.with_borrow_mut(|held| {
                  held.voice.remove(&user);
               });
            },
         }
      }
      sweep(&Options::load()).await;
   }

   fn menu_action_visible(_tag: u32, target: MenuTarget, id: u64) -> bool {
      target == MenuTarget::User
         && STATE.with_borrow(|state| {
            state.voice.contains_key(&id) || state.list.entries().iter().any(|entry| entry.user == id)
         })
   }

   fn menu_children(_tag: u32, _target: MenuTarget, _id: u64) -> Vec<Choice> {
      Vec::new()
   }

   async fn menu_action(_tag: u32, _child: Option<u32>, target: MenuTarget, id: u64) {
      if target != MenuTarget::User {
         return;
      }
      let channel = STATE.with_borrow(|state| state.voice.get(&id).map(|(_, channel)| *channel));
      match channel {
         Some(channel) => {
            let added = STATE.with_borrow_mut(|state| state.list.toggle(id, channel));
            save();
            toast(if added {
               "Voice Blacklist: this person is blacklisted from this channel now"
            } else {
               "Voice Blacklist: this person is off this channel's blacklist"
            });
            sweep(&Options::load()).await;
         },
         None => toast("Voice Blacklist: that person is not in a voice channel"),
      }
   }
}
