//! More user tags: Halo's MoreUserTags. In the open server, a tag after a member's name on
//! messages and in the member list for what they may do there: Owner, Admin, Staff (runs the
//! server, its channels or roles), Mod (deletes messages, kicks or bans), VC Mod (moves or mutes
//! people in calls) or Chat Mod (times people out), the first that fits, counting the open channel's
//! own permissions. Webhook messages get a Webhook tag once one arrives while the server is open,
//! since only the message itself says it came from a webhook. Roles come from what Discord already
//! keeps. Use it in place of Staff Tag, not beside it.
mod logic;

use std::{
   cell::RefCell,
   collections::{
      HashMap,
      HashSet,
   },
};

use logic::{
   Overwrite,
   Tag as Kind,
};
use sunbird::plugin::{
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   json::Value,
   log::{
      Level,
      write,
   },
   stores::{
      Cell,
      sql,
   },
   ui::{
      Decorator,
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

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Place {
   #[choice(value = "both", label = "Messages and lists")]
   Both,
   #[choice(value = "messages", label = "Messages only")]
   Messages,
   #[choice(value = "lists", label = "Lists only")]
   Lists,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(key = "owner", title = "Owner", description = "Whoever owns the server", default = true)]
   owner:       bool,
   #[setting(key = "admin", title = "Admin", description = "Members holding Administrator", default = true)]
   admin:       bool,
   #[setting(
      key = "staff",
      title = "Staff",
      description = "Members who can manage the server, its channels or its roles",
      default = true
   )]
   staff:       bool,
   #[setting(key = "mod", title = "Mod", description = "Members who can delete messages, kick or ban", default = true)]
   moderator:   bool,
   #[setting(
      key = "vcMod",
      title = "VC Mod",
      description = "Members who can move, mute or deafen people in calls",
      default = true
   )]
   vc_mod:      bool,
   #[setting(key = "chatMod", title = "Chat Mod", description = "Members who can time people out", default = true)]
   chat_mod:    bool,
   #[setting(key = "messages", title = "On messages", description = "After the author's name on messages", default = true)]
   messages:    bool,
   #[setting(key = "memberList", title = "In the member list", description = "After names in the member list", default = true)]
   member_list: bool,
   #[setting(key = "showInVoice", title = "In voice channels", description = "After names of people in voice channels", default = true)]
   show_in_voice: bool,
   #[setting(key = "skipBots", title = "Skip bots", description = "No tag on bots", default = false)]
   skip_bots:   bool,
   #[setting(key = "webhook", title = "Webhook", description = "Messages sent by webhooks", default = true)]
   webhook:     bool,
   #[setting(
      key = "showWebhookTagFully",
      title = "Webhook tag on followed channels",
      description = "Show the Webhook tag on messages that come from followed announcement channels too",
      default = false
   )]
   followed:    bool,
   #[setting(key = "ownerText", title = "Owner tag text", description = "Text on the tag. Empty uses Owner", default = "Owner")]
   owner_text: String,
   #[setting(key = "ownerWhere", title = "Owner tag in", description = "Where this tag shows", default = Place::Both)]
   owner_where: Place,
   #[setting(key = "adminText", title = "Admin tag text", description = "Text on the tag. Empty uses Admin", default = "Admin")]
   admin_text: String,
   #[setting(key = "adminWhere", title = "Admin tag in", description = "Where this tag shows", default = Place::Both)]
   admin_where: Place,
   #[setting(key = "staffText", title = "Staff tag text", description = "Text on the tag. Empty uses Staff", default = "Staff")]
   staff_text: String,
   #[setting(key = "staffWhere", title = "Staff tag in", description = "Where this tag shows", default = Place::Both)]
   staff_where: Place,
   #[setting(key = "modText", title = "Mod tag text", description = "Text on the tag. Empty uses Mod", default = "Mod")]
   mod_text: String,
   #[setting(key = "modWhere", title = "Mod tag in", description = "Where this tag shows", default = Place::Both)]
   mod_where: Place,
   #[setting(key = "vcModText", title = "VC Mod tag text", description = "Text on the tag. Empty uses VC Mod", default = "VC Mod")]
   vc_mod_text: String,
   #[setting(key = "vcModWhere", title = "VC Mod tag in", description = "Where this tag shows", default = Place::Both)]
   vc_mod_where: Place,
   #[setting(key = "chatModText", title = "Chat Mod tag text", description = "Text on the tag. Empty uses Chat Mod", default = "Chat Mod")]
   chat_mod_text: String,
   #[setting(key = "chatModWhere", title = "Chat Mod tag in", description = "Where this tag shows", default = Place::Both)]
   chat_mod_where: Place,
   #[setting(key = "webhookText", title = "Webhook tag text", description = "Text on the tag. Empty uses Webhook", default = "Webhook")]
   webhook_text: String,
   #[setting(key = "webhookWhere", title = "Webhook tag in", description = "Where this tag shows", default = Place::Both)]
   webhook_where: Place,
}

