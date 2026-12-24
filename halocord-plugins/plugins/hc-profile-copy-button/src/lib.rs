//! Copies someone's profile onto yours.
//!
//! The original fills in Discord's profile editor and waits for Save. Phoenix has no hook into
//! that editor, so this saves straight away, asks first and keeps a backup. The original also
//! joins a server by itself to wear its tag. That is left out: the tag is copied only when you
//! are already in the server.

mod logic;

use std::{
   cell::{Cell, RefCell},
   collections::HashMap,
};

use exports::sunbird::plugin::ui_handler::Event;
use logic::{Emoji, Game, Images, Member, Pick, Profile, Status, Styles, Widget};
use sunbird::plugin::{
   discord::get,
   discord_write::{Write, WriteMethod, send},
   gateway::{Filter, Payload, Subscription, subscribe},
   host::{current_user, now},
   http::{Method, Request, fetch},
   json::Value,
   log::{Level, write},
   settings::{Kind, Spec, SwitchSpec, define},
   storage,
   stores::{Cell as Field, sql},
   types::{Icon, Place},
   ui::{
      Action, Align, Button, ButtonStyle, Choice, Component, Dialog, DialogSize, Input, InputStyle,
      MenuAction, MenuTarget, Mounted, Node, Select, SelectEntry, Space, Stack, Text, TextStyle,
      UiError, add_menu_action, choose, current_place, mount, open_dialog, toast,
   },
};
use sunbird_sdk::Slot;

/// Copy Profile outside a server.
const COPY: u32 = 1;
const UNDO: u32 = 2;
/// Copy Profile in a server, with the global and server rows under it.
const COPY_IN: u32 = 3;
const PRESENCE: u32 = 10;
const GUILD: u32 = 11;
const LIST: u32 = 12;
const READY: u32 = 13;
const PLAIN: u32 = 20;
/// The "Copy profile from user" box.
const FROM: u32 = 21;
const FROM_NAME: u32 = 22;
const FROM_CANCEL: u32 = 23;
const FROM_COPY: u32 = 24;
/// The "Upload missing emojis" box.
const MISSING: u32 = 31;
const MISSING_SERVER: u32 = 32;
const MISSING_SKIP: u32 = 33;
const MISSING_UPLOAD: u32 = 34;
/// The settings page's button.
const COPY_FROM: &str = "copyFrom";
const CLAN: &str = "/users/@me/clan";
const BACKUP: &str = "backup";
/// The own game lists from before the first copy that replaced them.
const GAMES: &str = "games";
/// How many people's custom statuses are kept.
const STATUSES: usize = 20_000;
const UNDO_ICON: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="currentColor" d="M9 5 3 10l6 5v-3.5h5.5a4.5 4.5 0 0 1 0 9H8v2h6.5a6.5 6.5 0 0 0 0-13H9V5Z"/></svg>"#;

/// The saved settings. `define_page` words them.
#[derive(sunbird_sdk::Settings)]
#[expect(clippy::struct_excessive_bools, reason = "one switch per profile part")]
struct Options {
   #[setting(key = "copyName", title = "", description = "", default = true)]
   name: bool,
   #[setting(key = "copyAvatar", title = "", description = "", default = true)]
   avatar: bool,
   #[setting(key = "copyBanner", title = "", description = "", default = true)]
   banner: bool,
   #[setting(key = "copyBio", title = "", description = "", default = true)]
   bio: bool,
   #[setting(key = "copyPronouns", title = "", description = "", default = true)]
   pronouns: bool,
   #[setting(key = "copyColors", title = "", description = "", default = true)]
   colors: bool,
   #[setting(key = "copyEffects", title = "", description = "", default = true)]
   effects: bool,
   #[setting(key = "copyStatus", title = "", description = "", default = true)]
   status: bool,
   #[setting(key = "copyTag", title = "", description = "", default = true)]
   tag: bool,
   #[setting(
      key = "copyGameCollection",
      title = "",
      description = "",
      default = false
   )]
   games: bool,
   #[setting(
      key = "clearMissingFields",
      title = "",
      description = "",
      default = true
   )]
   clear: bool,
   #[setting(key = "confirm", title = "", description = "", default = true)]
   confirm: bool,
   #[setting(key = "undoButton", title = "", description = "", default = true)]
   undo: bool,
}

impl Options {
   const fn pick(&self) -> Pick {
      Pick {
         name: self.name,
         avatar: self.avatar,
         banner: self.banner,
         bio: self.bio,
         pronouns: self.pronouns,
         colors: self.colors,
         effects: self.effects,
         clear: self.clear,
         no_face: false,
      }
   }
}

fn switch(key: &str, title: &str, description: &str, default: bool) -> Spec {
   Spec {
      key: key.to_owned(),
      title: title.to_owned(),
      description: (!description.is_empty()).then(|| description.to_owned()),
      kind: Kind::Switch(SwitchSpec {
         default,
         holds: None,
      }),
   }
}

