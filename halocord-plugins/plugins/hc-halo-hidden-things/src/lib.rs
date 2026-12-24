//! Show Hidden Things: Halo's ShowHiddenThings, ShowHiddenChannels and ShowResourceChannels.
//! "Invites paused" in a server's tooltip while its invites are paused, and a "Hidden channels"
//! row in a server's menu (and `/hiddenchannels`) that opens a page of the channels Phoenix
//! leaves out of the list: those you can't see, with who can, and the Server Guide's resource
//! channels. Phoenix's channel list takes no rows from plugins, so the channels are on a page.
//! Everything comes from Discord's own cache; nothing is asked of Discord.
mod logic;

use std::{
   cell::RefCell,
   collections::HashMap,
};

use exports::sunbird::plugin::ui_handler::Event as UiEvent;
use logic::{
   Overwrite,
   Role,
};
use sunbird::plugin::{
   commands::{
      Command,
      Outcome,
      register,
   },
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
   json::Value,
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
      Action,
      Align,
      Button,
      ButtonStyle,
      Choice,
      Component,
      Decorator,
      MenuAction,
      MenuTarget,
      Mounted,
      Node,
      Piece,
      Rendered,
      Space,
      Stack,
      Text,
      TextStyle,
      add_menu_action,
      copy,
      decorate,
      open_page,
      toast,
   },
};
use sunbird_sdk::Decoration;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "showInvitesPaused",
      title = "Invites paused",
      description = "A server's tooltip in the server list says \"Invites paused\" while its invites are paused",
      default = true
   )]
   invites_paused: bool,
   #[setting(
      key = "hiddenChannels",
      title = "Hidden channels",
      description = "\"Hidden channels\" in a server's menu, and /hiddenchannels, list the channels you can't see and who can",
      default = true
   )]
   hidden:         bool,
   #[setting(
      key = "resourceChannels",
      title = "Resource channels",
      description = "The same page also lists the channels the server shows only in its Server Guide",
      default = true
   )]
   resources:      bool,
   #[setting(
      key = "showTopics",
      title = "Show topics",
      description = "Show each hidden channel's topic when Discord has it",
      default = true
   )]
   topics:         bool,
   #[setting(
      key = "defaultAllowedUsersAndRolesDropdownState",
      title = "Allowed users and roles",
      description = "Whether the allowed users and roles list on hidden channels should be open by default",
      default = true
   )]
   who:            bool,
}

const TOOLTIP: u32 = 1;
const MENU: u32 = 2;
const COMMAND: u32 = 3;
const GUILD_UPDATE: u32 = 4;
const STATIC: u32 = 10;
const FIRST_BUTTON: u32 = 100;

const AMBER: u32 = 0xFFF0_B232;