impl Options {
   const fn wants(&self, tag: Kind, on_message: bool) -> bool {
      let (on, place) = match tag {
         Kind::Webhook => (self.webhook, self.webhook_where),
         Kind::Owner => (self.owner, self.owner_where),
         Kind::Admin => (self.admin, self.admin_where),
         Kind::Staff => (self.staff, self.staff_where),
         Kind::Mod => (self.moderator, self.mod_where),
         Kind::VcMod => (self.vc_mod, self.vc_mod_where),
         Kind::ChatMod => (self.chat_mod, self.chat_mod_where),
      };
      on && match place {
         Place::Both => true,
         Place::Messages => on_message,
         Place::Lists => !on_message,
      }
   }

   fn text(&self, tag: Kind) -> &str {
      let text = match tag {
         Kind::Webhook => &self.webhook_text,
         Kind::Owner => &self.owner_text,
         Kind::Admin => &self.admin_text,
         Kind::Staff => &self.staff_text,
         Kind::Mod => &self.mod_text,
         Kind::VcMod => &self.vc_mod_text,
         Kind::ChatMod => &self.chat_mod_text,
      };
      let text = text.trim();
      if text.is_empty() { tag.label() } else { text }
   }
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Created,
   Roles,
   Author,
   Member,
   Voice,
}

