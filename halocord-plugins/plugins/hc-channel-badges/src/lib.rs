mod logic;

use std::{
   cell::RefCell,
   collections::HashMap,
};

use logic::{
   Info,
   Known,
   Look,
};
use sunbird::plugin::{
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   json::{
      Kind,
      Value,
   },
   ui::{
      Decorator,
      Piece,
      Rendered,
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
      key = "oneBadgePerChannel",
      title = "One badge per channel",
      description = "Show only the first badge that applies: locked, NSFW, rules, then the channel type",
      default = false
   )]
   one: bool,
   #[setting(key = "showTextBadge", title = "Show Text badge", description = "Show the Text badge", default = true)]
   show_text: bool,
   #[setting(key = "showVoiceBadge", title = "Show Voice badge", description = "Show the Voice badge", default = true)]
   show_voice: bool,
   #[setting(key = "showCategoryBadge", title = "Show Category badge", description = "Show the Category badge", default = true)]
   show_category: bool,
   #[setting(key = "showAnnouncementBadge", title = "Show Announcement badge", description = "Show the Announcement badge", default = true)]
   show_announcement: bool,
   #[setting(key = "showAnnouncementThreadBadge", title = "Show Announcement Thread badge", description = "Show the Announcement Thread badge", default = true)]
   show_announcement_thread: bool,
   #[setting(key = "showPublicThreadBadge", title = "Show Public Thread badge", description = "Show the Public Thread badge", default = true)]
   show_public_thread: bool,
   #[setting(key = "showPrivateThreadBadge", title = "Show Private Thread badge", description = "Show the Private Thread badge", default = true)]
   show_private_thread: bool,
   #[setting(key = "showStageBadge", title = "Show Stage badge", description = "Show the Stage badge", default = true)]
   show_stage: bool,
   #[setting(key = "showDirectoryBadge", title = "Show Directory badge", description = "Show the Directory badge", default = true)]
   show_directory: bool,
   #[setting(key = "showForumBadge", title = "Show Forum badge", description = "Show the Forum badge", default = true)]
   show_forum: bool,
   #[setting(key = "showMediaBadge", title = "Show Media badge", description = "Show the Media badge", default = true)]
   show_media: bool,
   #[setting(key = "showNSFWBadge", title = "Show NSFW badge", description = "Show the NSFW badge", default = true)]
   show_nsfw: bool,
   #[setting(key = "showLockedBadge", title = "Show Locked badge", description = "Show the Locked badge", default = true)]
   show_locked: bool,
   #[setting(key = "showRulesBadge", title = "Show Rules badge", description = "Show the Rules badge", default = true)]
   show_rules: bool,
   #[setting(key = "showUnknownBadge", title = "Show Unknown badge", description = "Show the Unknown badge", default = true)]
   show_unknown: bool,
   #[setting(key = "textBadgeLabel", title = "Text badge label", description = "Text of the Text badge. Empty hides it", default = "Text")]
   label_text: String,
   #[setting(key = "voiceBadgeLabel", title = "Voice badge label", description = "Text of the Voice badge. Empty hides it", default = "Voice")]
   label_voice: String,
   #[setting(key = "categoryBadgeLabel", title = "Category badge label", description = "Text of the Category badge. Empty hides it", default = "Category")]
   label_category: String,
   #[setting(key = "announcementBadgeLabel", title = "Announcement badge label", description = "Text of the Announcement badge. Empty hides it", default = "News")]
   label_announcement: String,
   #[setting(key = "announcementThreadBadgeLabel", title = "Announcement Thread badge label", description = "Text of the Announcement Thread badge. Empty hides it", default = "News Thread")]
   label_announcement_thread: String,
   #[setting(key = "publicThreadBadgeLabel", title = "Public Thread badge label", description = "Text of the Public Thread badge. Empty hides it", default = "Thread")]
   label_public_thread: String,
   #[setting(key = "privateThreadBadgeLabel", title = "Private Thread badge label", description = "Text of the Private Thread badge. Empty hides it", default = "Private Thread")]
   label_private_thread: String,
   #[setting(key = "stageBadgeLabel", title = "Stage badge label", description = "Text of the Stage badge. Empty hides it", default = "Stage")]
   label_stage: String,
   #[setting(key = "directoryBadgeLabel", title = "Directory badge label", description = "Text of the Directory badge. Empty hides it", default = "Directory")]
   label_directory: String,
   #[setting(key = "forumBadgeLabel", title = "Forum badge label", description = "Text of the Forum badge. Empty hides it", default = "Forum")]
   label_forum: String,
   #[setting(key = "mediaBadgeLabel", title = "Media badge label", description = "Text of the Media badge. Empty hides it", default = "Media")]
   label_media: String,
   #[setting(key = "nsfwBadgeLabel", title = "NSFW badge label", description = "Text of the NSFW badge. Empty hides it", default = "NSFW")]
   label_nsfw: String,
   #[setting(key = "lockedBadgeLabel", title = "Locked badge label", description = "Text of the Locked badge. Empty hides it", default = "Locked")]
   label_locked: String,
   #[setting(key = "rulesBadgeLabel", title = "Rules badge label", description = "Text of the Rules badge. Empty hides it", default = "Rules")]
   label_rules: String,
   #[setting(key = "unknownBadgeLabel", title = "Unknown badge label", description = "Text of the Unknown badge. Empty hides it", default = "Unknown")]
   label_unknown: String,
   #[setting(key = "textBadgeColor", title = "Text badge color", description = "Hex color like #5865f2. Empty uses the built-in color", default = "")]
   color_text: String,
   #[setting(key = "voiceBadgeColor", title = "Voice badge color", description = "Hex color like #5865f2. Empty uses the built-in color", default = "")]
   color_voice: String,
   #[setting(key = "categoryBadgeColor", title = "Category badge color", description = "Hex color like #5865f2. Empty uses the built-in color", default = "")]
   color_category: String,
   #[setting(key = "announcementBadgeColor", title = "Announcement badge color", description = "Hex color like #5865f2. Empty uses the built-in color", default = "")]
   color_announcement: String,
   #[setting(key = "announcementThreadBadgeColor", title = "Announcement Thread badge color", description = "Hex color like #5865f2. Empty uses the built-in color", default = "")]
   color_announcement_thread: String,
   #[setting(key = "publicThreadBadgeColor", title = "Public Thread badge color", description = "Hex color like #5865f2. Empty uses the built-in color", default = "")]
   color_public_thread: String,
   #[setting(key = "privateThreadBadgeColor", title = "Private Thread badge color", description = "Hex color like #5865f2. Empty uses the built-in color", default = "")]
   color_private_thread: String,
   #[setting(key = "stageBadgeColor", title = "Stage badge color", description = "Hex color like #5865f2. Empty uses the built-in color", default = "")]
   color_stage: String,
   #[setting(key = "directoryBadgeColor", title = "Directory badge color", description = "Hex color like #5865f2. Empty uses the built-in color", default = "")]
   color_directory: String,
   #[setting(key = "forumBadgeColor", title = "Forum badge color", description = "Hex color like #5865f2. Empty uses the built-in color", default = "")]
   color_forum: String,
   #[setting(key = "mediaBadgeColor", title = "Media badge color", description = "Hex color like #5865f2. Empty uses the built-in color", default = "")]
   color_media: String,
   #[setting(key = "nsfwBadgeColor", title = "NSFW badge color", description = "Hex color like #5865f2. Empty uses the built-in color", default = "")]
   color_nsfw: String,
   #[setting(key = "lockedBadgeColor", title = "Locked badge color", description = "Hex color like #5865f2. Empty uses the built-in color", default = "")]
   color_locked: String,
   #[setting(key = "rulesBadgeColor", title = "Rules badge color", description = "Hex color like #5865f2. Empty uses the built-in color", default = "")]
   color_rules: String,
   #[setting(key = "unknownBadgeColor", title = "Unknown badge color", description = "Hex color like #5865f2. Empty uses the built-in color", default = "")]
   color_unknown: String,
}

