mod logic;

use std::{
   cell::RefCell,
   collections::{
      HashMap,
      HashSet,
   },
};

use exports::sunbird::plugin::ui_handler::Event as UiEvent;
use hcs_logic::time;
use logic::{
   Mutual,
   Person,
   Sort,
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
      local_offset,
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
   stores::{
      Cell,
      sql,
   },
   types::{
      Icon,
      Place,
   },
   ui::{
      Action,
      Align,
      Button,
      ButtonStyle,
      Choice,
      Component,
      Dialog,
      DialogSize,
      Image,
      MenuTarget,
      MessageAction,
      Mounted,
      Node,
      Scroll,
      Space,
      Stack,
      Text,
      TextStyle,
      UiError,
      add_menu_action,
      open_dialog,
      open_url,
      toast,
   },
};
use sunbird_sdk::Event;

const PRESENCES_MAX: usize = 20_000;
const LOOKED_UP_MAX: usize = 5000;
/// SQLite takes at most this many `?` in one query on older builds.
const CHUNK: usize = 900;

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Sorting {
   #[choice(value = "username", label = "Username")]
   Username,
   #[choice(value = "displayname", label = "Display Name")]
   DisplayName,
   #[choice(value = "none", label = "Dont Sort")]
   None,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "sorting",
      title = "Sorting",
      description = "Username or if applicable Display Name",
      default = Sorting::DisplayName
   )]
   sorting:    Sorting,
   #[setting(
      key = "clock24",
      title = "24 hour clock",
      description = "Show Created At and Joined At on a 24 hour clock.",
      default = false
   )]
   clock24:    bool,
   #[setting(
      key = "lookupMissing",
      title = "Look up missing members",
      description = "Ask Discord about friends, blocked and ignored users the client has not seen \
                     in this server yet, like the original's member request.",
      default = true
   )]
   lookup:     bool,
   #[setting(
      key = "lookupLimit",
      title = "Lookups per server",
      description = "At most this many people are looked up each time the dialog opens (1 to 500).",
      default = 100.0
   )]
   lookup_max: f64,
   #[setting(
      key = "lookupGap",
      title = "Gap between lookups (ms)",
      description = "Time between two lookups, so Discord does not rate limit you (250 to 10000).",
      default = 1000.0
   )]
   lookup_gap: f64,
}

impl Options {
   fn sort(&self) -> Sort {
      match self.sorting {
         Sorting::Username => Sort::Username,
         Sorting::DisplayName => Sort::DisplayName,
         Sorting::None => Sort::None,
      }
   }

   fn lookups(&self) -> usize {
      self.lookup_max.clamp(1.0, 500.0) as usize
   }

   fn gap(&self) -> u32 {
      self.lookup_gap.clamp(250.0, 10_000.0) as u32
   }
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Menu,
   Supplemental,
   Presence,
   Relationship,
   Dialog,
   Info,
   Friends,
   Mutual,
   Blocked,
   Ignored,
   ViewIcon,
   ViewBanner,
   ViewOwner,
}

const TABS: [Hook; 5] = [
   Hook::Info,
   Hook::Friends,
   Hook::Mutual,
   Hook::Blocked,
   Hook::Ignored,
];

fn tab_name(tab: Hook) -> &'static str {
   match tab {
      Hook::Friends => "Friends",
      Hook::Mutual => "Mutual Users",
      Hook::Blocked => "Blocked Users",
      Hook::Ignored => "Ignored Users",
      _ => "Server Info",
   }
}

/// The server, read once as the dialog opens.
#[derive(Default)]
struct Server {
   id:          u64,
   name:        String,
   icon:        Option<String>,
   banner:      Option<String>,
   description: Option<String>,
   owner:       Option<u64>,
   joined_at:   Option<i64>,
   vanity:      Option<String>,
   locale:      Option<String>,
   level:       Option<i64>,
   boosts:      Option<i64>,
   tier:        Option<i64>,
   channels:    Option<i64>,
   roles:       Option<usize>,
}

#[derive(Default)]
struct Lists {
   friends: Vec<Person>,
   blocked: Vec<Person>,
   ignored: Vec<Person>,
   mutual:  Vec<Mutual>,
   /// Relationship ids the cache has no member row for, waiting for a lookup.
   missing: Vec<(Hook, u64)>,
}

