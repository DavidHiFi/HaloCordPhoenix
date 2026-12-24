//! Custom Profile: how your own profile looks, on your own screen only. A port of TestCord's
//! CustomProfile.
//!
//! The original patches the client's user and profile stores. Desktop Phoenix has no such patches,
//! so this changes the answer to the client's own request for your profile as it arrives, renames
//! you on your messages with a local rename, and hands the client a copy of your own account with
//! the new name, which is where the profile card and the user area read it. Nothing is sent to
//! Discord. Emptying a name shows the real one again at once. A plugin is not told when it is
//! turned off, so the account's name then stays until Discord restarts.
//!
//! Left out: copying another person's profile (it would pass you off as them), the email and phone
//! fields, and the account age, which the client works out from your id.

mod logic;

use std::cell::{
   Cell,
   RefCell,
};

use exports::sunbird::plugin::rewrite_handler::Verdict;
use hcs_logic::{
   json::{
      array,
      string,
   },
   time::from_days,
};
use logic::{
   Date,
   Flag,
};
use sunbird::plugin::{
   discord::{
      Endpoint,
      Interceptor,
      Method,
      Pattern,
      Request,
      Response,
      Route,
      get,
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
   rewrite::{
      LocalOverride,
      enqueue,
      intercept,
      rename_user,
   },
   storage,
};
use sunbird_sdk::Event;

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Nitro {
   #[choice(value = "real", label = "As it really is")]
   Real,
   #[choice(value = "none", label = "Hidden")]
   None,
   #[choice(value = "0", label = "Nitro")]
   New,
   #[choice(value = "1", label = "Bronze (1 month)")]
   Bronze,
   #[choice(value = "2", label = "Silver (2 months)")]
   Silver,
   #[choice(value = "3", label = "Gold (3 months)")]
   Gold,
   #[choice(value = "6", label = "Platinum (6 months)")]
   Platinum,
   #[choice(value = "12", label = "Diamond (12 months)")]
   Diamond,
   #[choice(value = "24", label = "Emerald (24 months)")]
   Emerald,
   #[choice(value = "36", label = "Ruby (36 months)")]
   Ruby,
   #[choice(value = "72", label = "Opal (72 months)")]
   Opal,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Boost {
   #[choice(value = "real", label = "As it really is")]
   Real,
   #[choice(value = "none", label = "Hidden")]
   None,
   #[choice(value = "1", label = "1 month")]
   One,
   #[choice(value = "2", label = "2 months")]
   Two,
   #[choice(value = "3", label = "3 months")]
   Three,
   #[choice(value = "6", label = "6 months")]
   Six,
   #[choice(value = "9", label = "9 months")]
   Nine,
   #[choice(value = "12", label = "12 months")]
   Twelve,
   #[choice(value = "15", label = "15 months")]
   Fifteen,
   #[choice(value = "18", label = "18 months")]
   Eighteen,
   #[choice(value = "24", label = "24 months")]
   TwentyFour,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(key = "displayName", title = "Display name", description = "Shown on your profile, your user area and your messages. Empty it to see the real one again", default = "")]
   display_name:  String,
   #[setting(key = "username", title = "Username", description = "Shown on your profile. Empty it to see the real one again", default = "")]
   username:      String,
   #[setting(key = "pronouns", title = "Pronouns", description = "Empty keeps the real ones", default = "")]
   pronouns:      String,
   #[setting(key = "bio", title = "About me", description = "Empty keeps the real one", default = "")]
   bio:           String,
   #[setting(key = "colour1", title = "First colour", description = "The profile's main colour, like #89b4fa. Empty keeps the real one", default = "")]
   first_colour:  String,
   #[setting(key = "colour2", title = "Second colour", description = "The profile's second colour. Empty uses the first one", default = "")]
   second_colour: String,
   #[setting(key = "avatarUrl", title = "Profile picture", description = "A picture address starting with https. Empty it to see the real one again", default = "")]
   avatar:        String,
   #[setting(key = "bannerUrl", title = "Banner", description = "A picture address starting with https. Empty keeps the real one", default = "")]
   banner:        String,
   #[setting(key = "nitro", title = "Nitro badge", description = "Which Nitro badge your profile shows", default = Nitro::Real)]
   nitro:         Nitro,
   #[setting(key = "boost", title = "Server boost badge", description = "Which boost badge your profile shows", default = Boost::Real)]
   boost:         Boost,
   #[setting(key = "staff", title = "Discord Staff badge", description = "Show it on your profile", default = false)]
   staff:         bool,
   #[setting(key = "partner", title = "Partnered Server Owner badge", description = "Show it on your profile", default = false)]
   partner:       bool,
   #[setting(key = "events", title = "HypeSquad Events badge", description = "Show it on your profile", default = false)]
   events:        bool,
   #[setting(key = "hunterGold", title = "Bug Hunter Level 2 badge", description = "Show it on your profile", default = false)]
   hunter_gold:   bool,
   #[setting(key = "balance", title = "HypeSquad Balance badge", description = "Show it on your profile", default = false)]
   balance:       bool,
   #[setting(key = "bravery", title = "HypeSquad Bravery badge", description = "Show it on your profile", default = false)]
   bravery:       bool,
   #[setting(key = "brilliance", title = "HypeSquad Brilliance badge", description = "Show it on your profile", default = false)]
   brilliance:    bool,
   #[setting(key = "hunter", title = "Bug Hunter badge", description = "Show it on your profile", default = false)]
   hunter:        bool,
   #[setting(key = "botDeveloper", title = "Early Verified Bot Developer badge", description = "Show it on your profile", default = false)]
   bot_developer: bool,
   #[setting(key = "moderator", title = "Moderator Alumni badge", description = "Show it on your profile", default = false)]
   moderator:     bool,
   #[setting(key = "early", title = "Early Supporter badge", description = "Show it on your profile", default = false)]
   early:         bool,
   #[setting(key = "developer", title = "Active Developer badge", description = "Show it on your profile", default = false)]
   developer:     bool,
   #[setting(key = "oldName", title = "Old username badge", description = "The old name the badge tells, like Name#1234. Empty shows no badge", default = "")]
   old_name:      String,
   #[setting(key = "quest", title = "Completed a Quest badge", description = "Show it on your profile", default = false)]
   quest:         bool,
   #[setting(key = "orbs", title = "Orbs badge", description = "Show it on your profile", default = false)]
   orbs:          bool,
   #[setting(key = "ownBadgeUrl", title = "Your own badge", description = "A picture address starting with https. Empty shows no badge", default = "")]
   own_badge:     String,
   #[setting(key = "ownBadgeText", title = "Your own badge's words", description = "Shown when the pointer is over it", default = "My badge")]
   own_words:     String,
}

const PROFILE: u32 = 0;
const READY: u32 = 1;
const ACCOUNT: u32 = 2;

/// Set once another account came to the front. A local account update reaches every signed-in
/// account, so with more than one the account's own name is left alone.
const SEVERAL: &str = "severalAccounts";

#[derive(Default)]
struct State {
   intercept: Option<Interceptor>,
   ready:     Option<Subscription>,
   name:      Option<LocalOverride>,
   account:   Option<Subscription>,
   /// The account as Discord last sent it, kept while a changed copy is shown. Memory only.
   real:      Option<String>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
   /// Counts renames, so a slow one can't replace a newer one.
   static RENAMES: Cell<u32> = const { Cell::new(0) };
}

/// The setting's text, none when it is empty.
fn typed(text: &str) -> Option<&str> {
   Some(text.trim()).filter(|text| !text.is_empty())
}

/// Shows the display name on the account's own messages, or the real one again.
async fn rename(options: &Options) {
   let turn = RENAMES.get().wrapping_add(1);
   RENAMES.set(turn);
   let name = match (typed(&options.display_name), current_user()) {
      (Some(name), Some(me)) => rename_user(me, None, name.to_owned()).await.map_or_else(
         |err| {
            write(Level::Warn, &format!("hc-custom-profile: could not rename your messages: {err}"));
            None
         },
         Some,
      ),
      _ => None,
   };
   if RENAMES.get() == turn {
      STATE.with_borrow_mut(|state| state.name = name);
   }
}

/// Writes the typed names and picture over the account `user`.
fn dress_account(user: &Value, options: &Options) {
   for (key, typed) in [("global_name", typed(&options.display_name)), ("username", typed(&options.username))] {
      if let Some(name) = typed {
         user.set(key, &string(name));
      }
   }
   if let Some(avatar) = avatar(options) {
      user.set("avatar", &avatar);
   }
}

/// The typed profile picture as the JSON of a picture name.
fn avatar(options: &Options) -> Option<String> {
   logic::picture(&options.avatar).map(|name| string(&format!("badge-icons/{name}")))
}

/// The account as Discord has it. The client answers no request until it has signed in.
async fn account() -> Option<String> {
   for wait in [0, 2_000, 5_000, 15_000] {
      if wait > 0 {
         sleep(wait).await;
      }
      if let Ok(answer) = get("/users/@me".to_owned()).await
         && (200..300).contains(&answer.status)
      {
         return Some(answer.body);
      }
   }
   None
}

/// Shows the typed names and picture on the account itself, or the real ones again once they are
/// emptied.
async fn change_account() {
   let wanted = |options: &Options| {
      typed(&options.display_name).or_else(|| typed(&options.username)).is_some() || avatar(options).is_some()
   };
   if storage::get(SEVERAL).is_some() {
      return;
   }
   let mut real = STATE.with_borrow(|state| state.real.clone());
   if real.is_none() {
      if !wanted(&Options::load()) {
         return;
      }
      real = account().await;
   }
   let Some((text, user)) = real.and_then(|text| Value::parse(&text).map(|user| (text, user))) else {
      write(Level::Warn, "hc-custom-profile: could not read your account, so its name and picture stay");
      return;
   };
   // Read again, as the settings may have changed while the account was on its way.
   let options = Options::load();
   let shown = wanted(&options);
   dress_account(&user, &options);
   if let Err(err) = enqueue(Event::UserUpdate.name(), &user.to_text()) {
      write(Level::Warn, &format!("hc-custom-profile: could not change your account's name and picture: {}", err.name()));
      return;
   }
   STATE.with_borrow_mut(|state| state.real = shown.then_some(text));
}

fn today() -> Date {
   from_days(i64::try_from(now() / 86_400_000).unwrap_or(0))
}

/// One badge's JSON.
fn badge(id: &str, words: &str, icon: &str) -> String {
   format!("{{\"id\":{},\"description\":{},\"icon\":{}}}", string(&format!("hc-custom-profile-{id}")), string(words), string(icon))
}

/// The badges to add, in the original's order.
fn badges(options: &Options, me: u64) -> Vec<String> {
   let today = today();
   let mut out = Vec::new();
   let flag = |shown: bool, id: &str, flag: Flag| shown.then(|| badge(id, flag.name, flag.icon));
   out.extend(flag(options.staff, "staff", logic::STAFF));
   out.extend(flag(options.partner, "partner", logic::PARTNER));
   if let Some((months, name, icon)) = nitro(options.nitro) {
      let since = logic::short(logic::since(me, 7, months, today));
      out.push(badge("nitro", &format!("{name}\nSubscriber since {since}"), icon));
   }
   out.extend(flag(options.events, "events", logic::EVENTS));
   out.extend(flag(options.hunter_gold, "hunter-gold", logic::HUNTER_GOLD));
   out.extend(flag(options.balance, "balance", logic::BALANCE));
   out.extend(flag(options.bravery, "bravery", logic::BRAVERY));
   out.extend(flag(options.brilliance, "brilliance", logic::BRILLIANCE));
   out.extend(flag(options.hunter, "hunter", logic::HUNTER));
   out.extend(flag(options.bot_developer, "bot-developer", logic::BOT_DEVELOPER));
   out.extend(flag(options.moderator, "moderator", logic::MODERATOR));
   out.extend(flag(options.early, "early", logic::EARLY));
   if let Some((months, icon)) = boost(options.boost) {
      let since = logic::short(logic::since(me, 0, months, today));
      out.push(badge("boost", &format!("Server Booster\nServer boosting since {since}"), icon));
   }
   out.extend(flag(options.developer, "developer", logic::DEVELOPER));
   if let Some(old) = typed(&options.old_name) {
      out.push(badge("old-name", &format!("Old username: {old}"), logic::OLD_NAME));
   }
   out.extend(flag(options.quest, "quest", logic::QUEST));
   out.extend(flag(options.orbs, "orbs", logic::ORBS));
   if let Some(icon) = logic::picture(&options.own_badge) {
      out.push(badge("own", typed(&options.own_words).unwrap_or("My badge"), &icon));
   }
   out
}

const fn nitro(choice: Nitro) -> Option<(u32, &'static str, &'static str)> {
   let index = match choice {
      Nitro::Real | Nitro::None => return None,
      Nitro::New => 0,
      Nitro::Bronze => 1,
      Nitro::Silver => 2,
      Nitro::Gold => 3,
      Nitro::Platinum => 4,
      Nitro::Diamond => 5,
      Nitro::Emerald => 6,
      Nitro::Ruby => 7,
      Nitro::Opal => 8,
   };
   Some(logic::NITRO[index])
}

const fn boost(choice: Boost) -> Option<(u32, &'static str)> {
   let index = match choice {
      Boost::Real | Boost::None => return None,
      Boost::One => 0,
      Boost::Two => 1,
      Boost::Three => 2,
      Boost::Six => 3,
      Boost::Nine => 4,
      Boost::Twelve => 5,
      Boost::Fifteen => 6,
      Boost::Eighteen => 7,
      Boost::TwentyFour => 8,
   };
   Some(logic::BOOST[index])
}

/// Sets `json` on `key` inside the object `part` of `profile`, when the profile has that object.
fn put(profile: &Value, part: &str, key: &str, json: &str) {
   if let Some(part) = profile.get(part).filter(|part| part.kind() == Kind::Object) {
      part.set(key, json);
   }
}

/// Writes the settings over the account's own profile.
fn change(profile: &Value, options: &Options, me: u64) {
   if let Some(name) = typed(&options.display_name) {
      put(profile, "user", "global_name", &string(name));
   }
   if let Some(name) = typed(&options.username) {
      put(profile, "user", "username", &string(name));
   }
   if let Some(pronouns) = typed(&options.pronouns) {
      put(profile, "user_profile", "pronouns", &string(pronouns));
      put(profile, "guild_member_profile", "pronouns", &string(pronouns));
   }
   if let Some(bio) = typed(&options.bio) {
      for part in ["user", "user_profile", "guild_member_profile"] {
         put(profile, part, "bio", &string(bio));
      }
   }
   if let Some(avatar) = avatar(options) {
      put(profile, "user", "avatar", &avatar);
   }
   if let Some(banner) = logic::picture(&options.banner) {
      let banner = string(&format!("badge-icons/{banner}"));
      for part in ["user", "user_profile", "guild_member_profile"] {
         put(profile, part, "banner", &banner);
      }
   }
   let colours = logic::theme(&options.first_colour, &options.second_colour);
   if let Some((first, second)) = colours {
      put(profile, "user", "accent_color", &first.to_string());
      put(profile, "user_profile", "accent_color", &first.to_string());
      for part in ["user_profile", "guild_member_profile"] {
         put(profile, part, "theme_colors", &format!("[{first},{second}]"));
      }
   }
   match options.nitro {
      // Discord draws profile colours only for Nitro accounts.
      Nitro::Real if colours.is_some() => {
         profile.set("premium_type", "2");
      },
      Nitro::Real => {},
      Nitro::None => {
         profile.set("premium_type", if colours.is_some() { "2" } else { "0" });
         profile.set("premium_since", "null");
      },
      chosen => {
         let months = nitro(chosen).map_or(0, |(months, ..)| months);
         profile.set("premium_type", "2");
         profile.set("premium_since", &string(&logic::iso(logic::since(me, 7, months, today()))));
      },
   }
   if options.boost != Boost::Real {
      let since = boost(options.boost).map_or_else(
         || "null".to_owned(),
         |(months, _)| string(&logic::iso(logic::since(me, 0, months, today()))),
      );
      profile.set("premium_guild_since", &since);
   }

   let added = badges(options, me);
   let (nitro_changed, boost_changed) = (options.nitro != Nitro::Real, options.boost != Boost::Real);
   if added.is_empty() && !nitro_changed && !boost_changed {
      return;
   }
   let kept = profile.get("badges").map(|list| list.items()).unwrap_or_default().into_iter().filter_map(|badge| {
      let text = |key: &str| badge.get(key).and_then(|value| value.text()).unwrap_or_default();
      (!logic::replaced(&text("id"), &text("icon"), nitro_changed, boost_changed, &added)).then(|| badge.to_text())
   });
   let all = array(kept.chain(added.iter().cloned()));
   if !profile.set("badges", &all) {
      write(Level::Warn, "hc-custom-profile: could not change the badges on your profile");
   }
}

struct CustomProfile;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [gateway, rewrite, discord_read, discord_write, http],
   enabled: false,
   description: "Change how your own profile looks, on your screen only. Empty the names and picture before you edit your real profile",
   version: "0.1.0",
   author: "HaloCord (from TestCord's CustomProfile)",
)]
impl Plugin for CustomProfile {
   async fn init() -> Result<(), String> {
      let responses = intercept_responses(PROFILE, &Route {
         method:   Some(Method::Get),
         endpoint: Endpoint::Path(Pattern { prefix: "/users/".to_owned(), suffix: Some("/profile".to_owned()) }),
      });
      // The account is known once Discord signs in, and changes when the user switches.
      let ready = subscribe(READY, Event::Ready.name(), Filter { channel: None, guild: None, author: None }).ok();
      let account = intercept(ACCOUNT, Event::UserUpdate.name(), Filter { channel: None, guild: None, author: None }).ok();
      STATE.with_borrow_mut(|state| {
         state.intercept = Some(responses);
         state.ready = ready;
         state.account = account;
      });
      rename(&Options::load()).await;
      // Apart from init, as at startup the account takes a while to answer.
      defer(ACCOUNT, 0);
      Ok(())
   }

