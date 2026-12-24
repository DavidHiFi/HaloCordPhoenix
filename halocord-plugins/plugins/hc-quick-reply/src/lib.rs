mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler::Event as UiEvent;
use sunbird::plugin::{
   discord::get,
   discord_write::command,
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
   json::{
      Kind,
      Value,
   },
   log::{
      Level,
      write,
   },
   stores::{
      Cell,
      sql,
   },
   types::Place,
   ui::{
      Mounted,
      Shortcut,
      add_shortcut,
      current_place,
      toast,
   },
};
use sunbird_sdk::Event;

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Mention {
   #[choice(
      value = "follow",
      label = "Follow the No Reply Mention plugin if it is enabled"
   )]
   Follow,
   #[choice(value = "enabled", label = "Enabled")]
   Enabled,
   #[choice(value = "disabled", label = "Disabled")]
   Disabled,
}

impl Mention {
   /// Whether a quick reply pings its author. Follow matches the Enabled
   /// choice here: Sunbird has no No Reply Mention plugin to follow yet.
   const fn pings(self) -> bool {
      matches!(self, Self::Follow | Self::Enabled)
   }
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "shouldMention",
      title = "Ping the author by default",
      description = "Whether a quick reply mentions the person replied to",
      default = Mention::Follow
   )]
   mention:     Mention,
   #[setting(
      key = "ignoreBlockedAndIgnored",
      title = "Skip blocked and ignored people",
      description = "Pass over messages by people you blocked or ignored when stepping",
      default = true
   )]
   skip_hidden: bool,
   #[setting(
      key = "replyUpKeys",
      title = "Older message keys",
      description = "Reply to the next older message. Needs Ctrl or Alt. Empty turns it off",
      default = "ctrl+up"
   )]
   up_keys:     String,
   #[setting(
      key = "replyDownKeys",
      title = "Newer message keys",
      description = "Reply to the next newer message. Needs Ctrl or Alt. Empty turns it off",
      default = "ctrl+down"
   )]
   down_keys:   String,
}

const UP: u32 = 1;
const DOWN: u32 = 2;
const READ: u32 = 100;
/// The SEND_MESSAGES permission bit in a channel's permissions.
const SEND_MESSAGES: u64 = 1 << 11;

struct State {
   hooks:    Vec<Subscription>,
   up:       Option<Mounted>,
   down:     Option<Mounted>,
   reply_to: Option<u64>,
   channel:  Option<u64>,
   hidden:   Vec<u64>,
   stepping: bool,
   checked:  Option<(u64, u64)>,
}

thread_local! {
   static STATE: RefCell<State> = const { RefCell::new(State {
      hooks: Vec::new(),
      up: None,
      down: None,
      reply_to: None,
      channel: None,
      hidden: Vec::new(),
      stepping: false,
      checked: None,
   }) };
}

fn snowflake(value: &Value) -> Option<u64> {
   value
      .text()
      .and_then(|text| text.parse().ok())
      .or_else(|| value.unsigned())
}

fn bind(tag: u32, text: &str, held: &mut Option<Mounted>) {
   *held = None;
   if text.trim().is_empty() {
      return;
   }
   let Some(keys) = logic::shortcut(text) else {
      toast(&format!(
         "Quick Reply: \"{text}\" is not a key combination. Use one like ctrl+up"
      ));
      return;
   };
   match add_shortcut(tag, &Shortcut {
      key:   keys.key,
      ctrl:  keys.ctrl,
      shift: keys.shift,
      alt:   keys.alt,
   }) {
      Ok(mounted) => *held = Some(mounted),
      Err(err) => {
         write(
            Level::Info,
            &format!("hc-quick-reply: no keys for {text}: {}", err.name()),
         )
      },
   }
}

fn sync(options: &Options) {
   STATE.with_borrow_mut(|state| {
      let (up_text, down_text) = (options.up_keys.clone(), options.down_keys.clone());
      bind(UP, &up_text, &mut state.up);
      bind(DOWN, &down_text, &mut state.down);
   });
}