struct Open {
   server:  Server,
   owner:   Option<(Person, Option<String>)>,
   lists:   Lists,
   tab:     Hook,
   tabs:    Vec<Node>,
   body:    Node,
   shown:   Option<Node>,
   /// Bumped on each open so a lookup run for an older dialog stops.
   turn:    u64,
   _dialog: Mounted,
}

#[derive(Default)]
struct State {
   presences: HashMap<u64, String>,
   /// `(server, person)` pairs a lookup answered, and whether they are a
   /// member.
   looked_up: HashMap<(u64, u64), bool>,
   hooks:     Vec<Subscription>,
   row:       Option<Action>,
   open:      Option<Open>,
   turn:      u64,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

fn text(json: &Value, key: &str) -> Option<String> {
   json.get(key).and_then(|value| value.text())
}

fn id(json: &Value, key: &str) -> Option<u64> {
   let value = json.get(key)?;
   value
      .text()
      .and_then(|text| text.parse().ok())
      .or_else(|| value.unsigned())
}

fn int(json: &Value, key: &str) -> Option<i64> {
   json.get(key).and_then(|value| value.integer())
}

fn items(json: &Value, key: &str) -> Vec<Value> {
   json
      .get(key)
      .filter(|list| list.kind() == Kind::Array)
      .map(|list| list.items())
      .unwrap_or_default()
}

fn cell_text(cell: Cell) -> Option<String> {
   match cell {
      Cell::Text(text) => Some(text),
      Cell::Blob(bytes) => String::from_utf8(bytes).ok(),
      Cell::Integer(number) => Some(number.to_string()),
      _ => None,
   }
}

fn cell_int(cell: &Cell) -> Option<i64> {
   match cell {
      Cell::Integer(number) => Some(*number),
      Cell::Text(text) => text.parse().ok(),
      _ => None,
   }
}

/// Each row's cells, or none with a warning when the cache refused the query.
async fn query(sql_text: &str, args: Vec<String>) -> Vec<Vec<Cell>> {
   match sql(sql_text.to_owned(), args).await {
      Ok(rows) => rows.rows,
      Err(err) => {
         write(Level::Warn, &format!("cache query failed: {err}"));
         Vec::new()
      },
   }
}

fn marks(count: usize) -> String {
   vec!["?"; count].join(",")
}

fn person(json: &Value) -> Option<Person> {
   Some(Person {
      id:       id(json, "id")?,
      username: text(json, "username").unwrap_or_default(),
      global:   text(json, "global_name"),
      avatar:   text(json, "avatar"),
   })
}

/// People the cache knows, by id; the rest come back with only their id.
async fn people(ids: &[u64]) -> HashMap<u64, Person> {
   let mut found = HashMap::with_capacity(ids.len());
   for chunk in ids.chunks(CHUNK) {
      let query_text = format!(
         "SELECT CAST(v AS TEXT) FROM users WHERE k IN ({})",
         marks(chunk.len())
      );
      let keys = chunk.iter().map(|&user| logic::key(user)).collect();
      for row in query(&query_text, keys).await {
         let cell = row.into_iter().next().and_then(cell_text);
         let value = cell.and_then(|text| Value::parse(&text));
         if let Some(person) = value.as_ref().and_then(person) {
            found.insert(person.id, person);
         }
      }
   }
   for &user in ids {
      found.entry(user).or_insert_with(|| {
         Person {
            id: user,
            ..Person::default()
         }
      });
   }
   found
}

/// Which of `ids` have a member row in `guild`.
async fn members_of(guild: u64, ids: &[u64]) -> HashSet<u64> {
   let mut found = HashSet::new();
   for chunk in ids.chunks(CHUNK) {
      let query_text = format!("SELECT k FROM members WHERE k IN ({})", marks(chunk.len()));
      let keys = chunk
         .iter()
         .map(|&user| logic::member_key(guild, user))
         .collect();
      for row in query(&query_text, keys).await {
         let key = row
            .into_iter()
            .next()
            .and_then(cell_text)
            .unwrap_or_default();
         if let Some(user) = key.rsplit(':').next().and_then(|user| user.parse().ok()) {
            found.insert(user);
         }
      }
   }
   found
}

async fn server(guild: u64) -> Server {
   let mut server = Server {
      id: guild,
      ..Server::default()
   };
   let row = query(
      "SELECT CAST(v AS TEXT) FROM guilds WHERE k = ? LIMIT 1",
      vec![logic::key(guild)],
   )
   .await;
   let cached = row
      .into_iter()
      .next()
      .and_then(|row| row.into_iter().next())
      .and_then(cell_text);
   let (properties, roles, joined) = match cached.as_deref().and_then(Value::parse) {
      Some(json) => {
         let properties = json.get("properties");
         let roles = json.get("roles").map(|roles| roles.items().len());
         (properties, roles, int(&json, "joined_at_ms"))
      },
      None => {
         let fetched = match get(format!("/guilds/{guild}")).await {
            Ok(response) if response.status == 200 => Value::parse(&response.body),
            _ => None,
         };
         let roles = fetched
            .as_ref()
            .and_then(|json| json.get("roles"))
            .map(|r| r.items().len());
         (fetched, roles, None)
      },
   };
   if let Some(json) = properties {
      server.name = text(&json, "name").unwrap_or_default();
      server.icon = text(&json, "icon");
      server.banner = text(&json, "banner");
      server.description = text(&json, "description").filter(|text| !text.is_empty());
      server.owner = id(&json, "owner_id");
      server.vanity = text(&json, "vanity_url_code").filter(|text| !text.is_empty());
      server.locale = text(&json, "preferred_locale").filter(|text| !text.is_empty());
      server.level = int(&json, "verification_level");
      server.boosts = int(&json, "premium_subscription_count");
      server.tier = int(&json, "premium_tier");
   }
   server.roles = roles;
   server.joined_at = joined;
   server.channels = channels(guild).await;
   server
}

/// Channels and categories, leaving out threads like the original's channel
/// store does.
async fn channels(guild: u64) -> Option<i64> {
   let pattern = vec![format!("{}:%", logic::key(guild))];
   let exact = "SELECT COUNT(*) FROM channels WHERE k LIKE ? AND json_extract(CAST(v AS TEXT), \
                '$.type') NOT IN (10, 11, 12)";
   if let Ok(rows) = sql(exact.to_owned(), pattern.clone()).await {
      return rows
         .rows
         .first()
         .and_then(|row| row.first())
         .and_then(cell_int);
   }
   let rows = query("SELECT COUNT(*) FROM channels WHERE k LIKE ?", pattern).await;
   rows.first().and_then(|row| row.first()).and_then(cell_int)
}

async fn owner(server: &Server) -> Option<(Person, Option<String>)> {
   let owner = server.owner?;
   let mut person = people(&[owner]).await.remove(&owner)?;
   if person.username.is_empty()
      && let Ok(response) = get(format!("/users/{owner}")).await
      && response.status == 200
      && let Some(fetched) = Value::parse(&response.body).as_ref().and_then(self::person)
   {
      person = fetched;
   }
   let row = query(
      "SELECT CAST(v AS TEXT) FROM members WHERE k = ? LIMIT 1",
      vec![logic::member_key(server.id, owner)],
   )
   .await;
   let server_avatar = row
      .into_iter()
      .next()
      .and_then(|row| row.into_iter().next())
      .and_then(cell_text)
      .and_then(|text| Value::parse(&text))
      .and_then(|member| text(&member, "avatar"));
   Some((person, server_avatar))
}

async fn lists(guild: u64, options: &Options) -> Lists {
   let mut friends = Vec::new();
   let mut blocked = Vec::new();
   let mut ignored = Vec::new();
   for row in query("SELECT CAST(v AS TEXT) FROM relationships", Vec::new()).await {
      let Some(json) = row
         .into_iter()
         .next()
         .and_then(cell_text)
         .and_then(|t| Value::parse(&t))
      else {
         continue;
      };
      let Some(user) = id(&json, "user_id").or_else(|| id(&json, "id")) else {
         continue;
      };
      match int(&json, "type") {
         Some(1) => friends.push(user),
         Some(2) => blocked.push(user),
         _ => {},
      }
      if json.get("user_ignored").and_then(|flag| flag.boolean()) == Some(true) {
         ignored.push(user);
      }
   }
   let all: Vec<u64> = friends
      .iter()
      .chain(&blocked)
      .chain(&ignored)
      .copied()
      .collect();
   let mut members = members_of(guild, &all).await;
   let mut missing = Vec::new();
   STATE.with_borrow(|state| {
      let lists = [
         (Hook::Friends, &friends),
         (Hook::Blocked, &blocked),
         (Hook::Ignored, &ignored),
      ];
      for (tab, ids) in lists {
         for &user in ids {
            match state.looked_up.get(&(guild, user)) {
               Some(true) => {
                  members.insert(user);
               },
               Some(false) => {},
               None if !members.contains(&user) => missing.push((tab, user)),
               None => {},
            }
         }
      }
   });
   let mutual = mutuals(guild, options).await;
   let known: Vec<u64> = all
      .iter()
      .copied()
      .filter(|user| members.contains(user))
      .collect();
   let found = people(&known).await;
   let pick = |ids: &[u64]| {
      let mut list: Vec<Person> = ids
         .iter()
         .filter(|user| members.contains(user))
         .filter_map(|user| found.get(user).cloned())
         .collect();
      logic::sort_people(&mut list, options.sort());
      list
   };
   Lists {
      friends: pick(&friends),
      blocked: pick(&blocked),
      ignored: pick(&ignored),
      mutual,
      missing,
   }
}

/// Everyone in this server the cache also has in another server you are in.
async fn mutuals(guild: u64, options: &Options) -> Vec<Mutual> {
   let me = current_user();
   let query_text = "SELECT substr(k, 22), group_concat(substr(k, 1, 20)) FROM members WHERE \
                     substr(k, 1, 20) IN (SELECT k FROM guilds) AND substr(k, 22) IN (SELECT \
                     substr(k, 22) FROM members WHERE k LIKE ?) GROUP BY substr(k, 22) HAVING \
                     COUNT(*) > 1";
   let rows = query(query_text, vec![format!("{}:%", logic::key(guild))]).await;
   let shared: Vec<(u64, Vec<u64>)> = rows
      .into_iter()
      .filter_map(|row| {
         let mut cells = row.into_iter();
         let user = cells.next().and_then(cell_text)?.parse().ok()?;
         let guilds = logic::ids(&cells.next().and_then(cell_text)?);
         (Some(user) != me).then_some((user, guilds))
      })
      .collect();
   let ids: Vec<u64> = shared.iter().map(|(user, _)| *user).collect();
   let mut found = people(&ids).await;
   let mut list: Vec<Mutual> = shared
      .into_iter()
      .filter_map(|(user, guilds)| {
         Some(Mutual {
            person: found.remove(&user)?,
            guilds,
         })
      })
      .collect();
   logic::sort_mutuals(&mut list, options.sort());
   list
}

/// Guild icons for the mutual rows, by id.
async fn icons(guilds: &[u64]) -> HashMap<u64, String> {
   let mut found = HashMap::new();
   for chunk in guilds.chunks(CHUNK) {
      let query_text = format!(
         "SELECT k, json_extract(CAST(v AS TEXT), '$.properties.icon') FROM guilds WHERE k IN ({})",
         marks(chunk.len())
      );
      let keys = chunk.iter().map(|&guild| logic::key(guild)).collect();
      for row in query(&query_text, keys).await {
         let mut cells = row.into_iter();
         let guild: Option<u64> = cells
            .next()
            .and_then(cell_text)
            .and_then(|k| k.parse().ok());
         if let (Some(guild), Some(hash)) = (guild, cells.next().and_then(cell_text)) {
            found.insert(guild, logic::guild_icon(guild, &hash, 20));
         }
      }
   }
   found
}

fn stack(gap: Space, align: Align) -> Stack {
   Stack {
      gap,
      align,
      wrap: false,
   }
}

fn node(component: &Component) -> Result<Node, UiError> {
   Node::create(Hook::Dialog.into(), component)
}

fn label(value: impl Into<String>, style: TextStyle) -> Result<Node, UiError> {
   node(&Component::Text(Text {
      value: value.into(),
      style,
      color: None,
   }))
}

fn image(url: String, size: u32) -> Result<Node, UiError> {
   node(&Component::Image(Image {
      url,
      width: size,
      height: size,
   }))
}

fn button(text: String, style: ButtonStyle, active: bool) -> Button {
   Button {
      label: text,
      icon: None,
      style,
      active,
      disabled: false,
   }
}

fn status_dot(status: &str) -> Icon {
   let colour = match status {
      "online" => "#23a55a",
      "idle" => "#f0b232",
      "dnd" => "#f23f43",
      "streaming" => "#593695",
      _ => "#80848e",
   };
   Icon::Svg(format!(
      concat!(
         r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10" "#,
         r#"viewBox="0 0 10 10"><circle cx="5" cy="5" r="5" fill="{colour}"/></svg>"#,
      ),
      colour = colour
   ))
}

fn person_row(
   person: &Person,
   guild: u64,
   icons: Option<(&[u64], &HashMap<u64, String>)>,
) -> Result<Node, UiError> {
   let row = node(&Component::Row(stack(Space::Sm, Align::Center)))?;
   row.insert(
      &image(
         logic::avatar(person.id, person.avatar.as_deref(), None, 64),
         32,
      )?,
      None,
   );
   let status = STATE.with_borrow(|state| state.presences.get(&person.id).cloned());
   row.insert(
      &node(&Component::Icon(status_dot(
         status.as_deref().unwrap_or("offline"),
      )))?,
      None,
   );
   let names = node(&Component::Column(stack(Space::None, Align::Start)))?;
   let shown = if person.username.is_empty() && person.global.is_none() {
      format!("Unknown user {}", person.id)
   } else {
      person.shown().to_owned()
   };
   names.insert(&label(shown, TextStyle::Label)?, None);
   if !person.username.is_empty() && person.global.is_some() {
      names.insert(&label(person.username.clone(), TextStyle::Muted)?, None);
   }
   row.insert(&names, None);
   if let Some((guilds, urls)) = icons {
      let strip = node(&Component::Row(stack(Space::Xs, Align::Center)))?;
      for other in guilds.iter().take(logic::MAX_ICONS) {
         match urls.get(other) {
            Some(url) => strip.insert(&image(url.clone(), 20)?, None),
            None => {
               let name = if *other == guild {
                  "This server"
               } else {
                  "Server"
               };
               strip.insert(&label(logic::acronym(name), TextStyle::Muted)?, None);
            },
         }
      }
      if let Some(more) = logic::more(guilds.len()) {
         strip.insert(&label(more, TextStyle::Muted)?, None);
      }
      row.insert(&strip, None);
   }
   Ok(row)
}

fn field(name: &str, value: Node) -> Result<Node, UiError> {
   let pair = node(&Component::Column(stack(Space::Xs, Align::Start)))?;
   pair.insert(&label(name, TextStyle::Heading)?, None);
   pair.insert(&value, None);
   Ok(pair)
}

fn dash() -> String {
   "-".to_owned()
}

fn unknown() -> String {
   "?".to_owned()
}

fn when(ms: i64, h24: bool) -> String {
   let offset = u64::try_from(ms).ok().and_then(local_offset).unwrap_or(0);
   time::long(ms, offset, h24)
}

fn info(open: &Open, options: &Options) -> Result<Node, UiError> {
   let server = &open.server;
   let column = node(&Component::Column(stack(Space::Md, Align::Stretch)))?;
   if let Some(banner) = &server.banner {
      let url = logic::guild_banner(server.id, banner);
      column.insert(
         &node(&Component::Image(Image {
            url,
            width: 480,
            height: 192,
         }))?,
         None,
      );
      let view = button("Open banner".to_owned(), ButtonStyle::Ghost, false);
      column.insert(
         &Node::create(Hook::ViewBanner.into(), &Component::Button(view))?,
         None,
      );
   }
   let owner = match &open.owner {
      Some((person, server_avatar)) => {
         let row = node(&Component::Row(stack(Space::Sm, Align::Center)))?;
         let avatar = server_avatar.as_deref().map(|hash| (server.id, hash));
         let url = logic::avatar(person.id, person.avatar.as_deref(), avatar, 64);
         row.insert(&image(url, 32)?, None);
         row.insert(
            &label(format!("@{}", person.shown()), TextStyle::Label)?,
            None,
         );
         let view = button("Open avatar".to_owned(), ButtonStyle::Ghost, false);
         row.insert(
            &Node::create(Hook::ViewOwner.into(), &Component::Button(view))?,
            None,
         );
         row
      },
      None if server.owner.is_some() => label("Loading...", TextStyle::Body)?,
      None => label("-", TextStyle::Body)?,
   };
   column.insert(&field("Server Owner", owner)?, None);
   let created = i64::try_from(logic::created_ms(server.id)).unwrap_or(0);
   let vanity = server.vanity.as_ref();
   let channels = server.channels.filter(|&count| count > 0);
   let fields = [
      ("Created At", when(created, options.clock24)),
      (
         "Joined At",
         server
            .joined_at
            .map_or_else(dash, |ms| when(ms, options.clock24)),
      ),
      (
         "Vanity Link",
         vanity.map_or_else(dash, |code| format!("discord.gg/{code}")),
      ),
      (
         "Preferred Locale",
         server.locale.clone().unwrap_or_else(|| "-".to_owned()),
      ),
      (
         "Verification Level",
         logic::verification(server.level).to_owned(),
      ),
      ("Server Boosts", logic::boosts(server.boosts, server.tier)),
      (
         "Channels",
         channels.map_or_else(unknown, |count| count.to_string()),
      ),
      (
         "Roles",
         server
            .roles
            .map_or_else(unknown, |count| count.saturating_sub(1).to_string()),
      ),
   ];
   for (name, value) in fields {
      column.insert(&field(name, label(value, TextStyle::Body)?)?, None);
   }
   Ok(column)
}

async fn tab_body(open_tab: Hook) -> Result<Node, UiError> {
   let options = Options::load();
   let mutual_guilds: Vec<u64> = STATE.with_borrow(|state| {
      let Some(open) = &state.open else {
         return Vec::new();
      };
      if open_tab != Hook::Mutual {
         return Vec::new();
      }
      let all = open
         .lists
         .mutual
         .iter()
         .flat_map(|m| m.guilds.iter().take(logic::MAX_ICONS));
      let mut all: Vec<u64> = all.copied().collect();
      all.sort_unstable();
      all.dedup();
      all
   });
   let urls = icons(&mutual_guilds).await;
   STATE.with_borrow(|state| {
      let Some(open) = &state.open else {
         return node(&Component::Divider);
      };
      if open_tab == Hook::Info {
         return info(open, &options);
      }
      let column = node(&Component::Column(stack(Space::Sm, Align::Stretch)))?;
      let guild = open.server.id;
      let people = match open_tab {
         Hook::Friends => &open.lists.friends,
         Hook::Blocked => &open.lists.blocked,
         Hook::Ignored => &open.lists.ignored,
         _ => {
            if open.lists.mutual.is_empty() {
               column.insert(&label("No mutual users found.", TextStyle::Muted)?, None);
            }
            for mutual in &open.lists.mutual {
               let icons = Some((mutual.guilds.as_slice(), &urls));
               column.insert(&person_row(&mutual.person, guild, icons)?, None);
            }
            return Ok(column);
         },
      };
      if people.is_empty() {
         column.insert(&label("Nobody here.", TextStyle::Muted)?, None);
      }
      for person in people {
         column.insert(&person_row(person, guild, None)?, None);
      }
      Ok(column)
   })
}

fn tab_labels(open: &Open) -> Vec<Button> {
   TABS
      .iter()
      .map(|&tab| {
         let count = match tab {
            Hook::Friends => Some(open.lists.friends.len()),
            Hook::Mutual => Some(open.lists.mutual.len()),
            Hook::Blocked => Some(open.lists.blocked.len()),
            Hook::Ignored => Some(open.lists.ignored.len()),
            _ => None,
         };
         let text = logic::tab_label(tab_name(tab), count);
         button(text, ButtonStyle::Ghost, tab == open.tab)
      })
      .collect()
}

/// Redraws the tab strip and swaps in `tab`'s content.
async fn show(tab: Hook) {
   STATE.with_borrow_mut(|state| {
      if let Some(open) = state.open.as_mut() {
         open.tab = tab;
      }
   });
   let body = match tab_body(tab).await {
      Ok(body) => body,
      Err(err) => {
         toast(&format!("Server Info: {}", err.name()));
         return;
      },
   };
   STATE.with_borrow_mut(|state| {
      let Some(open) = state.open.as_mut() else {
         return;
      };
      if open.tab != tab {
         return;
      }
      for (node, button) in open.tabs.iter().zip(tab_labels(open)) {
         let _ = node.update(&Component::Button(button));
      }
      if let Some(old) = open.shown.take() {
         open.body.remove(&old);
      }
      open.body.insert(&body, None);
      open.shown = Some(body);
   });
}

fn header(server: &Server) -> Result<Node, UiError> {
   let row = node(&Component::Row(stack(Space::Md, Align::Center)))?;
   match &server.icon {
      Some(hash) => row.insert(&image(logic::guild_icon(server.id, hash, 128), 64)?, None),
      None => {
         row.insert(
            &label(logic::acronym(&server.name), TextStyle::Heading)?,
            None,
         )
      },
   }
   let names = node(&Component::Column(stack(Space::Xs, Align::Start)))?;
   names.insert(&label(server.name.clone(), TextStyle::Heading)?, None);
   if let Some(description) = &server.description {
      names.insert(&label(description.clone(), TextStyle::Muted)?, None);
   }
   row.insert(&names, None);
   if server.icon.is_some() {
      let view = button("Open icon".to_owned(), ButtonStyle::Ghost, false);
      row.insert(
         &Node::create(Hook::ViewIcon.into(), &Component::Button(view))?,
         None,
      );
   }
   Ok(row)
}

async fn open(guild: u64) -> Result<(), UiError> {
   let options = Options::load();
   let server = server(guild).await;
   let owner = owner(&server).await;
   let lists = lists(guild, &options).await;
   let root = node(&Component::Column(stack(Space::Md, Align::Stretch)))?;
   root.insert(&header(&server)?, None);
   let strip = node(&Component::Row(Stack {
      gap:   Space::Xs,
      align: Align::Center,
      wrap:  true,
   }))?;
   let mut tabs = Vec::with_capacity(TABS.len());
   for &tab in &TABS {
      let tab_button = button(
         tab_name(tab).to_owned(),
         ButtonStyle::Ghost,
         tab == Hook::Info,
      );
      let tab_node = Node::create(tab.into(), &Component::Button(tab_button))?;
      strip.insert(&tab_node, None);
      tabs.push(tab_node);
   }
   root.insert(&strip, None);
   root.insert(&node(&Component::Divider)?, None);
   let body = node(&Component::Scroll(Scroll {
      max_height: Some(480),
      columns:    1,
   }))?;
   root.insert(&body, None);
   let title = "Server Info".to_owned();
   let dialog = Dialog {
      title,
      subtitle: None,
      size: DialogSize::Medium,
   };
   let mounted = open_dialog(&dialog, &root, None)?;
   let turn = STATE.with_borrow_mut(|state| {
      state.turn += 1;
      state.open = Some(Open {
         server,
         owner,
         lists,
         tab: Hook::Info,
         tabs,
         body,
         shown: None,
         turn: state.turn,
         _dialog: mounted,
      });
      state.turn
   });
   show(Hook::Info).await;
   if options.lookup {
      look_up(guild, turn, &options).await;
   }
   Ok(())
}

/// Asks Discord, one person at a time, whether the friends, blocked and ignored
/// users the cache has no member row for are in this server, then redraws the
/// counts.
async fn look_up(guild: u64, turn: u64, options: &Options) {
   let missing: Vec<(Hook, u64)> = STATE.with_borrow(|state| {
      state
         .open
         .as_ref()
         .map(|open| open.lists.missing.clone())
         .unwrap_or_default()
   });
   for (tab, user) in missing.into_iter().take(options.lookups()) {
      if STATE.with_borrow(|state| state.open.as_ref().map(|open| open.turn) != Some(turn)) {
         return;
      }
      let path = format!("/users/{user}/profile?with_mutual_guilds=true&guild_id={guild}");
      let member = match get(path).await {
         Ok(response) if response.status == 200 => {
            Value::parse(&response.body).map(|body| {
               body
                  .get("guild_member")
                  .is_some_and(|member| member.kind() == Kind::Object)
                  || items(&body, "mutual_guilds")
                     .iter()
                     .any(|mutual| id(mutual, "id") == Some(guild))
            })
         },
         Ok(response) if response.status == 404 || response.status == 403 => Some(false),
         Ok(response) => {
            write(
               Level::Warn,
               &format!("profile lookup answered {}", response.status),
            );
            None
         },
         Err(err) => {
            write(
               Level::Warn,
               &format!("profile lookup failed: {}", err.name()),
            );
            None
         },
      };
      let Some(member) = member else {
         sleep(options.gap()).await;
         continue;
      };
      let person = if member {
         people(&[user]).await.remove(&user)
      } else {
         None
      };
      let redraw = STATE.with_borrow_mut(|state| {
         if state.looked_up.len() >= LOOKED_UP_MAX {
            state.looked_up.clear();
         }
         state.looked_up.insert((guild, user), member);
         let open = state.open.as_mut().filter(|open| open.turn == turn)?;
         let person = person?;
         let list = match tab {
            Hook::Friends => &mut open.lists.friends,
            Hook::Blocked => &mut open.lists.blocked,
            _ => &mut open.lists.ignored,
         };
         list.push(person);
         logic::sort_people(list, options.sort());
         Some(open.tab)
      });
      if let Some(shown) = redraw {
         show(shown).await;
      }
      sleep(options.gap()).await;
   }
}

fn open_url_or_say(url: String) {
   if let Err(err) = open_url(&url) {
      toast(&format!("Server Info: {}", err.name()));
   }
}

fn presence(state: &mut State, json: &Value) {
   let user = json
      .get("user")
      .and_then(|user| id(&user, "id"))
      .or_else(|| id(json, "user_id"));
   let (Some(user), Some(status)) = (user, text(json, "status")) else {
      return;
   };
   if state.presences.len() >= PRESENCES_MAX && !state.presences.contains_key(&user) {
      state.presences.clear();
   }
   state.presences.insert(user, status);
}

fn supplemental(json: &Value) {
   let Some(merged) = json.get("merged_presences") else {
      return;
   };
   STATE.with_borrow_mut(|state| {
      for friend in items(&merged, "friends") {
         presence(state, &friend);
      }
      for guild in items(&merged, "guilds") {
         for member in guild.items() {
            presence(state, &member);
         }
      }
   });
}

fn menu_row() -> Result<(), String> {
   let action = MessageAction {
      row:         Choice {
         label:  "Server Info".to_owned(),
         icon:   None,
         danger: false,
      },
      priority:    0,
      conditional: false,
      children:    Vec::new(),
   };
   let row = add_menu_action(Hook::Menu.into(), MenuTarget::Guild, &action)
      .map_err(|err| format!("server menu: {}", err.name()))?;
   STATE.with_borrow_mut(|state| state.row = Some(row));
   Ok(())
}

struct ServerInfo;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   tags: Hook,
   grants: [gateway, discord_read],
   description: "Allows you to view info about a server",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for ServerInfo {
   async fn init() -> Result<(), String> {
      let all = || {
         Filter {
            channel: None,
            guild:   None,
            author:  None,
         }
      };
      let gateway = |err: GatewayError| err.name().to_owned();
      let mut hooks = vec![
         subscribe(
            Hook::Supplemental.into(),
            Event::ReadySupplemental.name(),
            all(),
         )
         .map_err(gateway)?,
      ];
      let optional = [
         (Hook::Presence, "PRESENCE_UPDATE"),
         (Hook::Relationship, "RELATIONSHIP_ADD"),
      ];
      for (hook, event) in optional {
         match subscribe(hook.into(), event, all()) {
            Ok(hook) => hooks.push(hook),
            Err(err) => write(Level::Warn, &format!("{event}: {}", err.name())),
         }
      }
      STATE.with_borrow_mut(|state| state.hooks = hooks);
      menu_row()
   }

   async fn gateway_event(tag: Hook, payload: &Payload) {
      let json = payload.json();
      match tag {
         Hook::Supplemental => supplemental(&json),
         Hook::Presence => STATE.with_borrow_mut(|state| presence(state, &json)),
         Hook::Relationship => {
            if let Some(user) = json.get("presence") {
               STATE.with_borrow_mut(|state| presence(state, &user));
            }
         },
         _ => {},
      }
   }

   async fn ui_event(tag: Hook, event: UiEvent, _place: Place) {
      match (tag, event) {
         (Hook::Dialog, UiEvent::Dismissed) => STATE.with_borrow_mut(|state| state.open = None),
         (Hook::ViewIcon | Hook::ViewBanner | Hook::ViewOwner, UiEvent::Press) => {
            let url = STATE.with_borrow(|state| {
               let open = state.open.as_ref()?;
               let server = &open.server;
               match tag {
                  Hook::ViewIcon => {
                     server
                        .icon
                        .as_deref()
                        .map(|hash| logic::guild_icon(server.id, hash, 4096))
                  },
                  Hook::ViewBanner => {
                     server
                        .banner
                        .as_deref()
                        .map(|hash| logic::guild_banner(server.id, hash))
                  },
                  _ => {
                     open.owner.as_ref().map(|(person, server_avatar)| {
                        let avatar = server_avatar.as_deref().map(|hash| (server.id, hash));
                        logic::avatar(person.id, person.avatar.as_deref(), avatar, 512)
                     })
                  },
               }
            });
            if let Some(url) = url {
               open_url_or_say(url);
            }
         },
         (tab, UiEvent::Press) if TABS.contains(&tab) => show(tab).await,
         _ => {},
      }
   }

   async fn menu_action(_tag: Hook, _child: Option<u32>, _target: MenuTarget, guild: u64) {
      if let Err(err) = open(guild).await {
         toast(&format!("Server Info: {}", err.name()));
      }
   }
}