/// The settings page. The derived one has no buttons, so it is put up by hand.
fn define_page() {
   define(&[
      Spec {
         key: COPY_FROM.to_owned(),
         title: "Copy from User".to_owned(),
         description: Some("Copy a profile by user ID or username".to_owned()),
         kind: Kind::Button(None),
      },
      switch("copyName", "Copy the display name", "", true),
      switch("copyAvatar", "Copy the avatar", "", true),
      switch("copyBanner", "Copy the banner", "Needs Nitro", true),
      switch(
         "copyBio",
         "Copy the bio",
         "With Nitro you can upload emojis you are missing to one of your servers. Without it, \
          custom emojis are taken out",
         true,
      ),
      switch("copyPronouns", "Copy the pronouns", "", true),
      switch(
         "copyColors",
         "Copy the profile colours",
         "Needs Nitro",
         true,
      ),
      switch(
         "copyEffects",
         "Copy the profile effect and name style",
         "Needs Nitro",
         true,
      ),
      switch("copyStatus", "Copy the custom status", "", true),
      switch(
         "copyTag",
         "Copy the server tag",
         "Only when you are in that server too. It never joins one for you",
         true,
      ),
      switch(
         "copyGameCollection",
         "Copy the game lists",
         "Favourite game, currently playing, want to play and played games",
         false,
      ),
      switch(
         "clearMissingFields",
         "Clear what they don't have",
         "When they have no banner, bio and so on, clear yours too",
         true,
      ),
      switch(
         "confirm",
         "Ask first",
         "Ask before changing your profile",
         true,
      ),
      switch(
         "undoButton",
         "Undo button",
         "A button by mute and deafen that puts your old profile back, shown while a backup is \
          saved",
         true,
      ),
   ]);
}

/// A copy that has been read and is ready to be saved to your account.
struct Job {
   user: u64,
   me: u64,
   /// Their username.
   name: String,
   from: Profile,
   pick: Pick,
   nitro: bool,
   status: Option<Status>,
   tag: Option<u64>,
   games: Option<Vec<Widget>>,
   options: Options,
}

/// A copy waiting on the "Upload missing emojis" box.
struct Waiting {
   job: Job,
   missing: Vec<Emoji>,
   server: Option<String>,
   _dialog: Mounted,
}

#[derive(Default)]
struct Held {
   rows: Vec<Action>,
   hooks: Vec<Subscription>,
   button: Option<Mounted>,
   statuses: HashMap<u64, Status>,
   /// The "Copy profile from user" box and what is typed in it.
   from: Option<Mounted>,
   typed: String,
   waiting: Option<Waiting>,
}

thread_local! {
   static HELD: RefCell<Held> = RefCell::new(Held::default());
   static BUSY: Cell<bool> = const { Cell::new(false) };
}

fn warn(text: &str) {
   write(Level::Warn, &format!("hc-profile-copy-button: {text}"));
}

/// Where the signed-in account's `what` is stored.
fn slot(what: &str) -> Option<String> {
   current_user().map(|me| format!("{what}.{me}"))
}

fn saved(what: &str) -> Option<String> {
   slot(what).and_then(|key| storage::get(&key))
}

fn save(what: &str, body: &str) -> Result<(), String> {
   let key = slot(what).ok_or("not signed in")?;
   storage::set(&key, body).map_err(|err| format!("backup: {err:?}"))
}

fn forget(what: &str) {
   if let Some(key) = slot(what) {
      storage::delete(&key);
   }
}

/// Before 0.3 one backup was shared by every account. It moves to the account in use.
fn adopt_old_backups() {
   for what in [BACKUP, GAMES] {
      if let Some(old) = storage::get(what)
         && (saved(what).is_some() || save(what, &old).is_ok())
      {
         storage::delete(what);
      }
   }
}

fn row(tag: u32, label: &str, children: &[&str]) -> Option<Action> {
   let choice = |label: &str| Choice {
      label: label.to_owned(),
      icon: None,
      danger: false,
   };
   let row = MenuAction {
      row: choice(label),
      priority: 0,
      conditional: true,
      children: children.iter().copied().map(choice).collect(),
   };
   add_menu_action(tag, MenuTarget::User, &row)
      .inspect_err(|err| warn(&format!("row: {}", err.name())))
      .ok()
}

fn add_rows() {
   let rows = [
      row(COPY, "Copy Profile", &[]),
      row(
         COPY_IN,
         "Copy Profile",
         &["Copy Global Profile", "Copy Server Profile"],
      ),
      row(UNDO, "Put my old profile back", &[]),
   ];
   HELD.with_borrow_mut(|held| held.rows = rows.into_iter().flatten().collect());
}

fn watch_statuses() {
   let mut hooks = Vec::new();
   for (tag, event) in [
      (PRESENCE, "PRESENCE_UPDATE"),
      (GUILD, "GUILD_CREATE"),
      (GUILD, "GUILD_MEMBERS_CHUNK"),
      (LIST, "GUILD_MEMBER_LIST_UPDATE"),
      (READY, "READY"),
      (READY, "READY_SUPPLEMENTAL"),
   ] {
      let all = Filter {
         channel: None,
         guild: None,
         author: None,
      };
      match subscribe(tag, event, all) {
         Ok(hook) => hooks.push(hook),
         Err(err) => warn(&format!("cannot watch {event}: {}", err.name())),
      }
   }
   HELD.with_borrow_mut(|held| held.hooks = hooks);
}

fn button(label: &str, icon: Option<Icon>, style: ButtonStyle, disabled: bool) -> Component {
   Component::Button(Button {
      label: label.to_owned(),
      icon,
      style,
      active: false,
      disabled,
   })
}