#[derive(Default)]
struct State {
   paused:  HashMap<u64, u64>,
   tooltip: Option<Decorator>,
   hooks:   Vec<Subscription>,
   row:     Option<Action>,
   command: Option<Command>,
   page:    Option<Mounted>,
   links:   Vec<(u32, String)>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn cell_text(cell: Option<&Cell>) -> Option<String> {
   match cell? {
      Cell::Text(text) => Some(text.clone()),
      Cell::Integer(number) => Some(number.to_string()),
      _ => None,
   }
}

fn snowflake(value: &Value) -> Option<u64> {
   value.text().and_then(|text| text.parse().ok()).or_else(|| value.unsigned())
}

/// Until when each server's invites are paused (`u64::MAX` for no end), from the cache.
async fn load_paused() -> HashMap<u64, u64> {
   let query = "SELECT ltrim(k, '0'), EXISTS(SELECT 1 FROM \
                json_each(json_extract(CAST(v AS TEXT), '$.properties.features')) WHERE value = ?), \
                json_extract(CAST(v AS TEXT), '$.properties.incidents_data.invites_disabled_until') FROM guilds";
   let rows = match sql(query.to_owned(), vec![logic::INVITES_DISABLED.to_owned()]).await {
      Ok(rows) => rows.rows,
      Err(err) => {
         write(Level::Warn, &format!("hc-halo-hidden-things: reading paused invites: {err}"));
         return HashMap::new();
      },
   };
   rows
      .iter()
      .filter_map(|row| {
         let guild = cell_text(row.first())?.parse().ok()?;
         let forever = matches!(row.get(1), Some(Cell::Integer(1)));
         let until = if forever { Some(u64::MAX) } else { cell_text(row.get(2)).and_then(|at| logic::iso_ms(&at)) };
         Some((guild, until?))
      })
      .collect()
}

struct Channel {
   id:         u64,
   kind:       i64,
   name:       String,
   position:   i64,
   parent:     Option<u64>,
   flags:      u64,
   overwrites: Vec<Overwrite>,
}

fn parse_channel(json: &Value) -> Option<Channel> {
   let overwrites = json
      .get("permission_overwrites")
      .map(|list| list.items())
      .unwrap_or_default()
      .iter()
      .filter_map(|over| {
         Some(Overwrite {
            id:    over.get("id").as_ref().and_then(snowflake)?,
            kind:  u8::try_from(over.get("type").and_then(|kind| kind.unsigned()).unwrap_or(0)).unwrap_or(0),
            allow: over.get("allow").as_ref().and_then(snowflake).unwrap_or(0),
            deny:  over.get("deny").as_ref().and_then(snowflake).unwrap_or(0),
         })
      })
      .collect();
   Some(Channel {
      id: json.get("id").as_ref().and_then(snowflake)?,
      kind: json.get("type").and_then(|kind| kind.integer()).unwrap_or(0),
      name: json.get("name").and_then(|name| name.text()).unwrap_or_default(),
      position: json.get("position").and_then(|position| position.integer()).unwrap_or(0),
      parent: json.get("parent_id").as_ref().and_then(snowflake),
      flags: json.get("flags").and_then(|flags| flags.unsigned()).unwrap_or(0),
      overwrites,
   })
}

struct Server {
   name:     String,
   owner:    Option<u64>,
   roles:    HashMap<u64, Role>,
   my_roles: Vec<u64>,
   channels: Vec<Channel>,
   topics:   HashMap<u64, String>,
}

async fn load_server(guild: u64, me: u64) -> Result<Server, String> {
   let key = logic::key(guild);
   let rows = sql("SELECT CAST(v AS TEXT) FROM guilds WHERE k = ?".to_owned(), vec![key.clone()]).await?.rows;
   let json = cell_text(rows.first().and_then(|row| row.first()))
      .and_then(|text| Value::parse(&text))
      .ok_or("Discord hasn't loaded this server yet")?;
   let properties = json.get("properties");
   let name = properties.as_ref().and_then(|props| props.get("name")).and_then(|name| name.text()).unwrap_or_default();
   let owner = properties.as_ref().and_then(|props| props.get("owner_id")).as_ref().and_then(snowflake);
   let mut roles = HashMap::new();
   for role in json.get("roles").map(|list| list.items()).unwrap_or_default() {
      let Some(id) = role.get("id").as_ref().and_then(snowflake) else { continue };
      roles.insert(id, Role {
         name:        role.get("name").and_then(|name| name.text()).unwrap_or_default(),
         permissions: role.get("permissions").as_ref().and_then(snowflake).unwrap_or(0),
         position:    role.get("position").and_then(|position| position.integer()).unwrap_or(0),
      });
   }
   let member = sql(
      "SELECT json_extract(CAST(v AS TEXT), '$.roles') FROM members WHERE k = ?".to_owned(),
      vec![format!("{key}:{}", logic::key(me))],
   )
   .await?
   .rows;
   let my_roles = cell_text(member.first().and_then(|row| row.first()))
      .and_then(|text| Value::parse(&text))
      .map(|list| list.items().iter().filter_map(snowflake).collect())
      .unwrap_or_default();
   let rows =
      sql("SELECT CAST(v AS TEXT) FROM channels WHERE k LIKE ?".to_owned(), vec![format!("{key}:%")]).await?.rows;
   let channels = rows
      .iter()
      .filter_map(|row| Value::parse(&cell_text(row.first())?))
      .filter_map(|json| parse_channel(&json))
      .collect();
   let rows = sql(
      "SELECT ltrim(substr(k, 22), '0'), CAST(v AS TEXT) FROM channel_topics WHERE k LIKE ?".to_owned(),
      vec![format!("{key}:%")],
   )
   .await
   .map(|rows| rows.rows)
   .unwrap_or_default();
   let topics = rows
      .iter()
      .filter_map(|row| {
         let id = cell_text(row.first())?.parse().ok()?;
         let topic = Value::parse(&cell_text(row.get(1))?)?.text()?;
         Some((id, topic))
      })
      .collect();
   Ok(Server { name, owner, roles, my_roles, channels, topics })
}

fn node(tag: u32, component: &Component) -> Result<Node, String> {
   Node::create(tag, component).map_err(|err| format!("{err:?}"))
}

fn column(gap: Space) -> Result<Node, String> {
   node(STATIC, &Component::Column(Stack { gap, align: Align::Stretch, wrap: false }))
}

fn label(value: String, style: TextStyle) -> Result<Node, String> {
   node(STATIC, &Component::Text(Text { value, style, color: None }))
}

/// A channel's line: its name, its kind and, under a category, the category's name.
fn line(channel: &Channel, categories: &HashMap<u64, String>) -> String {
   let kind = logic::kind_name(channel.kind).unwrap_or("Channel");
   match channel.parent.and_then(|parent| categories.get(&parent)) {
      Some(category) => format!("🔒 #{} · {kind} · in {category}", channel.name),
      None => format!("🔒 #{} · {kind}", channel.name),
   }
}

async fn show_page(guild: u64) -> Result<(), String> {
   let options = Options::load();
   let me = current_user().ok_or("not signed in yet")?;
   let server = load_server(guild, me).await?;
   let mut categories = HashMap::new();
   for channel in server.channels.iter().filter(|channel| channel.kind == 4) {
      categories.insert(channel.id, channel.name.clone());
   }
   let category_position: HashMap<u64, i64> =
      server.channels.iter().filter(|channel| channel.kind == 4).map(|channel| (channel.id, channel.position)).collect();
   let mut listed: Vec<&Channel> =
      server.channels.iter().filter(|channel| logic::kind_name(channel.kind).is_some() && channel.kind != 4).collect();
   listed.sort_by_key(|channel| {
      (channel.parent.and_then(|parent| category_position.get(&parent).copied()).unwrap_or(-1), channel.position)
   });
   let sees = |channel: &Channel| {
      logic::can_view(me, guild, server.owner, &server.my_roles, &server.roles, &channel.overwrites)
   };
   let hidden: Vec<&Channel> = listed.iter().copied().filter(|channel| !sees(channel)).collect();
   let resources: Vec<&Channel> =
      listed.iter().copied().filter(|channel| channel.flags & logic::RESOURCE_FLAG != 0 && sees(channel)).collect();
   write(
      Level::Info,
      &format!(
         "hc-halo-hidden-things: server has {} channels, {} hidden from you, {} resource channels",
         listed.len(),
         hidden.len(),
         resources.len()
      ),
   );

   let root = column(Space::Lg)?;
   let mut links = Vec::new();
   let mut next = FIRST_BUTTON;
   if options.hidden {
      let section = column(Space::Sm)?;
      section.insert(&label(format!("Hidden channels in {} ({})", server.name, hidden.len()), TextStyle::Heading)?, None);
      if hidden.is_empty() {
         section.insert(&label("You can see every channel here.".to_owned(), TextStyle::Muted)?, None);
      }
      for channel in &hidden {
         let item = node(STATIC, &Component::Column(Stack { gap: Space::None, align: Align::Start, wrap: false }))?;
         item.insert(&label(line(channel, &categories), TextStyle::Body)?, None);
         if options.topics
            && let Some(topic) = server.topics.get(&channel.id).filter(|topic| !topic.trim().is_empty())
         {
            item.insert(&label(topic.clone(), TextStyle::Muted)?, None);
         }
         if options.who {
            let (names, people) = logic::seen_by(guild, &server.roles, &channel.overwrites);
            let mut who = if names.is_empty() { "No role".to_owned() } else { logic::short_list(&names, 6) };
            if people > 0 {
               who.push_str(&format!(", and {people} {} by name", if people == 1 { "person" } else { "people" }));
            }
            item.insert(&label(format!("Seen by: {who}"), TextStyle::Muted)?, None);
         }
         section.insert(&item, None);
      }
      root.insert(&section, None);
   }
   if options.resources {
      let section = column(Space::Sm)?;
      section.insert(
         &label(format!("Resource channels (Server Guide) ({})", resources.len()), TextStyle::Heading)?,
         None,
      );
      if resources.is_empty() {
         section.insert(&label("This server has none.".to_owned(), TextStyle::Muted)?, None);
      }
      for channel in &resources {
         let row = node(STATIC, &Component::Row(Stack { gap: Space::Md, align: Align::Center, wrap: false }))?;
         let kind = logic::kind_name(channel.kind).unwrap_or("Channel");
         row.insert(&label(format!("#{} · {kind}", channel.name), TextStyle::Body)?, None);
         let tag = next;
         next += 1;
         row.insert(
            &node(tag, &Component::Button(Button {
               label:    "Copy link".to_owned(),
               icon:     None,
               style:    ButtonStyle::Secondary,
               active:   false,
               disabled: false,
            }))?,
            None,
         );
         links.push((tag, logic::channel_link(guild, channel.id)));
         section.insert(&row, None);
      }
      root.insert(&section, None);
   }
   let page = open_page("Hidden channels", &root).map_err(|err| format!("{err:?}"))?;
   STATE.with_borrow_mut(|state| {
      state.page = Some(page);
      state.links = links;
   });
   Ok(())
}

fn sync(options: &Options) {
   let wants_row = options.hidden || options.resources;
   STATE.with_borrow_mut(|state| {
      if !wants_row {
         state.row = None;
         state.command = None;
         return;
      }
      if state.row.is_none() {
         let row = MenuAction {
            row:         Choice { label: "Hidden channels".to_owned(), icon: None, danger: false },
            priority:    0,
            conditional: false,
            children:    Vec::new(),
         };
         match add_menu_action(MENU, MenuTarget::Guild, &row) {
            Ok(action) => state.row = Some(action),
            Err(err) => write(Level::Warn, &format!("hc-halo-hidden-things: server menu row: {}", err.name())),
         }
      }
      if state.command.is_none() {
         match register(COMMAND, "hiddenchannels", "Lists this server's channels you can't see, and who can", None) {
            Ok(command) => state.command = Some(command),
            Err(err) => write(Level::Warn, &format!("hc-halo-hidden-things: /hiddenchannels: {err:?}")),
         }
      }
      if let Some(tooltip) = &state.tooltip {
         tooltip.invalidate(None);
      }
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

struct HiddenThings;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway],
   enabled: false,
   description: "Show Hidden Things: \"Invites paused\" in server tooltips, and a page of the channels you can't see and the Server Guide's resource channels",
   version: "0.1.1",
   author: "Halo",
)]
impl Plugin for HiddenThings {
   async fn init() -> Result<(), String> {
      let tooltip = decorate(TOOLTIP, Decoration::ServerTooltip.name(), 0)
         .map_err(|err| format!("server-tooltip: {}", err.name()))?;
      let none = Filter { channel: None, guild: None, author: None };
      let hooks = match subscribe(GUILD_UPDATE, "GUILD_UPDATE", none) {
         Ok(hook) => vec![hook],
         Err(err) => {
            write(Level::Warn, &format!("hc-halo-hidden-things: GUILD_UPDATE: {}", err.name()));
            Vec::new()
         },
      };
      let paused = load_paused().await;
      write(Level::Info, &format!("hc-halo-hidden-things: {} servers have paused invites", paused.values().filter(|until| **until > now()).count()));
      STATE.with_borrow_mut(|state| {
         state.tooltip = Some(tooltip);
         state.hooks = hooks;
         state.paused = paused;
      });
      sync(&Options::load());
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, settings: Options) {
      sync(&settings);
   }

