mod logic;

use std::{
   cell::RefCell,
   collections::VecDeque,
};

use logic::{
   Count,
   Mutes,
   Unread,
};
use sunbird::plugin::{
   discord::get,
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
      now,
      sleep,
   },
   json::{
      Kind,
      Value,
   },
   log::{
      Level,
      write,
   },
   ui::{
      Decorator,
      Glyph,
      GlyphArt,
      Piece,
      Rendered,
      current_place,
      decorate,
   },
};
use sunbird_sdk::{
   Decoration,
   Event,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "showOnMutedChannels",
      title = "Show on muted channels",
      description = "Show unread count on muted channels",
      default = false
   )]
   show_on_muted_channels:   bool,
   #[setting(
      key = "notificationCountLimit",
      title = "Cap at +99",
      description = "Show +99 instead of true amount",
      default = false
   )]
   notification_count_limit: bool,
   #[setting(
      key = "badgeColor",
      title = "Badge colour",
      description = "Hex colour of the badge, like #89b4fa",
      default = "#89b4fa"
   )]
   badge_color:              String,
   #[setting(
      key = "countOldUnreads",
      title = "Count older unreads",
      description = "Read up to 100 messages to count unreads from before Discord started",
      default = true
   )]
   count_old_unreads:        bool,
   #[setting(
      key = "readGap",
      title = "Gap between reads (ms)",
      description = "How long to wait between counting one channel and the next, 250 to 10000",
      default = 1000.0
   )]
   read_gap:                 f64,
}

impl Options {
   fn gap(&self) -> u32 {
      self.read_gap.clamp(250.0, 10_000.0) as u32
   }
}

const BRAND: u32 = 0xFF58_65F2;
const READ_LIMIT: usize = 100;
const CHANNELS_MAX: usize = 50_000;
const QUEUE_MAX: usize = 500;

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Row,
   Ready,
   Guild,
   Channel,
   Created,
   Deleted,
   Acked,
   Muted,
   Thread,
   Count,
}

#[derive(Default)]
struct State {
   unread: Unread,
   mutes:  Mutes,
   me:     Option<u64>,
   queue:  VecDeque<u64>,
   busy:   bool,
   hooks:  Vec<Subscription>,
   row:    Option<Decorator>,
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

/// Discord sends some READY lists bare and some wrapped in `{ entries: [...]
/// }`.
fn entries(json: &Value, key: &str) -> Vec<Value> {
   match json.get(key) {
      Some(list) if list.kind() == Kind::Array => list.items(),
      Some(wrapped) => items(&wrapped, "entries"),
      None => Vec::new(),
   }
}

fn flag(json: &Value, key: &str) -> bool {
   json
      .get(key)
      .and_then(|value| value.boolean())
      .unwrap_or(false)
}

/// An ISO time as ms since 1970, for mute end times.
fn when(text: &str) -> Option<u64> {
   logic::parse_iso(text)
}

impl State {
   fn redraw(&self, channel: Option<u64>) {
      if let Some(row) = &self.row {
         row.invalidate(channel);
      }
   }

   fn latest(&mut self, channel: &Value) {
      if self.unread.len() >= CHANNELS_MAX {
         return;
      }
      if let (Some(channel), Some(message)) = (id(channel, "id"), id(channel, "last_message_id")) {
         self.unread.seen_latest(channel, message);
      }
   }

   fn thread(&mut self, thread: &Value) {
      self.latest(thread);
      let Some(channel) = id(thread, "id") else {
         return;
      };
      match thread.get("member") {
         Some(member) if flag(&member, "muted") => {
            self.mutes.threads.insert(channel);
         },
         _ => {
            self.mutes.threads.remove(&channel);
         },
      }
   }

   fn guild(&mut self, guild: &Value) {
      for channel in items(guild, "channels") {
         self.latest(&channel);
      }
      for thread in items(guild, "threads") {
         self.thread(&thread);
      }
   }

   fn overrides(&mut self, settings: &Value) {
      for row in items(settings, "channel_overrides") {
         let Some(channel) = id(&row, "channel_id") else {
            continue;
         };
         if !flag(&row, "muted") {
            self.mutes.channels.remove(&channel);
            continue;
         }
         let end = row
            .get("mute_config")
            .and_then(|config| config.get("end_time"))
            .and_then(|end| end.text())
            .and_then(|end| when(&end));
         self.mutes.channels.insert(channel, end);
      }
   }