/// Seeds the blocked and ignored list from Discord's relationships.
async fn seed_hidden() {
   if let Ok(reply) = get("/users/@me/relationships".to_owned()).await
      && reply.status == 200
      && let Some(list) = Value::parse(&reply.body).filter(|value| value.kind() == Kind::Array)
   {
      let hidden: Vec<u64> = list
         .items()
         .iter()
         .filter(|item| {
            logic::hidden_relationship(false, item.get("type").and_then(|kind| kind.unsigned()))
         })
         .filter_map(|item| item.get("id").as_ref().and_then(snowflake))
         .collect();
      STATE.with_borrow_mut(|state| state.hidden = hidden);
   }
}

async fn cached(channel: u64, skip_hidden: bool) -> Option<Vec<(u64, u64)>> {
   let (low, high) = logic::bounds(channel);
   let rows = sql(logic::RECENT.into(), vec![low.clone(), high])
      .await
      .ok()?
      .rows;
   if rows.is_empty() {
      return None;
   }
   STATE.with_borrow(|state| {
      let mut out = Vec::with_capacity(rows.len());
      for row in rows.iter().rev() {
         let [
            Cell::Text(key),
            Cell::Text(author),
            Cell::Integer(kind),
            Cell::Integer(flags),
            Cell::Integer(deleted),
         ] = row.as_slice()
         else {
            return None;
         };
         let message = logic::cached_id(key, &low)?;
         let author = author.parse::<u64>().ok().filter(|n| *n != 0)?;
         if logic::eligible(
            (*kind).try_into().ok()?,
            (*flags).try_into().ok()?,
            *deleted != 0,
         ) && !(skip_hidden && state.hidden.contains(&author))
         {
            out.push((message, author));
         }
      }
      Some(out)
   })
}

/// The newest 100 messages of `channel` that a reply can land on,
/// oldest first, each with its author.
async fn candidates(channel: u64, options: &Options) -> Option<Vec<(u64, u64)>> {
   if let Some(rows) = cached(channel, options.skip_hidden).await {
      return Some(rows);
   }
   if current_place().channel != Some(channel) {
      return None;
   }
   let reply = get(format!("/channels/{channel}/messages?limit=100"))
      .await
      .ok()?;
   if reply.status != 200 {
      return None;
   }
   let list = Value::parse(&reply.body).filter(|value| value.kind() == Kind::Array)?;
   let hidden = STATE.with_borrow(|state| state.hidden.clone());
   let mut candidates = Vec::new();
   for message in list.items().iter().rev() {
      let Some(id) = message.get("id").as_ref().and_then(snowflake) else {
         continue;
      };
      let kind = message
         .get("type")
         .and_then(|kind| kind.unsigned())
         .unwrap_or(0);
      let flags = message
         .get("flags")
         .and_then(|flags| flags.unsigned())
         .unwrap_or(0);
      let Some(author) = message
         .get("author")
         .and_then(|author| author.get("id"))
         .as_ref()
         .and_then(snowflake)
      else {
         continue;
      };
      let deleted = message
         .get("deleted")
         .and_then(|v| v.boolean())
         .unwrap_or(false);
      if !logic::eligible(kind, flags, deleted) || (options.skip_hidden && hidden.contains(&author))
      {
         continue;
      }
      candidates.push((id, author));
   }
   Some(candidates)
}

/// Whether you may send in `channel`, when Discord's answer says.
async fn may_send(channel: u64) -> bool {
   if STATE.with_borrow(|s| logic::permission_fresh(s.checked, channel, now())) {
      return true;
   }
   let Ok(reply) = get(format!("/channels/{channel}")).await else {
      return false;
   };
   if reply.status != 200 {
      return false;
   }
   let Some(json) = Value::parse(&reply.body) else {
      return false;
   };
   if let Some(value) = json.get("permissions")
      && let Some(permissions) = snowflake(&value)
      && permissions & SEND_MESSAGES == 0
   {
      return false;
   }
   STATE.with_borrow_mut(|state| state.checked = Some((channel, now())));
   true
}

/// Keep one lookup and composer update in flight, including early returns.
struct StepInProgress;