/// Shows the undo button while there is something to undo.
fn sync(options: &Options) {
   let show = options.undo && saved(BACKUP).is_some();
   HELD.with_borrow_mut(|held| {
      if show != held.button.is_some() {
         let icon = Some(Icon::Svg(UNDO_ICON.to_owned()));
         held.button = show
            .then(|| {
               let look = button("Put my old profile back", icon, ButtonStyle::Icon, false);
               Node::create(UNDO, &look)
                  .and_then(|node| mount(Slot::AccountActions.name(), &node))
                  .ok()
            })
            .flatten();
      }
   });
}

/// Keeps the custom status in one presence.
fn remember(held: &mut Held, presence: &Value, user: Option<u64>) {
   let user = user
      .or_else(|| presence.get("user").and_then(|user| number(&user, "id")))
      .or_else(|| number(presence, "user_id"));
   let (Some(user), Some(activities)) = (user, presence.get("activities")) else {
      return;
   };
   let custom = activities
      .items()
      .into_iter()
      .find(|activity| activity.get("type").and_then(|kind| kind.integer()) == Some(4));
   let status = custom.map(|activity| {
      let emoji = activity.get("emoji");
      Status {
         text: text(&activity, "state"),
         emoji_name: emoji.as_ref().and_then(|emoji| text(emoji, "name")),
         emoji_id: emoji.as_ref().and_then(|emoji| number(emoji, "id")),
      }
   });
   match status {
      Some(status) => {
         if held.statuses.len() >= STATUSES && !held.statuses.contains_key(&user) {
            held.statuses.clear();
         }
         held.statuses.insert(user, status);
      }
      None => {
         held.statuses.remove(&user);
      }
   }
}

fn remember_all(held: &mut Held, list: Option<Value>) {
   for presence in list.map(|list| list.items()).unwrap_or_default() {
      remember(held, &presence, None);
   }
}

/// The game lists as `/users/{id}/profile` gives them.
fn widgets(json: &Value) -> Vec<Widget> {
   let found = json
      .get("user_profile")
      .and_then(|shown| shown.get("widgets"))
      .or_else(|| json.get("widgets"));
   let Some(found) = found else {
      return Vec::new();
   };
   found
      .items()
      .iter()
      .filter_map(|widget| {
         let data = widget.get("data");
         let games = widget
            .get("games")
            .or_else(|| data.as_ref().and_then(|data| data.get("games")));
         Some(Widget {
            id: text(widget, "id")?,
            kind: text(widget, "type")
               .or_else(|| data.as_ref().and_then(|data| text(data, "type")))?,
            games: games
               .map(|games| {
                  games
                     .items()
                     .iter()
                     .filter_map(|game| {
                        Some(Game {
                           id: text(game, "applicationId")
                              .or_else(|| text(game, "game_id"))
                              .or_else(|| text(game, "application_id"))?,
                           comment: text(game, "comment"),
                           tags: game
                              .get("tags")
                              .map(|tags| tags.items().iter().filter_map(Value::text).collect())
                              .unwrap_or_default(),
                        })
                     })
                     .collect()
               })
               .unwrap_or_default(),
         })
      })
      .collect()
}

fn number(value: &Value, key: &str) -> Option<u64> {
   value.get(key).and_then(|value| value.unsigned())
}

fn text(value: &Value, key: &str) -> Option<String> {
   value
      .get(key)
      .and_then(|value| value.text())
      .filter(|text| !text.is_empty())
}

async fn read(path: String) -> Result<Value, String> {
   let what = path.split('?').next().unwrap_or_default().to_owned();
   let reply = get(path).await.map_err(|err| format!("{what}: {err:?}"))?;
   if reply.status != 200 {
      return Err(format!("{what}: status {}", reply.status));
   }
   Value::parse(&reply.body).ok_or_else(|| format!("{what}: bad reply"))
}

async fn read_profile(user: u64, server: Option<u64>) -> Result<Value, String> {
   let server = server.map_or_else(String::new, |id| format!("&guild_id={id}"));
   read(format!(
      "/users/{user}/profile?with_mutual_guilds=false&with_mutual_friends=false{server}"
   ))
   .await
}

fn profile(json: &Value) -> Result<Profile, String> {
   let account = json.get("user").ok_or("read profile: no user")?;
   let shown = json.get("user_profile");
   let shown = shown.as_ref();
   let styles = account.get("display_name_styles").map(|styles| Styles {
      font: styles.get("font_id").and_then(|id| id.integer()),
      effect: styles.get("effect_id").and_then(|id| id.integer()),
      colors: styles
         .get("colors")
         .map(|colors| colors.items().iter().filter_map(Value::integer).collect())
         .unwrap_or_default(),
   });
   Ok(Profile {
      name: text(&account, "global_name"),
      avatar: text(&account, "avatar"),
      banner: shown
         .and_then(|shown| text(shown, "banner"))
         .or_else(|| text(&account, "banner")),
      bio: shown.and_then(|shown| text(shown, "bio")),
      pronouns: shown.and_then(|shown| text(shown, "pronouns")),
      accent: shown
         .and_then(|shown| shown.get("accent_color"))
         .or_else(|| account.get("accent_color"))
         .and_then(|color| color.integer()),
      theme: shown
         .and_then(|shown| shown.get("theme_colors"))
         .map(|colors| {
            colors
               .items()
               .iter()
               .filter_map(Value::integer)
               .collect::<Vec<_>>()
         })
         .filter(|colors| !colors.is_empty()),
      effect: shown
         .and_then(|shown| shown.get("profile_effect"))
         .and_then(|effect| text(&effect, "sku_id")),
      styles: styles.filter(|styles| *styles != Styles::default()),
      tag: ["clan", "primary_guild"]
         .into_iter()
         .filter_map(|key| account.get(key))
         .find_map(|tag| number(&tag, "identity_guild_id")),
      avatar_in: None,
      banner_in: None,
   })
}

