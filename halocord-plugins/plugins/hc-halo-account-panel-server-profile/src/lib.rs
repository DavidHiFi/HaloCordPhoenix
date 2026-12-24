mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler::Event;
use logic::{
   Account,
   Member,
   ProfileAction,
};
use sunbird::plugin::{
   discord::get,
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
   json::Value,
   settings,
   types::Icon,
   log::{
      Level,
      write,
   },
   stores::{
      Cell,
      sql,
   },
   ui::{
      Button,
      ButtonStyle,
      Choice,
      Component,
      Mounted,
      Node,
      Panel,
      PanelButton,
      UserPanel,
      add_user_panel,
      choose,
      current_place,
      mount,
      open_url,
      toast,
   },
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "prioritizeServerProfile",
      title = "Show my server profile",
      description = "In a server where you set a nickname or a server picture, show them above \
                     your account row. Off hides it",
      default = false
   )]
   show:    bool,
   #[setting(
      key = "showPicture",
      title = "Show the picture",
      description = "Draw the server picture, or your own where you have none, beside the name",
      default = true
   )]
   picture: bool,
   #[setting(
      key = "serverProfileFirst",
      title = "Show server profile first",
      description = "List the server profile first in the Profiles menu",
      default = false
   )]
   server_first: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Watch,
   MemberUpdate,
   ViewProfile,
   Profiles,
}

/// How often the open server is looked at. `place_changed` tells of another chat at once; this
/// sees the chat close, and a changed profile.
const LOOK_MS: u32 = 2000;

const PROFILE_ICON: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"
fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round">
<circle cx="12" cy="8" r="4"/><path d="M5 21v-2a5 5 0 0 1 5-5h4a5 5 0 0 1 5 5v2"/>
</svg>"#;