/// Most channels and threads remembered; past this the list starts over.
const MOST_CHANNELS: usize = 50_000;
/// Most servers whose rules channel is remembered.
const MOST_GUILDS: usize = 1_000;
/// Direct message and group DM types, which Discord counts as private.
const PRIVATE_TYPES: [u64; 2] = [1, 3];

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Ready,
   Guild,
   GuildGone,
   Channel,
   ChannelGone,
   Threads,
   Draw,
}

#[derive(Default)]
struct State {
   known:     Option<Known>,
   rules:     HashMap<u64, u64>,
   hooks:     Vec<Subscription>,
   decorator: Option<Decorator>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

fn id(json: &Value, key: &str) -> Option<u64> {
   json.get(key)?.unsigned()
}

fn flag(json: &Value, key: &str) -> bool {
   json.get(key).and_then(|value| value.boolean()).unwrap_or(false)
}

fn items(json: &Value, key: &str) -> Vec<Value> {
   json.get(key).filter(|list| list.kind() == Kind::Array).map(|list| list.items()).unwrap_or_default()
}

impl State {
   fn known(&mut self) -> &mut Known {
      self.known.get_or_insert_with(|| Known::new(MOST_CHANNELS))
   }

   fn redraw(&self, channel: Option<u64>) {
      if let Some(decorator) = &self.decorator {
         decorator.invalidate(channel);
      }
   }

