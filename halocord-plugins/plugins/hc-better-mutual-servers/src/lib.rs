mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler::Event;
use logic::{
   Capped,
   DateStyle,
   Role,
};
use sunbird::plugin::{
   discord::get,
   host::{
      local_offset,
      now,
   },
   json::Value,
   stores::{
      Cell,
      sql,
   },
   types::Place,
   ui::{
      Action,
      Align,
      Button,
      ButtonStyle,
      Choice,
      Component,
      MenuAction,
      MenuTarget,
      Mounted,
      Node,
      ProfileTab,
      Space,
      Stack,
      Text,
      TextStyle,
      UiError,
      add_menu_action,
      add_profile_tab,
      open_page,
      toast,
   },
};

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Style {
   #[choice(value = "medium", label = "Mar 12, 2024")]
   Medium,
   #[choice(value = "long", label = "12 March 2024")]
   Long,
   #[choice(value = "numeric", label = "2024-03-12")]
   Numeric,
   #[choice(value = "relative", label = "2 years ago")]
   Relative,
}

impl Style {
   const fn logic(self) -> DateStyle {
      match self {
         Self::Medium => DateStyle::Medium,
         Self::Long => DateStyle::Long,
         Self::Numeric => DateStyle::Numeric,
         Self::Relative => DateStyle::Relative,
      }
   }
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(key = "showJoinDate", title = "Show join date", description = "When the person joined each server", default = true)]
   join_date:  bool,
   #[setting(key = "dateStyle", title = "Date style", description = "How the join date is written", default = Style::Medium)]
   date_style: Style,
   #[setting(key = "showRoles", title = "Show roles", description = "The person's highest roles in each server", default = true)]
   roles:      bool,
   #[setting(
      key = "maxRoles",
      title = "Roles shown",
      description = "How many roles are named before the rest become +N, from 0 to 25",
      default = 2.0
   )]
   max_roles:  f64,
   #[setting(key = "roleColors", title = "Role colours", description = "Write each role in its own colour", default = true)]
   colors:     bool,
   #[setting(
      key = "showNickname",
      title = "Show server nickname",
      description = "The name the person goes by in each server, when it differs",
      default = true
   )]
   nickname:   bool,
   #[setting(
      key = "fetchMissing",
      title = "Ask Discord for missing members",
      description = "When the client has not loaded the person in a server, read their join date and roles from Discord, a few servers at a time",
      default = true
   )]
   fetch:      bool,
   #[setting(
      key = "menuRow",
      title = "Row on a person's menu",
      description = "Open the list from a person's right-click menu",
      default = true
   )]
   menu_row:   bool,
   #[setting(key = "menuLabel", title = "Menu row label", description = "The text of that row", default = "Mutual Servers")]
   menu_label: String,
   #[setting(
      key = "profileTab",
      title = "Mutual Servers tab on profiles",
      description = "A tab on full profiles. Desktop has no profile tabs, so HaloCord adds a message menu row that opens the author's list as a page",
      default = true
   )]
   tab:        bool,
}

const TAB: u32 = 1;
const ROW: u32 = 2;
const PAGE: u32 = 3;
/// Tags from here up are the "+N" buttons on the page, by server.
const MORE: u32 = 100;
/// The most servers a page lists, and the most read from Discord for one page.
const MOST_SERVERS: usize = 200;
const MOST_FETCHES: usize = 25;
const MOST_ROLES: f64 = 25.0;

/// One person's place in one server.
#[derive(Clone, Default)]
struct Member {
   joined: Option<i64>,
   roles:  Vec<u64>,
   nick:   Option<String>,
}