#[derive(Default)]
struct State {
   options: Option<Options>,
   guild:   Option<u64>,
   channel: Option<u64>,
   /// The open channel's permission overwrites.
   rules:   Vec<Overwrite>,
   owner:   Option<u64>,
   /// Webhooks seen posting, and whether the last post came from a followed channel.
   hooked:  HashMap<u64, bool>,
   roles:   HashMap<u64, u64>,
   members: HashMap<u64, Vec<u64>>,
   bots:    HashSet<u64>,
   author:  Option<Decorator>,
   member:  Option<Decorator>,
   voice:   Option<Decorator>,
   hooks:   Vec<Subscription>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn snowflake(value: &Value) -> Option<u64> {
   value.text().and_then(|text| text.parse().ok()).or_else(|| value.unsigned())
}

fn ids(list: Option<Value>) -> Vec<u64> {
   list.map(|list| list.items()).unwrap_or_default().iter().filter_map(snowflake).collect()
}

fn redraw(state: &State, user: Option<u64>) {
   for decorator in [&state.author, &state.member, &state.voice].into_iter().flatten() {
      decorator.invalidate(user);
   }
}

type Loaded = (Option<u64>, HashMap<u64, u64>, HashMap<u64, Vec<u64>>, HashSet<u64>);

/// The open server's owner, each role's permissions and the members Discord keeps.
async fn load(guild: u64) -> Loaded {
   let mut owner = None;
   let mut roles = HashMap::new();
   let rows = sql("SELECT CAST(v AS TEXT) FROM guilds WHERE k = ?".to_owned(), vec![logic::key(guild)])
      .await
      .map(|rows| rows.rows)
      .unwrap_or_default();
   if let Some(Cell::Text(text)) = rows.first().and_then(|row| row.first())
      && let Some(json) = Value::parse(text)
   {
      owner = json.get("properties").and_then(|properties| properties.get("owner_id")).as_ref().and_then(snowflake);
      for role in json.get("roles").map(|list| list.items()).unwrap_or_default() {
         let Some(id) = role.get("id").as_ref().and_then(snowflake) else { continue };
         roles.insert(id, role.get("permissions").as_ref().and_then(snowflake).unwrap_or(0));
      }
   }
   let query = "SELECT ltrim(substr(k, 22), '0'), json_extract(CAST(v AS TEXT), '$.roles'), \
                json_extract(CAST(v AS TEXT), '$.user.bot') FROM members WHERE k LIKE ?";
   let rows = sql(query.to_owned(), vec![format!("{}:%", logic::key(guild))]).await.map(|rows| rows.rows).unwrap_or_default();
   let mut members = HashMap::new();
   let mut bots = HashSet::new();
   for row in rows {
      let Some(Cell::Text(user)) = row.first() else { continue };
      let Ok(user) = user.parse::<u64>() else { continue };
      let member_roles = match row.get(1) {
         Some(Cell::Text(text)) => ids(Value::parse(text)),
         _ => Vec::new(),
      };
      if matches!(row.get(2), Some(Cell::Integer(1))) {
         bots.insert(user);
      }
      members.insert(user, member_roles);
   }
   (owner, roles, members, bots)
}

/// The permission overwrites on `channel`, from what Discord keeps.
async fn rules(channel: u64) -> Vec<Overwrite> {
   let query = "SELECT CAST(v AS TEXT) FROM channels WHERE k LIKE ? LIMIT 1";
   let rows = sql(query.to_owned(), vec![logic::channel_pattern(channel)]).await.map(|rows| rows.rows).unwrap_or_default();
   let Some(Cell::Text(text)) = rows.first().and_then(|row| row.first()) else {
      return Vec::new();
   };
   Value::parse(text)
      .and_then(|json| json.get("permission_overwrites"))
      .map(|list| list.items())
      .unwrap_or_default()
      .iter()
      .filter_map(|rule| {
         Some(Overwrite {
            id:     rule.get("id").as_ref().and_then(snowflake)?,
            member: rule.get("type").and_then(|kind| kind.unsigned()) == Some(1),
            allow:  rule.get("allow").as_ref().and_then(snowflake).unwrap_or(0),
            deny:   rule.get("deny").as_ref().and_then(snowflake).unwrap_or(0),
         })
      })
      .collect()
}

/// Follows the open channel and its server, loading the server's roles when it changes or when
/// `again` says they may have.
async fn follow(again: bool) {
   let place = place_with_guild().await;
   let guild = place.guild;
   if !again && STATE.with_borrow(|state| state.channel == place.channel) {
      return;
   }
   let found = match place.channel {
      Some(channel) if guild.is_some() => rules(channel).await,
      _ => Vec::new(),
   };
   if current_place().channel != place.channel {
      return;
   }
   STATE.with_borrow_mut(|state| {
      state.channel = place.channel;
      state.rules = found;
   });
   if !again && STATE.with_borrow(|state| state.guild) == guild {
      STATE.with_borrow(|state| redraw(state, None));
      return;
   }
   let loaded = match guild {
      Some(guild) => load(guild).await,
      None => Default::default(),
   };
   if current_place().channel != place.channel {
      return;
   }
   if guild.is_some() {
      write(
         Level::Info,
         &format!("hc-halo-more-user-tags: open server has {} roles, {} known members", loaded.1.len(), loaded.2.len()),
      );
   }
   STATE.with_borrow_mut(|state| {
      state.guild = guild;
      state.hooked.clear();
      (state.owner, state.roles, state.members, state.bots) = loaded;
      redraw(state, None);
   });
}

thread_local! {
   /// The last channel whose server was looked up, and that server.
   static GUILD_OF: std::cell::Cell<Option<(u64, Option<u64>)>> = const { std::cell::Cell::new(None) };
}

/// The server `channel` belongs to, from the key Phoenix's cache files the channel under, looked
/// up once per channel.
async fn guild_of(channel: u64) -> Option<u64> {
   if let Some((_, guild)) = GUILD_OF.get().filter(|(known, _)| *known == channel) {
      return guild;
   }
   let rows = sql("SELECT k FROM channels WHERE k LIKE ? LIMIT 1".to_owned(), vec![logic::channel_pattern(channel)]).await.ok()?.rows;
   let guild = match rows.first().and_then(|row| row.first()) {
      Some(Cell::Text(key)) => logic::guild_in_key(key),
      _ => None,
   };
   GUILD_OF.set(Some((channel, guild)));
   guild
}

/// The open place with its server: Sunbird's desktop place names only the channel.
async fn place_with_guild() -> sunbird::plugin::types::Place {
   let mut place = current_place();
   if place.guild.is_none()
      && let Some(channel) = place.channel
   {
      place.guild = guild_of(channel).await;
   }
   place
}

struct MoreUserTags;

#[sunbird_sdk::plugin(
   platform: "desktop",
   tags: Hook,
   settings: Options,
   grants: [gateway],
   enabled: false,
   description: "More user tags: Webhook, Owner, Admin, Staff, Mod, VC Mod or Chat Mod after names in chat, the member list and voice channels, by what each member may do in the server",
   version: "0.3.0",
   author: "Halo",
)]
impl Plugin for MoreUserTags {
   async fn init() -> Result<(), String> {
      let none = Filter { channel: None, guild: None, author: None };
      let mut hooks =
         vec![subscribe(Hook::Created.into(), Event::MessageCreate.name(), none).map_err(|err| format!("messages: {}", err.name()))?];
      // A build that lacks one of these only misses role changes until the channel changes.
      for event in ["GUILD_ROLE_CREATE", "GUILD_ROLE_UPDATE", "GUILD_ROLE_DELETE", "GUILD_MEMBER_UPDATE"] {
         hooks.extend(subscribe(Hook::Roles.into(), event, none).ok());
      }
      let author = decorate(Hook::Author.into(), Decoration::AuthorName.name(), 0)
         .map_err(|err| format!("author-name: {}", err.name()))?;
      let member = decorate(Hook::Member.into(), Decoration::MemberName.name(), 0)
         .map_err(|err| format!("member-name: {}", err.name()))?;
      // A build without the voice list decoration only misses those tags.
      let voice = decorate(Hook::Voice.into(), Decoration::VoiceUser.name(), 0)
         .inspect_err(|err| write(Level::Info, &format!("hc-halo-more-user-tags: no voice tags: {}", err.name())))
         .ok();
      STATE.with_borrow_mut(|state| {
         state.options = Some(Options::load());
         state.hooks = hooks;
         state.author = Some(author);
         state.member = Some(member);
         state.voice = voice;
      });
      follow(false).await;
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, settings: Options) {
      STATE.with_borrow_mut(|state| {
         state.options = Some(settings);
         redraw(state, None);
      });
   }