   async fn gateway_event(_tag: u32, payload: &Payload) {
      let json = payload.json();
      let Some(guild) = json.get("id").as_ref().and_then(snowflake).or_else(|| payload.guild()) else { return };
      let Some(features) = json.get("features") else { return };
      let forever =
         features.items().iter().any(|feature| feature.text().as_deref() == Some(logic::INVITES_DISABLED));
      let until = json
         .get("incidents_data")
         .and_then(|incidents| incidents.get("invites_disabled_until"))
         .and_then(|at| at.text())
         .and_then(|at| logic::iso_ms(&at));
      let paused = if forever { Some(u64::MAX) } else { until };
      STATE.with_borrow_mut(|state| {
         let changed = match paused {
            Some(until) => state.paused.insert(guild, until) != Some(until),
            None => state.paused.remove(&guild).is_some(),
         };
         if changed && let Some(tooltip) = &state.tooltip {
            tooltip.invalidate(Some(guild));
         }
      });
   }

   fn render(_tag: u32, guild: u64) -> Option<Rendered> {
      let until = STATE.with_borrow(|state| state.paused.get(&guild).copied())?;
      if !Options::load().invites_paused || until <= now() {
         return None;
      }
      Some(Rendered {
         pieces: vec![Piece { text: "Invites paused".to_owned(), color: Some(AMBER), icons: Vec::new() }],
         tint:   None,
      })
   }