   async fn deferred(_tag: u32, _id: u64) {
      change_account().await;
   }

   async fn gateway_event(_tag: u32, _payload: &Payload) {
      STATE.with_borrow_mut(|state| state.real = None);
      rename(&Options::load()).await;
      change_account().await;
   }

   async fn account_switched(_user: u64) {
      let _ = storage::set(SEVERAL, "true");
      rename(&Options::load()).await;
   }

   /// Discord sends the whole account again after a change made anywhere, so the typed names and
   /// picture go back over it.
   fn rewrite(_tag: u32, payload: &Payload) -> Verdict {
      let user = payload.json();
      let mine = user.get("id").and_then(|id| id.text()).and_then(|id| id.parse().ok()) == current_user();
      STATE.with_borrow_mut(|state| {
         if mine && state.real.is_some() {
            state.real = Some(user.to_text());
            dress_account(&user, &Options::load());
         }
      });
      Verdict::Keep
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      if matches!(key, OptionsKey::DisplayName) {
         rename(&options).await;
      }
      if matches!(key, OptionsKey::DisplayName | OptionsKey::Username | OptionsKey::Avatar) {
         change_account().await;
      }
   }

   async fn discord_rewrite_response(_tag: u32, request: Request, status: u16, body: &Body) -> Option<Response> {
      let me = current_user()?;
      if !(200..300).contains(&status) || !logic::is_mine(&request.path, me) {
         return None;
      }
      let profile = Value::parse(&body.text()?)?;
      if profile.kind() != Kind::Object {
         return None;
      }
      change(&profile, &Options::load(), me);
      Some(Response { status, body: profile.to_text() })
   }
}