   fn ready(&mut self, json: &Value) {
      self.unread.clear();
      self.mutes = Mutes::default();
      self.queue.clear();
      self.me = json
         .get("user")
         .and_then(|user| id(&user, "id"))
         .or_else(current_user);
      for guild in items(json, "guilds") {
         self.guild(&guild);
      }
      for channel in items(json, "private_channels") {
         self.latest(&channel);
      }
      for settings in entries(json, "user_guild_settings") {
         self.overrides(&settings);
      }
      // Read markers last, so channels already read show nothing.
      for state in entries(json, "read_state") {
         let kind = state
            .get("read_state_type")
            .and_then(|kind| kind.unsigned())
            .unwrap_or(0);
         if kind != 0 {
            continue;
         }
         if let (Some(channel), Some(message)) = (id(&state, "id"), id(&state, "last_message_id")) {
            self.unread.mark_read(channel, message);
         }
      }
   }

   fn created(&mut self, json: &Value) -> Option<u64> {
      let channel = id(json, "channel_id")?;
      let message = id(json, "id")?;
      let author = json.get("author").and_then(|author| id(&author, "id"));
      if author.is_some() && author == self.me {
         self.unread.sent(channel, message);
      } else {
         self.unread.arrived(channel, message);
      }
      Some(channel)
   }