#[derive(Default)]
struct State {
   panel:   Option<UserPanel>,
   profiles_button: Option<(Node, Mounted)>,
   hooks:   Vec<Subscription>,
   /// The server the panel was last drawn for, and whether a redraw is due.
   drawn:   Option<u64>,
   visible: Option<(u64, u64)>,
   stale:   bool,
   running: bool,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn log(text: &str) {
   write(Level::Warn, &format!("account-panel-server-profile: {text}"));
}

fn text(cell: Cell) -> Option<String> {
   match cell {
      Cell::Text(text) => Some(text),
      Cell::Blob(bytes) => String::from_utf8(bytes).ok(),
      _ => None,
   }
}

/// The JSON kept under `key` in the cache table `table`, whichever of `keys` it is under.
async fn cached(table: &str, keys: &[String]) -> Option<Value> {
   let marks = vec!["?"; keys.len()].join(", ");
   let query = format!("SELECT CAST(v AS TEXT) FROM {table} WHERE k IN ({marks}) LIMIT 1");
   match sql(query, keys.to_vec()).await {
      Ok(rows) => rows
         .rows
         .into_iter()
         .next()
         .and_then(|row| row.into_iter().next())
         .and_then(text)
         .and_then(|json| Value::parse(&json)),
      Err(err) => {
         log(&format!("cache read failed: {err}"));
         None
      },
   }
}

fn string(json: &Value, key: &str) -> Option<String> {
   json.get(key).and_then(|value| value.text())
}

async fn account(user: u64) -> Account {
   let json = cached("users", &[logic::cache_key(user)]).await;
   let nested = json.as_ref().and_then(|json| json.get("user"));
   let field = |key: &str| {
      nested
         .as_ref()
         .and_then(|json| string(json, key))
         .or_else(|| json.as_ref().and_then(|json| string(json, key)))
   };
   Account {
      id:          user,
      username:    field("username"),
      global_name: field("global_name"),
      avatar:      field("avatar"),
   }
}

async fn member(guild: u64, user: u64) -> Member {
   let Some(json) = cached("members", &logic::member_keys(guild, user)).await else {
      return Member::default();
   };
   Member {
      nick:   string(&json, "nick"),
      avatar: string(&json, "avatar"),
   }
}

async fn draw(guild: Option<u64>) {
   let options = Options::load();
   let shown = match (guild, current_user()) {
      (Some(guild), Some(user)) if options.show => {
         let account = account(user).await;
         let member = member(guild, user).await;
         logic::shown(&account, &member, guild, options.picture)
            .map(|shown| (guild, user, shown))
      },
      _ => None,
   };
   let visible = shown.as_ref().map(|(guild, user, _)| (*guild, *user));
   let panel = shown.map(|(_, _, shown)| Panel {
      image:    shown.image,
      title:    shown.title,
      subtitle: String::new(),
      progress: None,
      buttons:  vec![PanelButton {
         tag:    Hook::ViewProfile.into(),
         label:  "View Server Profile".to_owned(),
         icon:   None,
         active: false,
      }],
   });
   let what = match (&panel, guild) {
      (Some(panel), _) if panel.image.is_some() => "shown with a picture",
      (Some(_), _) => "shown",
      (None, Some(_)) => "hidden in this server",
      (None, None) => "hidden outside servers",
   };
   write(Level::Info, &format!("account-panel-server-profile: panel {what}"));
   STATE.with_borrow_mut(|state| {
      // Another server may have opened while the cache answered; its own draw shows it.
      if state.drawn == guild
         && let Some(user_panel) = &state.panel
      {
         user_panel.update(panel.as_ref());
         state.visible = visible;
      }
   });
}

/// Draws the panel when the open server or the profile changed. Before the host holds the panel
/// there is nothing to draw on, and `watch` looks again.
async fn look() {
   let guild = place_with_guild().await.guild;
   let due = STATE.with_borrow_mut(|state| {
      let due = state.stale || state.drawn != guild;
      state.drawn = guild;
      state.stale = false;
      due
   });
   if due {
      draw(guild).await;
   }
}

fn mount_profiles_button() {
   STATE.with_borrow_mut(|state| {
      if state.profiles_button.is_some() {
         return;
      }
      let button = Component::Button(Button {
         label: "Profiles".to_owned(),
         icon: Some(Icon::Svg(PROFILE_ICON.to_owned())),
         style: ButtonStyle::Icon,
         active: false,
         disabled: false,
      });
      if let Ok(node) = Node::create(Hook::Profiles.into(), &button)
         && let Ok(mounted) = mount(sunbird_sdk::Slot::AccountActions.name(), &node)
      {
         state.profiles_button = Some((node, mounted));
      }
   });
}

async fn watch() {
   if STATE.with_borrow_mut(|state| std::mem::replace(&mut state.running, true)) {
      return;
   }
   let mut told = false;
   loop {
      mount_profiles_button();
      // The user area does not exist yet when plugins start, so the panel is
      // added from the first look on and retried until the host holds it.
      let held = STATE.with_borrow_mut(|state| {
         if state.panel.is_none() {
            state.panel = add_user_panel(None).ok();
            // A panel held only now has never been drawn: draw it on this look, even when
            // the server is the one an earlier look (with no panel) already took as drawn.
            if state.panel.is_some() {
               state.stale = true;
            }
         }
         state.panel.is_some()
      });
      if !held && !told {
         told = true;
         log("the user area is not ready, retrying");
      }
      look().await;
      sleep(LOOK_MS).await;
   }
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

async fn profiles() {
   let Some(user) = current_user() else {
      return;
   };
   let guild = place_with_guild().await.guild;
   let server_first = Options::load().server_first;
   let actions = logic::profile_actions(guild.is_some(), server_first);
   let options = actions
      .iter()
      .map(|action| Choice {
         label: action.label(server_first).to_owned(),
         icon: None,
         danger: false,
      })
      .collect();
   let Some(index) = choose(Some("Profiles".to_owned()), None, options).await else {
      return;
   };
   if current_user() != Some(user) {
      return;
   }
   match actions.get(index as usize) {
      Some(ProfileAction::Account) => {
         if open_url(&logic::account_profile_link(user)).is_err() {
            toast("Couldn't open your account profile");
         }
      },
      Some(ProfileAction::Server) => {
         if let Some(guild) = guild {
            view_profile(guild, user).await;
         }
      },
      Some(ProfileAction::Switch) => {
         if !settings::set("serverProfileFirst", &settings::Value::Switch(!server_first)) {
            toast("Couldn't change the profile order");
         }
      },
      None => {},
   }
}

async fn matches_place(guild: u64, user: u64) -> bool {
   let place = place_with_guild().await;
   place.guild == Some(guild)
      && place.channel == current_place().channel
      && current_user() == Some(user)
}

async fn view_profile(guild: u64, user: u64) {
   if !matches_place(guild, user).await {
      return;
   }
   let response = get(logic::profile_route(guild, user)).await;
   if !matches_place(guild, user).await {
      return;
   }
   let Some(profile) = response
      .ok()
      .filter(|response| response.status == 200)
      .and_then(|response| Value::parse(&response.body))
   else {
      toast("Couldn't load your server profile");
      return;
   };
   let Some(member) = profile.get("guild_member") else {
      toast("Couldn't load your server profile");
      return;
   };
   let details = profile.get("guild_member_profile");
   let nick = string(&member, "nick");
   let field = |key| {
      details
         .as_ref()
         .and_then(|details| string(details, key))
         .or_else(|| string(&member, key))
   };
   let pronouns = field("pronouns");
   let bio = field("bio");
   let body = logic::profile_text(nick.as_deref(), pronouns.as_deref(), bio.as_deref());
   choose(
      Some("Your Server Profile".to_owned()),
      Some(body),
      vec![Choice {
         label:  "Close".to_owned(),
         icon:   None,
         danger: false,
      }],
   )
   .await;
}

struct AccountPanelServerProfile;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   tags: Hook,
   grants: [discord_read, gateway],
   description: "In a server where you set a nickname or server picture, shows them above your account row",
   version: "0.1.3",
   author: "Halo",
)]
impl Plugin for AccountPanelServerProfile {
   async fn init() -> Result<(), String> {
      let mut hooks = Vec::new();
      let all = Filter {
         channel: None,
         guild:   None,
         author:  None,
      };
      // Not in the SDK's list; without it a change shows the next time the server opens.
      if let Ok(hook) = subscribe(Hook::MemberUpdate.into(), "GUILD_MEMBER_UPDATE", all) {
         hooks.push(hook);
      }
      STATE.with_borrow_mut(|state| {
         state.hooks = hooks;
         // The first look draws, even outside a server, so a reload clears an old panel.
         state.stale = true;
      });
      defer(Hook::Watch.into(), 0);
      Ok(())
   }

   async fn deferred(_tag: Hook, _id: u64) {
      watch().await;
   }

   async fn place_changed(_place: sunbird::plugin::types::Place) {
      look().await;
   }

   async fn ui_event(tag: Hook, event: Event, _place: sunbird::plugin::types::Place) {
      match (tag, event) {
         (Hook::Profiles, Event::Press) => profiles().await,
         (Hook::ViewProfile, Event::Press) => {
            let visible = STATE.with_borrow(|state| state.visible);
            if let Some((guild, user)) = visible.filter(|_| Options::load().show) {
               view_profile(guild, user).await;
            }
         },
         _ => {},
      }
   }

   async fn gateway_event(_tag: Hook, payload: &Payload) {
      let json = payload.json();
      let user = json
         .get("user")
         .and_then(|user| user.get("id"))
         .and_then(|id| id.unsigned());
      if user.is_some() && user == current_user() {
         STATE.with_borrow_mut(|state| state.stale = true);
      }
   }

   async fn setting_changed(_key: OptionsKey, _settings: Options) {
      STATE.with_borrow_mut(|state| state.stale = true);
   }
}