#[derive(Default)]
struct State {
   row:     Option<Action>,
   tab:     Option<ProfileTab>,
   page:    Option<Mounted>,
   /// The hidden role names behind each "+N" button on the open page.
   more:    Vec<String>,
   /// Members read from Discord, by server and person.
   members: Option<Capped<(u64, u64), Option<Member>>>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn ui(err: UiError) -> String {
   err.name().to_owned()
}

fn place_ui(options: &Options) {
   let row = options
      .menu_row
      .then(|| {
         let row = MenuAction {
            row:         Choice { label: options.menu_label.clone(), icon: None, danger: false },
            priority:    0,
            conditional: false,
            children:    Vec::new(),
         };
         add_menu_action(ROW, MenuTarget::User, &row).ok()
      })
      .flatten();
   let tab = options.tab.then(|| add_profile_tab(TAB, "Mutual Servers", 0).ok()).flatten();
   STATE.with_borrow_mut(|state| {
      state.row = row;
      state.tab = tab;
   });
}

fn id(value: &Value) -> Option<u64> {
   value.unsigned().or_else(|| value.text()?.parse().ok())
}

fn text(cell: Option<&Cell>) -> Option<String> {
   match cell? {
      Cell::Text(text) => Some(text.clone()),
      Cell::Blob(bytes) => String::from_utf8(bytes.clone()).ok(),
      _ => None,
   }
}

/// The first row of `query`, or none when the cache has nothing.
async fn first_row(query: &str, key: String) -> Option<Vec<Cell>> {
   sql(query.to_owned(), vec![key]).await.ok()?.rows.into_iter().next()
}

/// A server's name and roles from the client's cache.
async fn guild(guild: u64) -> (Option<String>, Vec<Role>) {
   let query = "SELECT COALESCE(json_extract(CAST(v AS TEXT), '$.name'), json_extract(CAST(v AS TEXT), \
                '$.properties.name')), json_extract(CAST(v AS TEXT), '$.roles') FROM guilds WHERE k = ? LIMIT 1";
   let Some(row) = first_row(query, format!("{guild:020}")).await else {
      return (None, Vec::new());
   };
   let name = text(row.first());
   let list = text(row.get(1)).and_then(|json| Value::parse(&json));
   // Phoenix keeps a server's roles as a list or by id.
   let list = list.map(|roles| {
      let items = roles.items();
      if items.is_empty() { roles.entries().into_iter().map(|(_, role)| role).collect() } else { items }
   });
   let roles = list
      .unwrap_or_default()
      .iter()
      .filter_map(|role| {
         let color = role
            .get("colors")
            .and_then(|colors| colors.get("primary_color"))
            .or_else(|| role.get("color"))
            .and_then(|color| color.unsigned())
            .and_then(|color| u32::try_from(color).ok())
            .filter(|&color| color != 0);
         Some(Role {
            id: id(&role.get("id")?)?,
            name: role.get("name")?.text()?,
            color,
            position: role.get("position").and_then(|at| at.integer()).unwrap_or(0),
         })
      })
      .collect();
   (name, roles)
}

fn member(json: &Value) -> Member {
   Member {
      joined: json.get("joined_at").and_then(|at| at.text()).and_then(|at| logic::unix(&at)),
      roles:  json.get("roles").map(|roles| roles.items()).unwrap_or_default().iter().filter_map(id).collect(),
      nick:   json.get("nick").and_then(|nick| nick.text()),
   }
}

/// `user` in `guild`, from the client's cache or, when `ask` allows, from Discord.
async fn find(guild: u64, user: u64, ask: bool) -> Option<Member> {
   let query = "SELECT CAST(v AS TEXT) FROM members WHERE k = ? LIMIT 1";
   if let Some(json) = first_row(query, format!("{guild:020}:{user:020}")).await.and_then(|row| text(row.first()))
      && let Some(json) = Value::parse(&json) {
         return Some(member(&json));
      }
   let kept = STATE.with_borrow(|state| state.members.as_ref().and_then(|cache| cache.get(&(guild, user)).cloned()));
   if let Some(kept) = kept {
      return kept;
   }
   if !ask {
      return None;
   }
   let found = match get(format!("/users/{user}/profile?guild_id={guild}")).await {
      Ok(response) if response.status == 200 => {
         Value::parse(&response.body).and_then(|profile| profile.get("guild_member")).map(|json| member(&json))
      },
      _ => None,
   };
   STATE.with_borrow_mut(|state| {
      state.members.get_or_insert_with(|| Capped::new(512)).put((guild, user), found.clone());
   });
   found
}

/// The servers `user` shares with you, each with the nickname Discord gave.
async fn mutual(user: u64) -> Result<Vec<(u64, Option<String>)>, String> {
   let response =
      get(format!("/users/{user}/profile?with_mutual_guilds=true")).await.map_err(|err| err.name().to_owned())?;
   if response.status != 200 {
      return Err(format!("Discord answered {}", response.status));
   }
   let profile = Value::parse(&response.body).ok_or("the profile was not JSON")?;
   Ok(profile
      .get("mutual_guilds")
      .map(|list| list.items())
      .unwrap_or_default()
      .iter()
      .filter_map(|entry| Some((id(&entry.get("id")?)?, entry.get("nick").and_then(|nick| nick.text()))))
      .take(MOST_SERVERS)
      .collect())
}

fn node(tag: u32, component: &Component) -> Result<Node, String> {
   Node::create(tag, component).map_err(ui)
}

fn words(value: String, style: TextStyle, color: Option<u32>) -> Component {
   Component::Text(Text { value, style, color })
}

/// The page listing `user`'s mutual servers, and the hidden roles behind each "+N".
async fn page(user: u64, options: &Options) -> Result<(Node, Vec<String>), String> {
   let servers = mutual(user).await?;
   let root = node(PAGE, &Component::Column(Stack { gap: Space::Md, align: Align::Stretch, wrap: false }))?;
   if servers.is_empty() {
      root.insert(&node(PAGE, &words("No mutual servers".to_owned(), TextStyle::Muted, None))?, None);
      return Ok((root, Vec::new()));
   }
   let most = options.max_roles.clamp(0.0, MOST_ROLES) as usize;
   let seconds = i64::try_from(now() / 1000).unwrap_or(0);
   let offset = i64::from(local_offset(now()).unwrap_or(0));
   let mut asked = 0;
   let mut more = Vec::new();
   for (server, nick) in servers {
      let (name, roles) = guild(server).await;
      let ask = options.fetch && asked < MOST_FETCHES;
      let cached = STATE.with_borrow(|state| state.members.as_ref().is_some_and(|cache| cache.get(&(server, user)).is_some()));
      let found = find(server, user, ask).await;
      if ask && !cached {
         asked += 1;
      }
      let block = node(PAGE, &Component::Column(Stack { gap: Space::Xs, align: Align::Stretch, wrap: false }))?;
      let title = name.unwrap_or_else(|| format!("Server {server}"));
      block.insert(&node(PAGE, &words(title, TextStyle::Label, None))?, None);
      let nick = found.as_ref().and_then(|member| member.nick.clone()).or(nick);
      if let Some(nick) = nick.filter(|_| options.nickname) {
         block.insert(&node(PAGE, &words(format!("Goes by {nick}"), TextStyle::Muted, None))?, None);
      }
      let Some(found) = found else {
         block.insert(&node(PAGE, &words("Not loaded yet".to_owned(), TextStyle::Muted, None))?, None);
         root.insert(&block, None);
         continue;
      };
      let line = node(PAGE, &Component::Row(Stack { gap: Space::Sm, align: Align::Center, wrap: true }))?;
      if let Some(joined) = found.joined.filter(|_| options.join_date) {
         let date = logic::date(joined, offset, seconds, options.date_style.logic());
         line.insert(&node(PAGE, &words(format!("Joined {date}"), TextStyle::Muted, None))?, None);
      }
      if options.roles {
         let held = logic::held(&found.roles, &roles);
         for role in held.iter().take(most) {
            let color = role.color.filter(|_| options.colors);
            line.insert(&node(PAGE, &words(role.name.clone(), TextStyle::Body, color))?, None);
         }
         if held.len() > most {
            let tag = MORE + u32::try_from(more.len()).unwrap_or(u32::MAX - MORE);
            let button = Button {
               label:    format!("+{}", held.len() - most),
               icon:     None,
               style:    ButtonStyle::Ghost,
               active:   false,
               disabled: false,
            };
            line.insert(&node(tag, &Component::Button(button))?, None);
            more.push(logic::hidden(&held, most));
         }
      }
      block.insert(&line, None);
      root.insert(&block, None);
   }
   Ok((root, more))
}

/// Shows `user`'s mutual servers on a page, or in the profile tab when `tab` is set.
async fn show(user: u64, tab: bool) {
   let options = Options::load();
   let (root, more) = match page(user, &options).await {
      Ok(built) => built,
      Err(err) => {
         toast(&format!("Could not read mutual servers: {err}"));
         return;
      },
   };
   let mounted = if tab {
      STATE.with_borrow(|state| state.tab.as_ref().map(|tab| tab.show(user, &root).map_err(ui)))
   } else {
      Some(open_page("Mutual Servers", &root).map_err(ui))
   };
   match mounted {
      Some(Ok(mounted)) => {
         STATE.with_borrow_mut(|state| {
            state.page = Some(mounted);
            state.more = more;
         });
      },
      Some(Err(err)) => toast(&format!("Could not open mutual servers: {err}")),
      None => {},
   }
}

struct BetterMutualServers;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [gateway, discord_read],
   description: "Lists the servers you share with someone, with when they joined and their highest roles",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for BetterMutualServers {
   async fn init() -> Result<(), String> {
      place_ui(&Options::load());
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      if matches!(key, OptionsKey::MenuRow | OptionsKey::MenuLabel | OptionsKey::Tab) {
         place_ui(&settings);
      }
      if matches!(key, OptionsKey::Fetch) {
         STATE.with_borrow_mut(|state| state.members = None);
      }
   }

   async fn menu_action(_tag: u32, _child: Option<u32>, _target: MenuTarget, id: u64) {
      show(id, false).await;
   }

   async fn ui_event(tag: u32, event: Event, _place: Place) {
      match (tag, event) {
         (TAB, Event::Opened(user)) => show(user, true).await,
         (PAGE, Event::Dismissed) => {
            STATE.with_borrow_mut(|state| {
               state.page = None;
               state.more.clear();
            });
         },
         (tag, Event::Press) if tag >= MORE => {
            let names = STATE.with_borrow(|state| state.more.get((tag - MORE) as usize).cloned());
            if let Some(names) = names {
               toast(&names);
            }
         },
         _ => {},
      }
   }
}