   async fn place_changed(_place: sunbird::plugin::types::Place) {
      follow(false).await;
   }

   async fn gateway_event(tag: Hook, payload: &Payload) {
      let json = payload.json();
      if tag == Hook::Roles {
         let guild = json.get("guild_id").as_ref().and_then(snowflake);
         if guild.is_none() || STATE.with_borrow(|state| state.guild) != guild {
            return;
         }
         let user = json.get("user").and_then(|user| user.get("id")).as_ref().and_then(snowflake);
         if let Some(user) = user {
            let member_roles = ids(json.get("roles"));
            STATE.with_borrow_mut(|state| {
               if state.members.get(&user) != Some(&member_roles) {
                  state.members.insert(user, member_roles);
                  redraw(state, Some(user));
               }
            });
         } else {
            follow(true).await;
         }
         return;
      }
      let (Some(guild), Some(author)) = (json.get("guild_id").as_ref().and_then(snowflake), payload.author()) else {
         return;
      };
      if json.get("webhook_id").as_ref().and_then(snowflake).is_some() {
         // An interaction answer carries a webhook id too, but comes from an application.
         if json.get("application_id").as_ref().and_then(snowflake).is_some() {
            return;
         }
         let followed = json.get("type").and_then(|kind| kind.unsigned()) == Some(0)
            && json.get("message_reference").is_some_and(|reference| reference.get("message_id").is_some());
         STATE.with_borrow_mut(|state| {
            if state.guild == Some(guild) && state.hooked.insert(author, followed) != Some(followed) {
               redraw(state, Some(author));
            }
         });
         return;
      }
      let Some(member) = json.get("member") else { return };
      let member_roles = ids(member.get("roles"));
      let bot = json.get("author").and_then(|author| author.get("bot")).and_then(|bot| bot.boolean()).unwrap_or(false);
      STATE.with_borrow_mut(|state| {
         if state.guild != Some(guild) || state.members.get(&author) == Some(&member_roles) {
            return;
         }
         state.members.insert(author, member_roles);
         if bot {
            state.bots.insert(author);
         }
         redraw(state, Some(author));
      });
   }

   fn render(tag: Hook, user: u64) -> Option<Rendered> {
      STATE.with_borrow(|state| {
         let options = state.options.as_ref()?;
         let on_message = tag == Hook::Author;
         let shown = match tag {
            Hook::Author => options.messages,
            Hook::Voice => options.show_in_voice,
            _ => options.member_list,
         };
         if !shown {
            return None;
         }
         let guild = state.guild?;
         let wanted = |tag| options.wants(tag, on_message);
         let found = if let Some(followed) = state.hooked.get(&user) {
            (wanted(Kind::Webhook) && (!followed || options.followed)).then_some(Kind::Webhook)
         } else if options.skip_bots && state.bots.contains(&user) {
            None
         } else {
            let known = state.members.get(&user);
            if known.is_none() && state.owner != Some(user) {
               return None;
            }
            let member_roles = known.map(Vec::as_slice).unwrap_or_default();
            logic::tag(user, guild, state.owner, member_roles, &state.roles, &state.rules, wanted)
         }?;
         // Discord's member list crowns the owner itself.
         if found == Kind::Owner && tag == Hook::Member {
            return None;
         }
         Some(Rendered {
            pieces: vec![Piece { text: options.text(found).to_owned(), color: Some(found.color()), icons: Vec::new() }],
            tint:   None,
         })
      })
   }
}