impl Drop for StepInProgress {
   fn drop(&mut self) {
      STATE.with_borrow_mut(|state| state.stepping = false);
   }
}

/// Replies to the next message in `up` direction from the current reply.
async fn step(up: bool, place: Place) {
   let Some(channel) = place.channel else {
      return;
   };
   let started = STATE.with_borrow_mut(|state| {
      if state.stepping {
         return false;
      }
      state.stepping = true;
      if state.channel != Some(channel) {
         state.channel = Some(channel);
         state.reply_to = None;
      }
      true
   });
   if !started {
      return;
   }
   let _step = StepInProgress;
   let options = Options::load();
   if place.guild.is_some() && !may_send(channel).await {
      return;
   }
   if current_place().channel != Some(channel) {
      return;
   }
   let candidates = candidates(channel, &options).await;
   let current = STATE.with_borrow(|state| state.reply_to);
   let target = match logic::next_reply(current, candidates.as_deref(), up) {
      logic::ReplyStep::Keep => return,
      logic::ReplyStep::Clear => None,
      logic::ReplyStep::Select { message, author } => Some((message, author)),
   };
   if current_place().channel != Some(channel) {
      return;
   }
   let me = current_user();
   let toggle = place.guild.is_some() && target.is_some_and(|(_, author)| Some(author) != me);
   let args = logic::reply_args(channel, target, options.mention.pings(), toggle);
   match command("set_pending_reply".to_owned(), args).await {
      Ok(_) => {
         STATE.with_borrow_mut(|state| state.reply_to = target.map(|(id, _)| id));
      },
      Err(err) => {
         write(
            Level::Info,
            &format!("hc-quick-reply: reply refused ({err})"),
         )
      },
   }
}

struct QuickReply;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway, discord_read, discord_write],
   description: "Reply to the next older or newer message with Ctrl+Up and Ctrl+Down",
   version: "0.1.2",
   author: "HaloCord (from Vencord's QuickReply by fawn, Ven and pylix)",
   enabled: false,
)]
impl Plugin for QuickReply {
   async fn init() -> Result<(), String> {
      sync(&Options::load());
      let mut hooks = Vec::new();
      for (tag, event) in [
         (READ, Event::MessageDelete.name()),
         (READ + 1, Event::RelationshipAdd.name()),
         (READ + 2, Event::RelationshipUpdate.name()),
         (READ + 3, Event::RelationshipRemove.name()),
      ] {
         hooks.push(
            subscribe(tag, event, Filter {
               channel: None,
               guild:   None,
               author:  None,
            })
            .map_err(|err| err.name().to_owned())?,
         );
      }
      STATE.with_borrow_mut(|state| state.hooks = hooks);
      seed_hidden().await;
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      if matches!(key, OptionsKey::UpKeys | OptionsKey::DownKeys) {
         sync(&settings);
      }
   }

   async fn gateway_event(tag: u32, payload: &Payload) {
      let json = payload.json();
      match tag {
         READ => {
            if let Some(gone) = json.get("id").as_ref().and_then(snowflake) {
               STATE.with_borrow_mut(|state| {
                  if state.reply_to == Some(gone) {
                     state.reply_to = None;
                  }
               });
            }
         },
         x if (READ + 1..=READ + 3).contains(&x) => {
            let Some(user) = json.get("id").as_ref().and_then(snowflake) else {
               return;
            };
            let hidden = logic::hidden_relationship(
               tag == READ + 3,
               json.get("type").and_then(|kind| kind.unsigned()),
            );
            STATE.with_borrow_mut(|state| {
               if hidden && !state.hidden.contains(&user) {
                  state.hidden.push(user);
               }
               if !hidden {
                  state.hidden.retain(|held| *held != user);
               }
            });
         },
         _ => {},
      }
   }

   async fn ui_event(tag: u32, event: UiEvent, place: Place) {
      if !matches!(event, UiEvent::Press) {
         return;
      }
      let place = if place.channel.is_some() {
         place
      } else {
         current_place()
      };
      match tag {
         UP => step(true, place).await,
         DOWN => step(false, place).await,
         _ => {},
      }
   }
}
