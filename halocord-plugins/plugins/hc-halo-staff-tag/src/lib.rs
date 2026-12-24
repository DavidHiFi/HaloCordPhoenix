//! Staff Tag: Halo's StaffTag. In the server that is open, its owner, anyone holding Administrator
//! and anyone holding a permission to moderate or manage get a crown after their name on messages,
//! in the member list and under voice channels, in their role colour, and a badge on their profile
//! opened in that server. Roles come from what Discord already keeps for the server, so nothing is
//! asked of Discord. Someone whose roles aren't known yet gets no mark.
mod logic;

use std::{
   cell::RefCell,
   collections::{
      HashMap,
      HashSet,
   },
};

use logic::{
   Kind,
   Role,
};
use sunbird::plugin::{
   discord::{
      Interceptor,
      Method,
      Request,
      Response,
      Route,
   },
   discord_write::intercept_responses,
   entities::Body,
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::{
      current_user,
      defer,
      sleep,
   },
   json::{
      Kind as JsonKind,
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
      key = "owners",
      title = "Mark owners",
      description = "The server's owner (the member list marks them already)",
      default = true
   )]
   owners:           bool,
   #[setting(
      key = "admins",
      title = "Mark admins",
      description = "Anyone holding Administrator",
      default = true
   )]
   admins:           bool,
   #[setting(
      key = "management",
      title = "Mark moderators",
      description = "Anyone who can manage the server, channels, roles, messages, threads or events, or kick, ban, mute, deafen or move people",
      default = true
   )]
   management:       bool,
   #[setting(
      key = "messages",
      title = "On messages",
      description = "After the author's name on messages",
      default = true
   )]
   messages:         bool,
   #[setting(
      key = "memberList",
      title = "In the member list",
      description = "After names in the member list",
      default = true
   )]
   member_list:      bool,
   #[setting(
      key = "voiceList",
      title = "Under voice channels",
      description = "After the names of people in voice channels (needs a HaloCord with the voice-user decoration)",
      default = true
   )]
   voice_list:       bool,
   #[setting(
      key = "profiles",
      title = "On profiles",
      description = "A crown badge, with the label as its tooltip, on a profile opened in the server",
      default = true
   )]
   profiles:         bool,
   #[setting(
      key = "useCrown",
      title = "Crown",
      description = "A crown; off shows the label as text",
      default = true
   )]
   crown:            bool,
   #[setting(
      key = "useRoleColor",
      title = "Role colour",
      description = "In the person's role colour; off uses gold, silver and bronze",
      default = true
   )]
   role_color:       bool,
   #[setting(
      key = "ownerLabel",
      title = "Owner label",
      description = "The text shown for owners without the crown, and their profile badge's tooltip",
      default = "Owner"
   )]
   owner_label:      String,
   #[setting(
      key = "adminLabel",
      title = "Admin label",
      description = "The text shown for admins without the crown, and their profile badge's tooltip",
      default = "Admin"
   )]
   admin_label:      String,
   #[setting(
      key = "managementLabel",
      title = "Moderator label",
      description = "The text shown for moderators without the crown, and their profile badge's tooltip",
      default = "Management"
   )]
   management_label: String,
   #[setting(
      key = "ignoreBots",
      title = "Skip bots",
      description = "No mark on bots",
      default = false
   )]
   ignore_bots:      bool,
   #[setting(
      key = "ignoreSelf",
      title = "Skip yourself",
      description = "No mark on you",
      default = false
   )]
   ignore_self:      bool,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Created,
   Author,
   Member,
   Tick,
   Profile,
   Voice,
   VoiceState,
   Lookup,
}

const CROWN: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M3 7l4.5 4L12 4l4.5 7L21 7l-2 11H5z"/></svg>"#;
/// The profile badge's picture (Twemoji's crown, CC-BY 4.0): Desktop Phoenix draws profile badges
/// from an image address, never from an SVG a plugin hands it.
const CROWN_PNG: &str = "https://cdn.jsdelivr.net/gh/jdecked/twemoji@15.1.0/assets/72x72/1f451.png";
/// The decoration after names of people in voice channels. Only a Sunbird whose loader has the
/// voice row hook takes it; elsewhere `decorate` refuses it and the other places still work.
const VOICE_USER: &str = "voice-user";