   fn channel(&mut self, channel: &Value) {
      let Some(channel_id) = id(channel, "id") else {
         return;
      };
      let Some(kind) = id(channel, "type").and_then(|kind| u32::try_from(kind).ok()) else {
         return;
      };
      let thread = channel.get("thread_metadata");
      let locked = PRIVATE_TYPES.contains(&u64::from(kind))
         || thread.as_ref().is_some_and(|meta| flag(meta, "locked") || flag(meta, "archived"));
      let info = Info { channel_type: kind, nsfw: flag(channel, "nsfw"), locked, rules: false };
      self.known().put(channel_id, info);
      self.redraw(Some(channel_id));
   }

   fn rules_of(&mut self, guild: &Value) {
      let Some(guild_id) = id(guild, "id") else {
         return;
      };
      let rules = guild
         .get("properties")
         .and_then(|properties| id(&properties, "rules_channel_id"))
         .or_else(|| id(guild, "rules_channel_id"));
      let before = match rules {
         Some(rules) => {
            if self.rules.len() >= MOST_GUILDS && !self.rules.contains_key(&guild_id) {
               self.rules.clear();
            }
            self.rules.insert(guild_id, rules)
         },
         None => self.rules.remove(&guild_id),
      };
      if before != rules {
         self.redraw(before);
         self.redraw(rules);
      }
   }