   fn read(&mut self, tag: Hook, json: &Value) -> Option<u64> {
      match tag {
         Hook::Ready => {
            self.ready(json);
            return None;
         },
         Hook::Guild => {
            self.guild(json);
            return None;
         },
         Hook::Channel => self.latest(json),
         Hook::Created => return self.created(json),
         Hook::Deleted => {
            self
               .unread
               .deleted(id(json, "channel_id")?, id(json, "id")?);
         },
         Hook::Acked => {
            self
               .unread
               .mark_read(id(json, "channel_id")?, id(json, "message_id")?);
         },
         Hook::Muted => {
            self.overrides(json);
            return None;
         },
         Hook::Thread => {
            let channel = id(json, "id")?;
            if flag(json, "muted") {
               self.mutes.threads.insert(channel);
            } else {
               self.mutes.threads.remove(&channel);
            }
         },
         Hook::Row | Hook::Count => return None,
      }
      json
         .get("channel_id")
         .and_then(|_| id(json, "channel_id"))
         .or_else(|| id(json, "id"))
   }
}

/// Counts the queued channels one at a time, so a list full of old unreads
/// never floods Discord with reads.
async fn count_queue() {
   if STATE.with_borrow(|state| state.busy) {
      return;
   }
   STATE.with_borrow_mut(|state| state.busy = true);
   loop {
      let next = STATE.with_borrow_mut(|state| {
         let channel = state.queue.pop_front()?;
         Some((channel, state.unread.ask(channel)?, state.me))
      });
      let Some((channel, after, me)) = next else {
         if STATE.with_borrow(|state| state.queue.is_empty()) {
            break;
         }
         continue;
      };
      let path = format!("/channels/{channel}/messages?after={after}&limit={READ_LIMIT}");
      let found = match get(path).await {
         Ok(response) if response.status == 200 => {
            Value::parse(&response.body)
               .filter(|list| list.kind() == Kind::Array)
               .map(|list| list.items())
         },
         Ok(response) => {
            write(
               Level::Debug,
               &format!("count {channel}: status {}", response.status),
            );
            None
         },
         Err(err) => {
            write(Level::Debug, &format!("count {channel}: {}", err.name()));
            None
         },
      };
      STATE.with_borrow_mut(|state| {
         match found {
            Some(messages) => {
               let others = messages
                  .iter()
                  .filter(|message| {
                     let author = message.get("author").and_then(|author| id(&author, "id"));
                     author.is_none() || author != me
                  })
                  .count() as u32;
               state
                  .unread
                  .counted(channel, others, messages.len(), READ_LIMIT);
            },
            None => state.unread.failed(channel),
         }
         state.redraw(Some(channel));
      });
      sleep(Options::load().gap()).await;
   }
   STATE.with_borrow_mut(|state| state.busy = false);
}

fn badge(n: u32, more: bool, options: &Options) -> Rendered {
   let text = logic::label(n, more, options.notification_count_limit);
   let color = logic::color(&options.badge_color).unwrap_or(BRAND);
   Rendered {
      pieces: vec![Piece {
         icons: vec![Glyph {
            art:   GlyphArt::Svg(logic::pill(&text)),
            color: Some(color),
            uri:   None,
         }],
         text,
         color: Some(color),
      }],
      tint:   None,
   }
}

struct UnreadCountBadge;

#[sunbird_sdk::plugin(
   settings: Options,
   tags: Hook,
   grants: [gateway, discord_read],
   description: "Shows unread message count badges on channels in the channel list",
   version: "0.1.1",
   author: "DavidHiFi",
)]
impl Plugin for UnreadCountBadge {
   async fn init() -> Result<(), String> {
      let all = || {
         Filter {
            channel: None,
            guild:   None,
            author:  None,
         }
      };
      let gateway = |err: GatewayError| err.name().to_owned();
      let mut hooks = Vec::new();
      for (hook, event) in [
         (Hook::Ready, Event::Ready.name()),
         (Hook::Guild, Event::GuildCreate.name()),
         (Hook::Channel, Event::ChannelCreate.name()),
         (Hook::Channel, Event::ChannelUpdate.name()),
         (Hook::Created, Event::MessageCreate.name()),
         (Hook::Deleted, Event::MessageDelete.name()),
      ] {
         hooks.push(subscribe(hook.into(), event, all()).map_err(gateway)?);
      }
      // Not in every build's event list. Without them a read on another device
      // or a mute change shows after the next restart.
      for (hook, event) in [
         (Hook::Acked, "MESSAGE_ACK"),
         (Hook::Muted, "USER_GUILD_SETTINGS_UPDATE"),
         (Hook::Thread, "THREAD_MEMBER_UPDATE"),
         (Hook::Channel, "THREAD_CREATE"),
      ] {
         match subscribe(hook.into(), event, all()) {
            Ok(hook) => hooks.push(hook),
            Err(err) => write(Level::Warn, &format!("{event}: {}", err.name())),
         }
      }
      let row = decorate(Hook::Row.into(), Decoration::ChannelEnd.name(), 0)
         .map_err(|err| err.name().to_owned())?;
      STATE.with_borrow_mut(|state| {
         state.me = current_user();
         state.hooks = hooks;
         state.row = Some(row);
      });
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, _settings: Options) {
      STATE.with_borrow(|state| state.redraw(None));
   }

   async fn gateway_event(tag: Hook, payload: &Payload) {
      let json = payload.json();
      STATE.with_borrow_mut(|state| {
         match state.read(tag, &json) {
            Some(channel) => state.redraw(Some(channel)),
            None if matches!(tag, Hook::Ready | Hook::Guild | Hook::Muted) => state.redraw(None),
            None => {},
         }
      });
   }

   async fn deferred(tag: Hook, _id: u64) {
      if tag == Hook::Count {
         count_queue().await;
      }
   }

   fn render(_tag: Hook, id: u64) -> Option<Rendered> {
      let options = Options::load();
      if current_place().channel == Some(id) {
         // Discord marks the open channel read, and the ack only comes back as
         // an event from other devices.
         STATE.with_borrow_mut(|state| state.unread.opened(id));
         return None;
      }
      STATE.with_borrow_mut(|state| {
         if !options.show_on_muted_channels && state.mutes.muted(id, now()) {
            return None;
         }
         match state.unread.count(id)? {
            Count::Known { n: 0, .. } => None,
            Count::Known { n, more } => Some(badge(n, more, &options)),
            Count::Asked => None,
            Count::Unknown => {
               if options.count_old_unreads
                  && state.queue.len() < QUEUE_MAX
                  && !state.queue.contains(&id)
               {
                  state.queue.push_back(id);
                  defer(Hook::Count.into(), id);
               }
               None
            },
         }
      })
   }
}