   async fn menu_action(_tag: u32, _child: Option<u32>, _target: MenuTarget, id: u64) {
      if let Err(err) = show_page(id).await {
         toast(&format!("Could not list the channels: {err}"));
      }
   }

   async fn command(_tag: u32, _args: String, place: Place) -> Outcome {
      // Sunbird's desktop place names only the channel; the server comes from its cache key.
      let guild = match (place.guild, place.channel) {
         (Some(guild), _) => Some(guild),
         (None, Some(channel)) => guild_of(channel).await,
         (None, None) => None,
      };
      let Some(guild) = guild else {
         return Outcome::Reply("Open a server first.".to_owned());
      };
      match show_page(guild).await {
         Ok(()) => Outcome::None,
         Err(err) => Outcome::Reply(format!("Could not list the channels: {err}")),
      }
   }

   async fn ui_event(tag: u32, event: UiEvent, _place: Place) {
      match event {
         UiEvent::Press => {
            if let Some(link) = STATE.with_borrow(|state| state.links.iter().find(|(button, _)| *button == tag).map(|(_, link)| link.clone())) {
               copy(&link);
               toast("Copied the channel's link");
            }
         },
         UiEvent::Dismissed => STATE.with_borrow_mut(|state| {
            state.page = None;
            state.links.clear();
         }),
         _ => {},
      }
   }
}