#[derive(Default)]
struct State {
   guild:     Option<u64>,
   /// The open channel and its server, as last looked up in the cache.
   place:     Option<(u64, Option<u64>)>,
   owner:     Option<u64>,
   roles:     HashMap<u64, Role>,
   members:   HashMap<u64, Vec<u64>>,
   bots:      HashSet<u64>,
   /// People looked up one by one in the cache since the open server last changed.
   asked:     HashSet<u64>,
   author:    Option<Decorator>,
   member:    Option<Decorator>,
   voice:     Option<Decorator>,
   hooks:     Vec<Subscription>,
   intercept: Option<Interceptor>,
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

/// A server's owner and roles, from Phoenix's cache.
async fn server(guild: u64) -> (Option<u64>, HashMap<u64, Role>) {
   let mut owner = None;
   let mut roles = HashMap::new();
   let rows = sql("SELECT CAST(v AS TEXT) FROM guilds WHERE k = ?".to_owned(), vec![logic::guild_key(guild)])
      .await
      .map(|rows| rows.rows)
      .unwrap_or_default();
   if let Some(Cell::Text(text)) = rows.first().and_then(|row| row.first())
      && let Some(json) = Value::parse(text)
   {
      owner = json.get("properties").and_then(|properties| properties.get("owner_id")).as_ref().and_then(snowflake);
      for role in json.get("roles").map(|list| list.items()).unwrap_or_default() {
         let Some(id) = role.get("id").as_ref().and_then(snowflake) else { continue };
         let color = role
            .get("colors")
            .and_then(|colors| colors.get("primary_color"))
            .or_else(|| role.get("color"))
            .and_then(|color| color.unsigned())
            .and_then(|color| u32::try_from(color).ok())
            .unwrap_or(0);
         roles.insert(id, Role {
            permissions: role.get("permissions").as_ref().and_then(snowflake).unwrap_or(0),
            color,
            position: role.get("position").and_then(|position| position.integer()).unwrap_or(0),
         });
      }
   }
   (owner, roles)
}

/// The member rows of `pattern` (`LIKE`, over `<guild:020>:<user:020>` keys): each one's roles,
/// and which are bots.
async fn member_rows(pattern: String) -> (HashMap<u64, Vec<u64>>, HashSet<u64>) {
   // The member's id is the key's second half, not a field of the row.
   let query = "SELECT ltrim(substr(k, 22), '0'), json_extract(CAST(v AS TEXT), '$.roles'), \
                json_extract(CAST(v AS TEXT), '$.user.bot') FROM members WHERE k LIKE ?";
   let rows = sql(query.to_owned(), vec![pattern]).await.map(|rows| rows.rows).unwrap_or_default();
   let mut members = HashMap::new();
   let mut bots = HashSet::new();
   for row in rows {
      let user = match row.first() {
         Some(Cell::Text(text)) => text.parse().ok(),
         Some(Cell::Integer(number)) => u64::try_from(*number).ok(),
         _ => None,
      };
      let Some(user) = user else { continue };
      let member_roles = match row.get(1) {
         Some(Cell::Text(text)) => ids(Value::parse(text)),
         _ => Vec::new(),
      };
      if matches!(row.get(2), Some(Cell::Integer(1))) {
         bots.insert(user);
      }
      members.insert(user, member_roles);
   }
   (members, bots)
}

/// The open server's owner, roles and the members Discord keeps, from its cache.
async fn load(guild: u64) -> (Option<u64>, HashMap<u64, Role>, HashMap<u64, Vec<u64>>, HashSet<u64>) {
   let (owner, roles) = server(guild).await;
   let (members, bots) = member_rows(logic::members_pattern(guild)).await;
   (owner, roles, members, bots)
}

/// The server a channel belongs to, from the key Phoenix's cache files the channel under.
async fn guild_of(channel: u64) -> Option<u64> {
   let query = "SELECT k FROM channels WHERE k LIKE ? LIMIT 1".to_owned();
   let rows = sql(query, vec![logic::channel_pattern(channel)]).await.ok()?.rows;
   match rows.first()?.first()? {
      Cell::Text(key) => logic::guild_in_key(key),
      _ => None,
   }
}

/// The open server. Sunbird's desktop place names only the channel (its `guild` is always
/// empty there), so the server comes from the channel's cache key, looked up once per channel.
async fn open_guild() -> (Option<u64>, Option<u64>) {
   let place = current_place();
   let Some(channel) = place.channel else {
      return (None, place.guild);
   };
   if place.guild.is_some() {
      return (Some(channel), place.guild);
   }
   if let Some(guild) = STATE.with_borrow(|state| state.place.filter(|(known, _)| *known == channel).map(|(_, guild)| guild)) {
      return (Some(channel), guild);
   }
   let guild = guild_of(channel).await;
   STATE.with_borrow_mut(|state| state.place = Some((channel, guild)));
   (Some(channel), guild)
}

/// Follows the open server, loading its roles when it changes.
async fn follow() {
   let (channel, guild) = open_guild().await;
   if STATE.with_borrow(|state| state.guild) != guild {
      let loaded = match guild {
         Some(guild) => load(guild).await,
         None => Default::default(),
      };
      // Another chat may have opened while the cache answered; the next look loads that one.
      if current_place().channel == channel {
         if guild.is_some() {
            let staff = loaded
               .2
               .iter()
               .filter(|(user, roles)| logic::kind(**user, guild.unwrap_or(0), loaded.0, roles, &loaded.1).is_some())
               .count();
            write(
               Level::Info,
               &format!("hc-halo-staff-tag: open server has {} roles, {} known members, {staff} staff", loaded.1.len(), loaded.2.len()),
            );
         }
         STATE.with_borrow_mut(|state| {
            state.guild = guild;
            (state.owner, state.roles, state.members, state.bots) = loaded;
            state.asked.clear();
            redraw(state, None);
         });
      }
   }
}

/// The label a kind of staff shows.
fn label(options: &Options, kind: Kind) -> &str {
   match kind {
      Kind::Owner => &options.owner_label,
      Kind::Admin => &options.admin_label,
      Kind::Management => &options.management_label,
   }
}

/// Whether `options` mark `kind` at all.
const fn marked(options: &Options, kind: Kind) -> bool {
   match kind {
      Kind::Owner => options.owners,
      Kind::Admin => options.admins,
      Kind::Management => options.management,
   }
}

/// What `user` is on `guild`, for a profile opened there: roles from the profile's own
/// `guild_member` where it has them, else from what the plugin knows.
async fn profile_kind(guild: u64, user: u64, profile: &Value) -> Option<Kind> {
   // Only a `roles` array the profile actually carries (even empty) overrides what is known.
   let from_profile = profile
      .get("guild_member")
      .and_then(|member| member.get("roles"))
      .filter(|roles| roles.kind() == JsonKind::Array)
      .map(|roles| ids(Some(roles)));
   let open = STATE.with_borrow(|state| {
      (state.guild == Some(guild)).then(|| (state.owner, state.roles.clone(), state.members.get(&user).cloned()))
   });
   let (owner, roles, known) = match open {
      Some(open) => open,
      None => {
         let (owner, roles) = server(guild).await;
         (owner, roles, None)
      },
   };
   let member_roles = from_profile.or(known);
   if member_roles.is_none() && owner != Some(user) {
      return None;
   }
   logic::kind(user, guild, owner, &member_roles.unwrap_or_default(), &roles)
}

struct StaffTag;

#[sunbird_sdk::plugin(
   platform: "desktop",
   tags: Hook,
   settings: Options,
   grants: [gateway, discord_write, http],
   description: "Marks a server's owner, admins and moderators with a crown after their name on messages, in the member list and in voice channels, and a badge on their profile",
   version: "0.2.4",
   author: "Halo",
)]
impl Plugin for StaffTag {
   async fn init() -> Result<(), String> {
      let created = subscribe(Hook::Created.into(), Event::MessageCreate.name(), Filter { channel: None, guild: None, author: None })
         .map_err(|err| format!("messages: {}", err.name()))?;
      let voice_states =
         subscribe(Hook::VoiceState.into(), Event::VoiceStateUpdate.name(), Filter { channel: None, guild: None, author: None })
            .map_err(|err| format!("voice states: {}", err.name()))?;
      let author = decorate(Hook::Author.into(), Decoration::AuthorName.name(), 0)
         .map_err(|err| format!("author-name: {}", err.name()))?;
      let member = decorate(Hook::Member.into(), Decoration::MemberName.name(), 0)
         .map_err(|err| format!("member-name: {}", err.name()))?;
      let voice = match decorate(Hook::Voice.into(), VOICE_USER, 0) {
         Ok(voice) => {
            write(Level::Info, "hc-halo-staff-tag: marking people in voice channels");
            Some(voice)
         },
         Err(err) => {
            write(
               Level::Info,
               &format!("hc-halo-staff-tag: this HaloCord has no voice-user decoration ({}); voice channels stay unmarked", err.name()),
            );
            None
         },
      };
      let intercept =
         intercept_responses(Hook::Profile.into(), &Route { method: Some(Method::Get), endpoint: sunbird_sdk::Api::Profile.into() });
      STATE.with_borrow_mut(|state| {
         state.hooks = vec![created, voice_states];
         state.author = Some(author);
         state.member = Some(member);
         state.voice = voice;
         state.intercept = Some(intercept);
      });
      follow().await;
      defer(Hook::Tick.into(), 0);
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, _settings: Options) {
      STATE.with_borrow(|state| redraw(state, None));
   }