   fn guild(&mut self, guild: &Value) {
      self.rules_of(guild);
      for channel in items(guild, "channels").iter().chain(items(guild, "threads").iter()) {
         self.channel(channel);
      }
   }
}

/// Settings for one badge, falling back to the built-in color.
fn look(options: &Options, badge: u32) -> Look {
   let (show, label, color): (bool, &String, &String) = match badge {
      0 => (options.show_text, &options.label_text, &options.color_text),
      2 => (options.show_voice, &options.label_voice, &options.color_voice),
      4 => (options.show_category, &options.label_category, &options.color_category),
      5 => (options.show_announcement, &options.label_announcement, &options.color_announcement),
      10 => (options.show_announcement_thread, &options.label_announcement_thread, &options.color_announcement_thread),
      11 => (options.show_public_thread, &options.label_public_thread, &options.color_public_thread),
      12 => (options.show_private_thread, &options.label_private_thread, &options.color_private_thread),
      13 => (options.show_stage, &options.label_stage, &options.color_stage),
      14 => (options.show_directory, &options.label_directory, &options.color_directory),
      15 => (options.show_forum, &options.label_forum, &options.color_forum),
      16 => (options.show_media, &options.label_media, &options.color_media),
      logic::NSFW => (options.show_nsfw, &options.label_nsfw, &options.color_nsfw),
      logic::LOCKED => (options.show_locked, &options.label_locked, &options.color_locked),
      logic::RULES => (options.show_rules, &options.label_rules, &options.color_rules),
      _ => (options.show_unknown, &options.label_unknown, &options.color_unknown),
   };
   let built_in = logic::KINDS.iter().find(|(id, ..)| *id == badge).map_or(0xFF74_7F8D, |(.., color)| *color);
   Look { show, label: label.trim().to_owned(), color: logic::hex(color).unwrap_or(built_in) }
}

struct ChannelBadges;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway],
   description: "Adds colored badges to channel rows: the channel type, and Locked, NSFW or Rules when they apply",
   version: "0.1.0",
   author: "DavidHiFi",
   tags: Hook,
)]
impl Plugin for ChannelBadges {
   async fn init() -> Result<(), String> {
      let all = || Filter { channel: None, guild: None, author: None };
      let gateway = |err: sunbird::plugin::gateway::GatewayError| err.name().to_owned();
      let mut hooks = Vec::new();
      for (hook, event) in [
         (Hook::Ready, Event::Ready.name()),
         (Hook::Guild, Event::GuildCreate.name()),
         (Hook::Guild, "GUILD_UPDATE"),
         (Hook::GuildGone, Event::GuildDelete.name()),
         (Hook::Channel, Event::ChannelCreate.name()),
         (Hook::Channel, Event::ChannelUpdate.name()),
         (Hook::Channel, "THREAD_CREATE"),
         (Hook::Channel, "THREAD_UPDATE"),
         (Hook::ChannelGone, Event::ChannelDelete.name()),
         (Hook::ChannelGone, "THREAD_DELETE"),
         (Hook::Threads, "THREAD_LIST_SYNC"),
      ] {
         hooks.push(subscribe(hook.into(), event, all()).map_err(gateway)?);
      }
      let decorator = decorate(Hook::Draw.into(), Decoration::ChannelEnd.name(), 0)
         .map_err(|err| format!("channel-end: {}", err.name()))?;
      STATE.with_borrow_mut(|state| {
         state.hooks = hooks;
         state.decorator = Some(decorator);
      });
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, _settings: Options) {
      STATE.with_borrow(|state| state.redraw(None));
   }

   async fn gateway_event(tag: Hook, payload: &Payload) {
      let json = payload.json();
      STATE.with_borrow_mut(|state| {
         match tag {
            Hook::Ready => {
               state.known().clear();
               state.rules.clear();
               for guild in items(&json, "guilds") {
                  state.guild(&guild);
               }
               for channel in items(&json, "private_channels") {
                  state.channel(&channel);
               }
               state.redraw(None);
            },
            Hook::Guild => {
               if json.get("channels").is_some() {
                  state.guild(&json);
               } else {
                  state.rules_of(&json);
               }
            },
            Hook::GuildGone => {
               if let Some(guild) = id(&json, "id") {
                  state.rules.remove(&guild);
               }
            },
            Hook::Channel => state.channel(&json),
            Hook::ChannelGone => {
               if let Some(channel) = id(&json, "id") {
                  state.known().forget(channel);
                  state.redraw(Some(channel));
               }
            },
            Hook::Threads => {
               for thread in items(&json, "threads") {
                  state.channel(&thread);
               }
            },
            Hook::Draw => {},
         }
      });
   }

   fn render(_tag: Hook, channel: u64) -> Option<Rendered> {
      let info = STATE.with_borrow(|state| {
         let mut info = state.known.as_ref()?.get(channel)?;
         info.rules = state.rules.values().any(|&rules| rules == channel);
         Some(info)
      })?;
      let options = Options::load();
      let pieces: Vec<Piece> = logic::badges(info, options.one, &|badge| look(&options, badge))
         .into_iter()
         .map(|(label, color)| Piece { text: format!(" {label} "), color: Some(color), icons: Vec::new() })
         .collect();
      (!pieces.is_empty()).then_some(Rendered { pieces, tint: None })
   }
}