/// Their profile in the server it was read for.
fn member(json: &Value) -> Member {
   let member = json.get("guild_member");
   let shown = json.get("guild_member_profile");
   let find = |key: &str| {
      member
         .as_ref()
         .and_then(|member| text(member, key))
         .or_else(|| shown.as_ref().and_then(|shown| text(shown, key)))
   };
   Member {
      nick: find("nick"),
      avatar: find("avatar"),
      banner: find("banner"),
      bio: find("bio"),
   }
}

async fn download(url: String) -> Result<Vec<u8>, String> {
   let request = Request {
      method: Method::Get,
      url,
      headers: Vec::new(),
      body: None,
   };
   let reply = fetch(request)
      .await
      .map_err(|err| format!("picture: {err:?}"))?;
   if reply.status != 200 {
      return Err(format!("picture: status {}", reply.status));
   }
   Ok(reply.body)
}

async fn picture(
   kind: &str,
   user: u64,
   server: Option<u64>,
   hash: Option<&str>,
   nitro: bool,
) -> Result<Option<String>, String> {
   let Some(hash) = hash else { return Ok(None) };
   let moving = logic::moves(hash, nitro);
   let bytes = download(logic::cdn(kind, user, server, hash, moving)).await?;
   Ok(Some(logic::data_uri(moving, &bytes)))
}

async fn images(user: u64, from: &Profile, pick: Pick, nitro: bool) -> Result<Images, String> {
   let avatar = from.avatar.as_deref().filter(|_| pick.avatar);
   let banner = from.banner.as_deref().filter(|_| pick.banner);
   Ok(Images {
      avatar: picture("avatars", user, from.avatar_in, avatar, nitro).await?,
      banner: picture("banners", user, from.banner_in, banner, nitro).await?,
   })
}

async fn patch(path: &str, body: Option<String>) -> Result<(), String> {
   change(WriteMethod::Patch, path, body).await
}

/// Replaces the own game lists with `theirs`, keeping the old ones for Undo.
async fn copy_games(me: u64, theirs: &[Widget], clear: bool) -> Result<(), String> {
   if theirs.is_empty() && !clear {
      return Ok(());
   }
   if saved(GAMES).is_none() {
      let own = widgets(&read_profile(me, None).await?);
      save(GAMES, &logic::widgets_body(&own))?;
   }
   change(
      WriteMethod::Put,
      "/users/@me/widgets",
      Some(logic::widgets_body(theirs)),
   )
   .await
}

async fn change(method: WriteMethod, path: &str, body: Option<String>) -> Result<(), String> {
   if body.is_some() {
      write_to(method, path, body).await.map(|_| ())
   } else {
      Ok(())
   }
}

/// Sends one change and gives Discord's answer.
async fn write_to(
   method: WriteMethod,
   path: &str,
   body: Option<String>,
) -> Result<Option<Value>, String> {
   let reply = send(Write {
      method,
      path: path.to_owned(),
      body,
   })
   .await
   .map_err(|err| format!("{path}: {err:?}"))?;
   let json = Value::parse(&reply.body);
   if reply.status >= 300 {
      let why = json
         .and_then(|json| text(&json, "message"))
         .unwrap_or_default();
      return Err(format!("{path}: status {} {why}", reply.status));
   }
   Ok(json)
}