   async fn deferred(tag: Hook, id: u64) {
      match tag {
         Hook::Tick => {
            // `place_changed` tells of another chat; this sees the chat close.
            sleep(2000).await;
            follow().await;
            defer(Hook::Tick.into(), 0);
         },
         Hook::Lookup => {
            // Someone in a voice channel or on the screen whose member row Phoenix may keep
            // though the open server's first load came before it.
            let Some(guild) = STATE.with_borrow(|state| state.guild) else { return };
            let (members, bots) = member_rows(format!("{}:{id:020}", logic::guild_key(guild))).await;
            STATE.with_borrow_mut(|state| {
               if state.guild != Some(guild) {
                  return;
               }
               let Some(member_roles) = members.get(&id) else { return };
               state.members.insert(id, member_roles.clone());
               if bots.contains(&id) {
                  state.bots.insert(id);
               }
               redraw(state, Some(id));
            });
         },
         _ => {},
      }
   }

   async fn place_changed(_place: sunbird::plugin::types::Place) {
      follow().await;
   }

   async fn gateway_event(tag: Hook, payload: &Payload) {
      let json = payload.json();
      let Some(guild) = json.get("guild_id").as_ref().and_then(snowflake) else { return };
      let (user, bot) = if tag == Hook::VoiceState {
         let user = json.get("user_id").as_ref().and_then(snowflake);
         let bot = json.get("member").and_then(|member| member.get("user")).and_then(|user| user.get("bot"));
         (user, bot)
      } else {
         (payload.author(), json.get("author").and_then(|author| author.get("bot")))
      };
      let Some(user) = user else { return };
      let Some(member) = json.get("member") else { return };
      let member_roles = ids(member.get("roles"));
      let bot = bot.and_then(|bot| bot.boolean()).unwrap_or(false);
      STATE.with_borrow_mut(|state| {
         if state.guild != Some(guild) || state.members.get(&user) == Some(&member_roles) {
            return;
         }
         state.members.insert(user, member_roles);
         if bot {
            state.bots.insert(user);
         }
         redraw(state, Some(user));
      });
   }

   async fn discord_rewrite_response(_tag: Hook, request: Request, status: u16, body: &Body) -> Option<Response> {
      let options = Options::load();
      if !options.profiles || !(200..300).contains(&status) {
         return None;
      }
      let user = request.user?;
      if options.ignore_self && current_user() == Some(user) {
         return None;
      }
      let guild = match logic::query_guild(&request.query) {
         Some(guild) => guild,
         None => STATE.with_borrow(|state| state.guild)?,
      };
      let text = body.text()?;
      let profile = Value::parse(&text)?;
      let bot = profile.get("user").and_then(|user| user.get("bot")).and_then(|bot| bot.boolean()).unwrap_or(false);
      if options.ignore_bots && bot {
         return None;
      }
      let kind = profile_kind(guild, user, &profile).await?;
      if !marked(&options, kind) {
         return None;
      }
      let id = "hc-halo-staff-tag";
      let listed = profile.get("badges");
      let mine = listed
         .as_ref()
         .map(|badges| badges.items())
         .unwrap_or_default()
         .iter()
         .any(|badge| badge.get("id").and_then(|known| known.text()).as_deref() == Some(id));
      if mine {
         return None;
      }
      let entry = logic::badge(id, label(&options, kind), &logic::badge_icon(CROWN_PNG));
      Some(Response { status, body: logic::add_badge(&text, &entry, listed.is_some())? })
   }

   fn render(tag: Hook, user: u64) -> Option<Rendered> {
      let options = Options::load();
      let wanted_here = match tag {
         Hook::Author => options.messages,
         Hook::Member => options.member_list,
         Hook::Voice => options.voice_list,
         _ => false,
      };
      if !wanted_here || (options.ignore_self && current_user() == Some(user)) {
         return None;
      }
      let (kind, role_color) = STATE.with_borrow_mut(|state| {
         let guild = state.guild?;
         if options.ignore_bots && state.bots.contains(&user) {
            return None;
         }
         let known = state.members.get(&user);
         if known.is_none() && state.owner != Some(user) {
            // People in voice often never wrote or showed in the member list: look them up once.
            if state.asked.insert(user) {
               defer(Hook::Lookup.into(), user);
            }
            return None;
         }
         let member_roles = known.map(Vec::as_slice).unwrap_or_default();
         let kind = logic::kind(user, guild, state.owner, member_roles, &state.roles)?;
         Some((kind, logic::role_color(member_roles, &state.roles)))
      })?;
      // The member list crowns the owner itself.
      if !marked(&options, kind) || (kind == Kind::Owner && tag == Hook::Member) {
         return None;
      }
      let color = if options.role_color { role_color.unwrap_or(kind.color()) } else { kind.color() };
      let icons = if options.crown {
         vec![Glyph { art: GlyphArt::Svg(CROWN.to_owned()), color: Some(color), uri: None }]
      } else {
         Vec::new()
      };
      Some(Rendered { pieces: vec![Piece { text: label(&options, kind).to_owned(), color: Some(color), icons }], tint: None })
   }
}