/// Your own custom status as the body that puts it back.
async fn own_status() -> Result<String, String> {
   let settings = read("/users/@me/settings".to_owned()).await?;
   let status = settings.get("custom_status").map(|status| Status {
      text: text(&status, "text"),
      emoji_name: text(&status, "emoji_name"),
      emoji_id: number(&status, "emoji_id"),
   });
   Ok(status
      .and_then(|status| logic::status_body(&status, true))
      .unwrap_or_else(|| r#"{"custom_status":null}"#.to_owned()))
}

/// Saves the signed-in profile so Undo can put it back. An older backup is kept, so Undo
/// always goes back to the profile from before the first copy. A backup from before 0.3 gains
/// the parts it lacks, which 0.2 never changed. Gives the backup.
async fn save_backup(me: u64, nitro: bool) -> Result<Value, String> {
   let old = saved(BACKUP).and_then(|old| Value::parse(&old));
   if let Some(old) = &old
      && ["status", "effect", "styles", "tag"]
         .iter()
         .all(|key| old.get(key).is_some())
   {
      return Value::parse(&old.to_text()).ok_or_else(|| "backup: bad JSON".to_owned());
   }
   let own = profile(&read_profile(me, None).await?)?;
   let status = own_status().await.inspect_err(|err| warn(err)).ok();
   let extras = [
      ("status", status),
      ("effect", logic::effect_patch(&own, Pick::ALL)),
      ("styles", logic::styles_patch(&own, Pick::ALL)),
      ("tag", Some(logic::tag_body(own.tag))),
   ];
   let body = if let Some(old) = old {
      for (key, body) in &extras {
         if let Some(body) = body.as_deref().filter(|_| old.get(key).is_none()) {
            old.set(key, body);
         }
      }
      old.to_text()
   } else {
      let pictures = images(me, &own, Pick::ALL, nitro)
         .await
         .map_err(|err| format!("backup {err}"))?;
      let mut bodies = vec![
         ("user", logic::user_patch(&own, Pick::ALL, &pictures)),
         ("profile", logic::profile_patch(&own, Pick::ALL, &pictures)),
      ];
      bodies.extend(extras);
      logic::backup(&bodies, now())
   };
   save(BACKUP, &body)?;
   Value::parse(&body).ok_or_else(|| "backup: bad JSON".to_owned())
}

async fn ask(title: &str, text: &str, yes: &str) -> bool {
   let rows = [
      Choice {
         label: yes.to_owned(),
         icon: None,
         danger: true,
      },
      Choice {
         label: "Cancel".to_owned(),
         icon: None,
         danger: false,
      },
   ];
   choose(
      Some(title.to_owned()),
      Some(text.to_owned()),
      Vec::from(rows),
   )
   .await
      == Some(0)
}

/// Which of someone's profiles to copy.
#[derive(Clone, Copy)]
enum Which {
   Only,
   Global,
   Server(u64),
}

/// Reads someone's profile and works out what to copy. None when there is nothing to do.
async fn prepare(user: u64, which: Which) -> Result<Option<Job>, String> {
   let options = Options::load();
   let me = current_user().ok_or("not signed in")?;
   if me == user {
      toast("That's your own profile");
      return Ok(None);
   }
   let server = if let Which::Server(id) = which {
      Some(id)
   } else {
      None
   };
   let json = read_profile(user, server).await?;
   let mut from = profile(&json)?;
   let name = json
      .get("user")
      .and_then(|user| text(&user, "username"))
      .unwrap_or_default();
   toast(&match which {
      Which::Only => format!("Copying profile from {name}..."),
      Which::Global => format!("Copying global profile from {name}..."),
      Which::Server(_) => format!("Fetching server profile from {name}..."),
   });
   let mut pick = options.pick();
   let mut whole = true;
   if let Some(server) = server {
      let member = member(&json);
      if member.has_any() {
         from = member.over(from, server);
         pick = pick.server_parts();
         whole = false;
      } else {
         toast(&format!(
            "{name} has no server profile here. Copying global profile instead."
         ));
      }
   }
   let nitro = read("/users/@me".to_owned())
      .await?
      .get("premium_type")
      .and_then(|kind| kind.integer())
      .is_some_and(|kind| kind >= 1);
   if !nitro {
      pick = pick.without_nitro();
      if let Some(bio) = from.bio.take() {
         let gone: Vec<_> = logic::emojis(&bio)
            .into_iter()
            .map(|emoji| (emoji, None))
            .collect();
         from.bio = Some(if gone.is_empty() {
            bio
         } else {
            logic::swap_emojis(&bio, &gone)
         })
         .filter(|bio| !bio.is_empty());
      }
   }
   let status = HELD.with_borrow(|held| held.statuses.get(&user).cloned());
   let job = Job {
      user,
      me,
      name,
      status: status.filter(|_| whole && options.status),
      tag: from.tag.filter(|_| whole && options.tag),
      games: (whole && options.games).then(|| widgets(&json)),
      from,
      pick,
      nitro,
      options,
   };
   let games = job.games.as_ref().is_some_and(|games| !games.is_empty());
   if !job.from.has_any(pick) && job.status.is_none() && job.tag.is_none() && !games {
      toast("Nothing to copy from that profile.");
      return Ok(None);
   }
   Ok(Some(job))
}

/// The emojis in `bio` that none of your servers have. Empty when the cache can't be read, so
/// the bio is left alone.
async fn missing_emojis(bio: &str) -> Vec<Emoji> {
   let mut missing = Vec::new();
   for emoji in logic::emojis(bio) {
      let found = sql(
         "SELECT 1 FROM guild_emojis g, json_each(CAST(g.v AS TEXT)) e \
          WHERE json_extract(e.value, '$.id') = ?1 LIMIT 1"
            .to_owned(),
         vec![emoji.id.to_string()],
      )
      .await;
      match found {
         Ok(rows) if rows.rows.is_empty() => missing.push(emoji),
         Ok(_) => {}
         Err(err) => {
            warn(&format!("emoji cache: {err:?}"));
            return Vec::new();
         }
      }
   }
   missing
}

/// Servers where you may add emojis, by name.
async fn servers() -> Result<Vec<SelectEntry>, String> {
   let json = read("/users/@me/guilds".to_owned()).await?;
   let mut found: Vec<SelectEntry> = json
      .items()
      .iter()
      .filter(|guild| {
         let owner = guild
            .get("owner")
            .and_then(|value| value.boolean())
            .unwrap_or(false);
         logic::can_add_emojis(owner, number(guild, "permissions").unwrap_or(0))
      })
      .filter_map(|guild| {
         Some(SelectEntry {
            value: text(guild, "id")?,
            label: text(guild, "name")?,
         })
      })
      .collect();
   found.sort_by_key(|server| server.label.to_lowercase());
   Ok(found)
}

async fn copy_from(user: u64, which: Which) -> Result<(), String> {
   let Some(job) = prepare(user, which).await? else {
      return Ok(());
   };
   let question = format!(
      "Your profile becomes {}'s. Yours is saved first, so you can put it back.",
      job.name
   );
   if job.options.confirm && !ask("Copy this profile?", &question, "Copy it").await {
      return Ok(());
   }
   let missing = match job
      .from
      .bio
      .as_deref()
      .filter(|_| job.pick.bio && job.nitro)
   {
      Some(bio) => missing_emojis(bio).await,
      None => Vec::new(),
   };
   if missing.is_empty() {
      return finish(job).await;
   }
   let servers = servers()
      .await
      .inspect_err(|err| warn(err))
      .unwrap_or_default();
   ask_about_emojis(job, missing, servers).map_err(|err| format!("emoji box: {}", err.name()))
}

/// Saves the copied profile to your account.
async fn finish(job: Job) -> Result<(), String> {
   let kept = save_backup(job.me, job.nitro).await?;
   sync(&job.options);
   let (from, pick) = (&job.from, job.pick);
   let pictures = images(job.user, from, pick, job.nitro).await?;
   let mut results = vec![
      patch("/users/@me", logic::user_patch(from, pick, &pictures)).await,
      patch(
         "/users/@me/profile",
         logic::profile_patch(from, pick, &pictures),
      )
      .await,
      patch("/users/@me/profile", logic::effect_patch(from, pick)).await,
      patch("/users/@me", logic::styles_patch(from, pick)).await,
   ];
   // Without your own status in the backup, Undo could not bring it back.
   if let Some(status) = job.status.filter(|_| kept.get("status").is_some()) {
      results.push(
         patch(
            "/users/@me/settings",
            logic::status_body(&status, job.nitro),
         )
         .await,
      );
   }
   let mut note = "";
   if let Some(server) = job.tag {
      if in_server(server).await {
         results.push(change(WriteMethod::Put, CLAN, Some(logic::tag_body(Some(server)))).await);
      } else {
         note = " Their server tag needs you in that server.";
      }
   }
   if let Some(games) = &job.games {
      results.push(copy_games(job.me, games, job.options.clear).await);
   }
   let failed: Vec<String> = results.into_iter().filter_map(Result::err).collect();
   for err in &failed {
      warn(err);
   }
   toast(&if failed.is_empty() {
      format!(
         "Copied profile from {}. Undo puts yours back.{note}",
         job.name
      )
   } else {
      format!(
         "Part of {}'s profile didn't copy. Undo puts yours back.{note}",
         job.name
      )
   });
   Ok(())
}

async fn in_server(server: u64) -> bool {
   let found = sql(
      "SELECT 1 FROM guilds WHERE k = ?1 LIMIT 1".to_owned(),
      vec![format!("{server:020}")],
   );
   found.await.is_ok_and(|rows| !rows.rows.is_empty())
}

const fn stack(gap: Space, align: Align) -> Stack {
   Stack {
      gap,
      align,
      wrap: false,
   }
}

fn say(root: &Node, value: &str, style: TextStyle) -> Result<(), UiError> {
   let text = Text {
      value: value.to_owned(),
      style,
      color: None,
   };
   root.insert(&Node::create(PLAIN, &Component::Text(text))?, None);
   Ok(())
}

/// A small box with `first` and the main button under it.
fn small_box(
   title: &str,
   root: &Node,
   first: (u32, &str),
   main: (u32, &str, bool),
) -> Result<Mounted, UiError> {
   let footer = Node::create(PLAIN, &Component::Row(stack(Space::Sm, Align::End)))?;
   let first_look = button(first.1, None, ButtonStyle::Secondary, false);
   footer.insert(&Node::create(first.0, &first_look)?, None);
   let main_look = button(main.1, None, ButtonStyle::Primary, main.2);
   footer.insert(&Node::create(main.0, &main_look)?, None);
   let dialog = Dialog {
      title: title.to_owned(),
      subtitle: None,
      size: DialogSize::Small,
   };
   open_dialog(&dialog, root, Some(&footer))
}

/// Asks where to upload the emojis you are missing. `answer_emojis` carries on.
fn ask_about_emojis(
   job: Job,
   missing: Vec<Emoji>,
   servers: Vec<SelectEntry>,
) -> Result<(), UiError> {
   let root = Node::create(
      MISSING,
      &Component::Column(stack(Space::Sm, Align::Stretch)),
   )?;
   let count = missing.len();
   let plural = if count == 1 { "" } else { "s" };
   say(
      &root,
      &format!("The bio contains {count} custom emoji{plural} you don't have access to:"),
      TextStyle::Body,
   )?;
   let names: Vec<String> = missing
      .iter()
      .map(|emoji| {
         format!(
            "{}:{}:",
            if emoji.animated { "(animated) " } else { "" },
            emoji.name
         )
      })
      .collect();
   say(&root, &names.join(", "), TextStyle::Muted)?;
   say(
      &root,
      "Select a server to upload them to, or skip to remove them from the bio.",
      TextStyle::Body,
   )?;
   let server = servers.first().map(|server| server.value.clone());
   if server.is_some() {
      let select = Select {
         entries: servers,
         selected: server.clone(),
      };
      root.insert(&Node::create_select(MISSING_SERVER, &select)?, None);
   } else {
      say(
         &root,
         "You don't have Manage Expressions permission in any server.",
         TextStyle::Body,
      )?;
   }
   let dialog = small_box(
      "Upload missing emojis",
      &root,
      (MISSING_SKIP, "Skip (remove from bio)"),
      (MISSING_UPLOAD, "Upload & Continue", server.is_none()),
   )?;
   HELD.with_borrow_mut(|held| {
      held.waiting = Some(Waiting {
         job,
         missing,
         server,
         _dialog: dialog,
      });
   });
   Ok(())
}

/// Uploads one emoji and gives its new id.
async fn upload(server: &str, emoji: &Emoji) -> Result<u64, String> {
   let bytes = download(emoji.url()).await?;
   let path = format!("/guilds/{server}/emojis");
   let made = write_to(
      WriteMethod::Post,
      &path,
      Some(logic::emoji_body(emoji, &bytes)),
   )
   .await?;
   made
      .and_then(|made| number(&made, "id"))
      .ok_or_else(|| "emoji: no id".to_owned())
}

/// Carries on with the waiting copy once the emoji box is answered.
async fn answer_emojis(upload_them: bool) {
   let Some(waiting) = HELD.with_borrow_mut(|held| held.waiting.take()) else {
      return;
   };
   let Waiting {
      mut job,
      missing,
      server,
      _dialog: dialog,
   } = waiting;
   drop(dialog);
   let server = server.filter(|_| upload_them);
   let mut changes = Vec::new();
   for emoji in missing {
      let new = match &server {
         Some(server) => upload(server, &emoji)
            .await
            .inspect_err(|err| warn(err))
            .ok(),
         None => None,
      };
      changes.push((emoji, new));
   }
   job.from.bio = job
      .from
      .bio
      .map(|bio| logic::swap_emojis(&bio, &changes))
      .filter(|bio| !bio.is_empty());
   let done = finish(job).await;
   report(done, "Failed to copy profile.");
   BUSY.set(false);
}

/// Opens the box that copies by user ID or username.
fn open_from() -> Result<(), UiError> {
   let root = Node::create(FROM, &Component::Column(stack(Space::Sm, Align::Stretch)))?;
   say(
      &root,
      "Enter a user ID or a cached username. Your own profile is saved first, so you can put it \
       back.",
      TextStyle::Body,
   )?;
   let input = Input {
      initial: String::new(),
      placeholder: "User ID or username".to_owned(),
      style: InputStyle::Plain,
      multiline: false,
   };
   root.insert(&Node::create(FROM_NAME, &Component::Input(input))?, None);
   let dialog = small_box(
      "Copy profile from user",
      &root,
      (FROM_CANCEL, "Cancel"),
      (FROM_COPY, "Copy", false),
   )?;
   HELD.with_borrow_mut(|held| {
      held.typed.clear();
      held.from = Some(dialog);
   });
   Ok(())
}

/// The person `typed` names: an id, or the username, display name or tag of someone cached.
async fn find_user(typed: &str) -> Option<u64> {
   if let Some(id) = logic::user_id(typed) {
      return Some(id);
   }
   let rows = sql(
      "SELECT id FROM (SELECT json_extract(CAST(v AS TEXT), '$.id') AS id, \
       lower(json_extract(CAST(v AS TEXT), '$.username')) AS name, \
       lower(json_extract(CAST(v AS TEXT), '$.global_name')) AS shown, \
       json_extract(CAST(v AS TEXT), '$.discriminator') AS tag FROM users) \
       WHERE name = ?1 OR shown = ?1 OR name || '#' || tag = ?1 ORDER BY name = ?1 DESC LIMIT 1"
         .to_owned(),
      vec![typed.trim_start_matches('@').to_lowercase()],
   )
   .await
   .inspect_err(|err| warn(&format!("find user: {err:?}")))
   .ok()?;
   match rows.rows.first()?.first()? {
      Field::Text(id) => id.parse().ok(),
      Field::Integer(id) => u64::try_from(*id).ok(),
      _ => None,
   }
}

/// Copies whoever is typed in the box.
async fn copy_typed() {
   let typed = HELD.with_borrow(|held| held.typed.trim().to_owned());
   if typed.is_empty() {
      return;
   }
   let Some(user) = find_user(&typed).await else {
      toast(&format!(
         "No cached user matches \"{typed}\". Try a user ID."
      ));
      return;
   };
   let dialog = HELD.with_borrow_mut(|held| held.from.take());
   if dialog.is_none() {
      return;
   }
   drop(dialog);
   copy(user, Which::Only).await;
}

async fn undo() -> Result<(), String> {
   let Some(kept) = saved(BACKUP) else {
      toast("No saved profile to put back");
      return Ok(());
   };
   let question = "Your profile goes back to how it was before the copy.";
   if !ask("Put your old profile back?", question, "Put it back").await {
      return Ok(());
   }
   let kept = Value::parse(&kept).ok_or("backup: bad JSON")?;
   let body = |key: &str| {
      kept
         .get(key)
         .map(|value| value.to_text())
         .filter(|text| text != "null")
   };
   patch("/users/@me", body("user")).await?;
   patch("/users/@me/profile", body("profile")).await?;
   change(WriteMethod::Put, "/users/@me/widgets", saved(GAMES)).await?;
   // Accounts without Nitro may be refused some of these, and then never had them changed.
   for done in [
      patch("/users/@me/profile", body("effect")).await,
      patch("/users/@me", body("styles")).await,
      patch("/users/@me/settings", body("status")).await,
      change(WriteMethod::Put, CLAN, body("tag")).await,
   ] {
      report(done, "");
   }
   forget(GAMES);
   forget(BACKUP);
   sync(&Options::load());
   toast("Your old profile is back");
   Ok(())
}

/// Logs a failure and says `words`, when there are any.
fn report(done: Result<(), String>, words: &str) {
   if let Err(err) = done {
      warn(&err);
      if !words.is_empty() {
         toast(words);
      }
   }
}

async fn copy(user: u64, which: Which) {
   if BUSY.replace(true) {
      toast("Still busy with the last copy");
      return;
   }
   let done = copy_from(user, which).await;
   let server = matches!(which, Which::Server(_));
   report(
      done,
      if server {
         "Failed to copy server profile."
      } else {
         "Failed to copy profile."
      },
   );
   BUSY.set(HELD.with_borrow(|held| held.waiting.is_some()));
}

async fn put_back() {
   if BUSY.replace(true) {
      toast("Still busy with the last copy");
      return;
   }
   report(
      undo().await,
      "Couldn't put your old profile back. It is still saved",
   );
   BUSY.set(false);
}

struct ProfileCopyButton;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [discord_read, discord_write, gateway, http],
   description: "Right-click a person to copy their profile onto yours: avatar, banner, name, bio, pronouns, colours, effect, name style, status and server tag. Saves yours first so Undo puts it back",
   warning: "Changes your own profile. Your current one is saved first and Undo puts it back",
   version: "0.3.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for ProfileCopyButton {
   async fn init() -> Result<(), String> {
      define_page();
      add_rows();
      watch_statuses();
      adopt_old_backups();
      sync(&Options::load());
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, options: Options) {
      sync(&options);
   }

   async fn setting_pressed(key: String) {
      if key == COPY_FROM
         && let Err(err) = open_from()
      {
         warn(&format!("copy box: {}", err.name()));
         toast("Couldn't open the copy box");
      }
   }

   async fn account_switched(_user: u64) {
      let waiting = HELD.with_borrow_mut(|held| {
         held.statuses.clear();
         held.waiting.take()
      });
      if waiting.is_some() {
         BUSY.set(false);
      }
      adopt_old_backups();
      sync(&Options::load());
   }

   async fn gateway_event(tag: u32, payload: &Payload) {
      let json = payload.json();
      HELD.with_borrow_mut(|held| match tag {
         PRESENCE => remember(held, &json, None),
         GUILD => remember_all(held, json.get("presences")),
         LIST => {
            for op in json.get("ops").map(|ops| ops.items()).unwrap_or_default() {
               let rows = op
                  .get("items")
                  .map(|items| items.items())
                  .unwrap_or_default();
               for member in rows
                  .into_iter()
                  .chain(op.get("item"))
                  .filter_map(|row| row.get("member"))
               {
                  let user = member.get("user").and_then(|user| number(&user, "id"));
                  if let Some(presence) = member.get("presence") {
                     remember(held, &presence, user);
                  }
               }
            }
         }
         _ => {
            remember_all(held, json.get("presences"));
            if let Some(merged) = json.get("merged_presences") {
               remember_all(held, merged.get("friends"));
               for guild in merged
                  .get("guilds")
                  .map(|guilds| guilds.items())
                  .unwrap_or_default()
               {
                  remember_all(held, Some(guild));
               }
            }
         }
      });
   }

   fn menu_action_visible(tag: u32, target: MenuTarget, user: u64) -> bool {
      let other = current_user() != Some(user);
      target == MenuTarget::User
         && match tag {
            COPY => other && current_place().guild.is_none(),
            COPY_IN => other && current_place().guild.is_some(),
            UNDO => saved(BACKUP).is_some(),
            _ => false,
         }
   }

   fn menu_children(_tag: u32, _target: MenuTarget, _id: u64) -> Vec<Choice> {
      Vec::new()
   }

   async fn menu_action(tag: u32, child: Option<u32>, _target: MenuTarget, user: u64) {
      match (tag, child, current_place().guild) {
         (UNDO, ..) => put_back().await,
         (COPY_IN, Some(1), Some(server)) => copy(user, Which::Server(server)).await,
         (COPY_IN, ..) => copy(user, Which::Global).await,
         _ => copy(user, Which::Only).await,
      }
   }

   async fn ui_event(tag: u32, event: Event, _place: Place) {
      match (tag, event) {
         (UNDO, Event::Press) => put_back().await,
         (FROM_NAME, Event::Input(typed)) => HELD.with_borrow_mut(|held| held.typed = typed),
         (FROM_NAME, Event::Submit(typed)) => {
            HELD.with_borrow_mut(|held| held.typed = typed);
            copy_typed().await;
         }
         (FROM_COPY, Event::Press) => copy_typed().await,
         (FROM_CANCEL, Event::Press) | (FROM, Event::Dismissed) => {
            drop(HELD.with_borrow_mut(|held| held.from.take()));
         }
         (MISSING_SERVER, Event::Input(server)) => HELD.with_borrow_mut(|held| {
            if let Some(waiting) = &mut held.waiting {
               waiting.server = Some(server);
            }
         }),
         (MISSING_UPLOAD, Event::Press) => answer_emojis(true).await,
         (MISSING_SKIP, Event::Press) | (MISSING, Event::Dismissed) => answer_emojis(false).await,
         _ => {}
      }
   }
}
