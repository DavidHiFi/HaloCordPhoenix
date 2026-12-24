mod logic;

use std::{
   cell::RefCell,
   collections::HashMap,
};

use exports::sunbird::plugin::ui_handler::Event as UiEvent;
use logic::{
   Access,
   Hit,
   Index,
   Landing,
   Mode,
   Overwrite,
   Spot,
};
use sunbird::plugin::{
   host::current_user,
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
   types::Place,
   ui::{
      Align,
      Button,
      ButtonStyle,
      Component,
      Dialog,
      DialogSize,
      Icon,
      Input,
      InputStyle,
      Mounted,
      Node,
      Scroll,
      Shortcut,
      Space,
      Stack,
      Text,
      TextStyle,
      UiError,
      add_shortcut,
      mount,
      navigate,
      open_dialog,
      open_url,
      toast,
   },
};
use sunbird_sdk::Slot;

const BUTTON: u32 = 1;
const DIALOG: u32 = 2;
const SEARCH: u32 = 3;
const CLOSE: u32 = 4;
const SHORTCUT: u32 = 5;
/// `HIT + n` opens the n-th result.
const HIT: u32 = 1000;
/// Keep each read below the host's row limit, then continue from the last key.
const CHANNEL_PAGE: usize = 1000;

/// Discord's magnifying glass, 24 by 24.
const SEARCH_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="currentColor" fill-rule="evenodd" d="M15.62 17.03a9 9 0 1 1 1.41-1.41l4.68 4.67a1 1 0 0 1-1.42 1.42l-4.67-4.68ZM17 10a7 7 0 1 1-14 0 7 7 0 0 1 14 0Z" clip-rule="evenodd"/></svg>"#;

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum LandOn {
   #[choice(value = "last", label = "The channel you last had open there")]
   Last,
   #[choice(value = "first", label = "The first channel you can see")]
   First,
   #[choice(value = "system", label = "The server's welcome messages channel")]
   System,
   #[choice(value = "rules", label = "The server's rules channel")]
   Rules,
}

impl LandOn {
   fn landing(self) -> Landing {
      match self {
         Self::Last => Landing::Last,
         Self::First => Landing::First,
         Self::System => Landing::System,
         Self::Rules => Landing::Rules,
      }
   }
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "showButton",
      title = "Search button",
      description = "Show the search button at the top of the server list",
      default = true
   )]
   button:   bool,
   #[setting(
      key = "buttonLabel",
      title = "Button text",
      description = "Words beside the magnifying glass. Leave empty for just the icon",
      default = ""
   )]
   label:    String,
   #[setting(
      key = "shortcut",
      title = "Shortcut",
      description = "Keys that open the search, like Ctrl+Shift+F. Needs Ctrl or Alt. Empty for \
                     none",
      default = ""
   )]
   shortcut: String,
   #[setting(
      key = "searchChannels",
      title = "Find channels too",
      description = "List text, announcement and forum channels as well as servers",
      default = true
   )]
   channels: bool,
   #[setting(
      key = "landOn",
      title = "Opening a server goes to",
      description = "Which channel a server opens on",
      default = LandOn::Last
   )]
   land_on:  LandOn,
   #[setting(
      key = "mostResults",
      title = "Most results",
      description = "How many matches the list shows, from 1 to 200",
      default = 50.0
   )]
   most:     f64,
   #[setting(
      key = "placeholder",
      title = "Search box hint",
      description = "The grey text in the empty search box",
      default = "Where would you like to go?"
   )]
   hint:     String,
}

struct Server {
   system: Option<u64>,
   rules:  Option<u64>,
   access: Access,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Channels {
   Idle,
   Loading,
   Ready,
   Failed,
}

/// The open dialog. Dropping it closes the dialog and frees everything it
/// loaded.
struct Shown {
   id:               u64,
   _dialog:          Mounted,
   root:             Node,
   list:             Option<Node>,
   hits:             Vec<Hit>,
   empty:            &'static str,
   query:            (Mode, String),
   most:             usize,
   include_channels: bool,
   me:               Option<u64>,
   servers:          Option<HashMap<u64, Server>>,
   servers_failed:   bool,
   index:            Index,
   channels:         Channels,
}

#[derive(Default)]
struct State {
   button:      Option<(Node, Mounted)>,
   shortcut:    Option<Mounted>,
   shown:       Option<Shown>,
   next_dialog: u64,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn button(label: String, icon: Option<Icon>, style: ButtonStyle) -> Component {
   Component::Button(Button {
      label,
      icon,
      style,
      active: false,
      disabled: false,
   })
}

fn line(value: String, style: TextStyle) -> Component {
   Component::Text(Text {
      value,
      style,
      color: None,
   })
}

fn stack(gap: Space, align: Align) -> Stack {
   Stack {
      gap,
      align,
      wrap: false,
   }
}

fn cell_text(cell: &Cell) -> Option<String> {
   match cell {
      Cell::Text(text) => Some(text.clone()),
      Cell::Blob(bytes) => String::from_utf8(bytes.clone()).ok(),
      Cell::Integer(number) => Some(number.to_string()),
      _ => None,
   }
}

fn cell_id(cell: &Cell) -> Option<u64> {
   match cell {
      Cell::Integer(number) => u64::try_from(*number).ok(),
      _ => cell_text(cell)?.trim().parse().ok(),
   }
}

fn cell_int(cell: &Cell) -> Option<i64> {
   match cell {
      Cell::Integer(number) => Some(*number),
      Cell::Real(number) => Some(*number as i64),
      _ => cell_text(cell)?.trim().parse().ok(),
   }
}

async fn query(text: &str, args: Vec<String>) -> Option<Vec<Vec<Cell>>> {
   match sql(text.to_owned(), args).await {
      Ok(rows) => Some(rows.rows),
      Err(err) => {
         write(
            Level::Warn,
            &format!("hc-server-search: cache query failed: {err}"),
         );
         None
      },
   }
}

fn json_id(json: &Value, key: &str) -> Option<u64> {
   let value = json.get(key)?;
   value
      .text()
      .and_then(|text| text.parse().ok())
      .or_else(|| value.unsigned())
}

fn json_bits(json: &Value, key: &str) -> Option<u64> {
   let value = json.get(key)?;
   value
      .text()
      .and_then(|text| logic::bits(&text))
      .or_else(|| value.unsigned())
}

/// A channel's permission overwrites from their JSON text.
fn overwrites(cell: Option<&Cell>) -> Option<Vec<Overwrite>> {
   if matches!(cell, None | Some(Cell::Null)) {
      return Some(Vec::new());
   }
   json_items(cell)?
      .iter()
      .map(|item| {
         let kind = item.get("type")?;
         let member = match (kind.integer(), kind.text().as_deref()) {
            (Some(0), _) | (_, Some("0" | "role")) => false,
            (Some(1), _) | (_, Some("1" | "member")) => true,
            _ => return None,
         };
         Some(Overwrite {
            id: json_id(item, "id")?,
            member,
            allow: json_bits(item, "allow")?,
            deny: json_bits(item, "deny")?,
         })
      })
      .collect()
}

fn channel_visible(access: &Access, guild: u64, me: u64, rules: Option<&Cell>) -> bool {
   access.unrestricted()
      || (access.known
         && overwrites(rules).is_some_and(|rules| logic::can_view(access, guild, me, &rules)))
}

const FIELD: &str = "json_extract(CAST(v AS TEXT), ";

/// Guild fields exist at the root in some cache versions and under
/// `properties` in others. The alias keeps the member join unambiguous.
fn guild_field(name: &str) -> String {
   format!(
      "COALESCE(json_extract(CAST(g.v AS TEXT), '$.properties.{name}'), json_extract(CAST(g.v AS \
       TEXT), '$.{name}'))"
   )
}

async fn load_servers(me: Option<u64>) -> Option<(HashMap<u64, Server>, Index)> {
   let text = format!(
      "SELECT g.k, {}, {}, {}, {}, {}, json_extract(CAST(m.v AS TEXT), '$.roles') FROM guilds g \
       LEFT JOIN members m ON m.k = g.k || ':' || ?",
      guild_field("name"),
      guild_field("owner_id"),
      guild_field("system_channel_id"),
      guild_field("rules_channel_id"),
      guild_field("roles"),
   );
   let mut servers = HashMap::new();
   let mut index = Index::default();
   let rows = query(&text, vec![me.map(logic::key).unwrap_or_default()]).await?;
   for row in &rows {
      let Some(id) = row.first().and_then(cell_id) else {
         continue;
      };
      let role_bits: HashMap<u64, u64> = json_items(row.get(5))
         .unwrap_or_default()
         .iter()
         .filter_map(|role| Some((json_id(role, "id")?, json_bits(role, "permissions")?)))
         .collect();
      let roles: Option<Vec<u64>> = json_items(row.get(6)).and_then(|items| {
         items
            .iter()
            .map(|item| {
               item
                  .text()
                  .and_then(|text| text.parse().ok())
                  .or_else(|| item.unsigned())
            })
            .collect()
      });
      let owner = me.is_some_and(|me| row.get(2).and_then(cell_id) == Some(me));
      let access = Access::from_roles(id, owner, &role_bits, roles);
      let name = row
         .get(1)
         .and_then(cell_text)
         .unwrap_or_else(|| id.to_string());
      index.add_server(id, name);
      servers.insert(id, Server {
         system: row.get(3).and_then(cell_id),
         rules: row.get(4).and_then(cell_id),
         access,
      });
   }
   Some((servers, index))
}

fn json_items(cell: Option<&Cell>) -> Option<Vec<Value>> {
   let text = cell.and_then(cell_text)?;
   let list = Value::parse(&text).filter(|list| list.kind() == Kind::Array)?;
   Some(list.items())
}

fn with_dialog<T>(id: u64, action: impl FnOnce(&mut Shown) -> T) -> Option<T> {
   STATE.with_borrow_mut(|state| {
      state
         .shown
         .as_mut()
         .filter(|shown| shown.id == id)
         .map(action)
   })
}

async fn load_channels(id: u64) -> Option<Vec<(u64, u64, String)>> {
   let types = logic::SEARCHED_TYPES.map(|t| t.to_string()).join(",");
   // SQLite's LIKE only folds ASCII. Match the names in Rust so the query and
   // the index use the same Unicode case conversion.
   let text = format!(
      "SELECT k, {FIELD}'$.name'), {FIELD}'$.permission_overwrites') FROM channels WHERE k > ? \
       AND {FIELD}'$.type') IN ({types}) ORDER BY k LIMIT {CHANNEL_PAGE}"
   );
   let mut after = String::new();
   let mut channels = Vec::new();
   loop {
      let rows = query(&text, vec![after]).await?;
      with_dialog(id, |shown| {
         let (Some(servers), Some(me)) = (&shown.servers, shown.me) else {
            return;
         };
         channels.extend(rows.iter().filter_map(|row| {
            let (guild, channel) = logic::channel_ids(&cell_text(row.first()?)?)?;
            let server = servers.get(&guild)?;
            if !channel_visible(&server.access, guild, me, row.get(2)) {
               return None;
            }
            let name = row.get(1).and_then(cell_text)?;
            Some((guild, channel, name))
         }));
      })?;
      if rows.len() < CHANNEL_PAGE {
         return Some(channels);
      }
      after = rows.last()?.first().and_then(cell_text)?;
   }
}

fn redraw(shown: &mut Shown) {
   let (mode, needle) = &shown.query;
   let mut hits = Vec::new();
   let empty = if shown.servers_failed {
      "Could not load servers. Reopen search to try again."
   } else if shown.servers.is_none() {
      "Loading servers…"
   } else if *mode == Mode::Channels && needle.is_empty() {
      "Type part of a channel's name."
   } else {
      hits = shown
         .index
         .hits(*mode, needle, shown.include_channels, shown.most);
      if logic::searches_channels(*mode, needle, shown.include_channels) {
         match shown.channels {
            Channels::Idle | Channels::Loading => "Loading channels…",
            Channels::Failed => "Could not load channels. Reopen search to try again.",
            Channels::Ready => "Nothing found.",
         }
      } else {
         "Nothing found."
      }
   };
   if let Err(err) = draw(shown, hits, empty) {
      toast(&format!(
         "Server Search: could not draw the results ({})",
         err.name()
      ));
   }
}

async fn refresh(id: u64) {
   let load = with_dialog(id, |shown| {
      let (mode, needle) = &shown.query;
      let load = shown.servers.is_some()
         && shown.channels == Channels::Idle
         && logic::searches_channels(*mode, needle, shown.include_channels);
      if load {
         shown.channels = Channels::Loading;
      }
      redraw(shown);
      load
   });
   if load != Some(true) {
      return;
   }
   let channels = load_channels(id).await;
   with_dialog(id, |shown| {
      if let Some(channels) = channels {
         shown.index.set_channels(channels);
         shown.channels = Channels::Ready;
      } else {
         shown.channels = Channels::Failed;
      }
      redraw(shown);
   });
}

fn draw(shown: &mut Shown, hits: Vec<Hit>, empty: &'static str) -> Result<(), UiError> {
   if shown.list.is_some() && shown.hits == hits && (!hits.is_empty() || shown.empty == empty) {
      return Ok(());
   }
   let list = Node::create(
      DIALOG,
      &Component::Scroll(Scroll {
         max_height: Some(420),
         columns:    1,
      }),
   )?;
   if hits.is_empty() {
      list.insert(
         &Node::create(DIALOG, &line(empty.to_owned(), TextStyle::Muted))?,
         None,
      );
   }
   for (n, hit) in hits.iter().enumerate() {
      let node = Node::create(
         HIT + n as u32,
         &button(logic::label(hit), None, ButtonStyle::Ghost),
      )?;
      list.insert(&node, None);
   }
   if let Some(old) = shown.list.take() {
      shown.root.remove(&old);
   }
   shown.root.insert(&list, None);
   shown.list = Some(list);
   shown.hits = hits;
   shown.empty = empty;
   Ok(())
}

async fn open_search() {
   let id = STATE.with_borrow_mut(|state| {
      state.shown = None;
      state.next_dialog = state.next_dialog.wrapping_add(1);
      state.next_dialog
   });
   let options = Options::load();
   let me = current_user();
   let opened = (|| {
      let root = Node::create(DIALOG, &Component::Column(stack(Space::Md, Align::Stretch)))?;
      root.insert(
         &Node::create(
            SEARCH,
            &Component::Input(Input {
               initial:     String::new(),
               placeholder: options.hint.clone(),
               style:       InputStyle::Search,
               multiline:   false,
            }),
         )?,
         None,
      );
      root.insert(
         &Node::create(
            DIALOG,
            &line(
               "Start with * for servers only or # for channels only.".to_owned(),
               TextStyle::Muted,
            ),
         )?,
         None,
      );
      let footer = Node::create(DIALOG, &Component::Row(stack(Space::Sm, Align::End)))?;
      footer.insert(
         &Node::create(
            CLOSE,
            &button("Close".to_owned(), None, ButtonStyle::Secondary),
         )?,
         None,
      );
      let dialog = Dialog {
         title:    "Search".to_owned(),
         subtitle: None,
         size:     DialogSize::Medium,
      };
      let mounted = open_dialog(&dialog, &root, Some(&footer))?;
      Ok::<_, UiError>(Shown {
         id,
         _dialog: mounted,
         root,
         list: None,
         hits: Vec::new(),
         empty: "",
         query: (Mode::All, String::new()),
         most: logic::most(options.most),
         include_channels: options.channels,
         me,
         servers: None,
         servers_failed: false,
         index: Index::default(),
         channels: if me.is_some() {
            Channels::Idle
         } else {
            Channels::Failed
         },
      })
   })();
   match opened {
      Ok(mut shown) => {
         redraw(&mut shown);
         STATE.with_borrow_mut(|state| state.shown = Some(shown));
      },
      Err(err) => {
         toast(&format!(
            "Server Search: could not open the search ({})",
            err.name()
         ));
         return;
      },
   }
   let loaded = load_servers(me).await;
   if with_dialog(id, |shown| {
      if let Some((servers, index)) = loaded {
         shown.servers = Some(servers);
         shown.index = index;
      } else {
         shown.servers_failed = true;
      }
   })
   .is_some()
   {
      refresh(id).await;
   }
}

/// Where a server press lands, or none when Discord should pick the last open
/// channel.
async fn landing_channel(id: u64, guild: u64, land_on: Landing) -> Option<u64> {
   if land_on == Landing::Last {
      return None;
   }
   let text = format!(
      "SELECT k, {FIELD}'$.type'), {FIELD}'$.position'), {FIELD}'$.parent_id'), \
       {FIELD}'$.permission_overwrites') FROM channels WHERE k LIKE ?"
   );
   let rows = query(&text, vec![format!("{}:%", logic::key(guild))]).await?;
   let (me, system, rules, access) = with_dialog(id, |shown| {
      let server = shown.servers.as_ref()?.get(&guild)?;
      Some((
         shown.me?,
         server.system,
         server.rules,
         server.access.clone(),
      ))
   })??;
   let mut categories = HashMap::new();
   let mut candidates = Vec::new();
   for row in &rows {
      let Some(id) = row
         .first()
         .and_then(cell_text)
         .and_then(|k| k.split_once(':')?.1.parse().ok())
      else {
         continue;
      };
      let kind = row.get(1).and_then(cell_int).unwrap_or(-1);
      let position = row.get(2).and_then(cell_int).unwrap_or(0);
      if kind == 4 {
         categories.insert(id, position);
      } else if logic::SEARCHED_TYPES.contains(&kind) {
         let parent = row.get(3).and_then(cell_id);
         let visible = channel_visible(&access, guild, me, row.get(4));
         candidates.push((id, position, parent, visible));
      }
   }
   let spots: Vec<Spot> = candidates
      .into_iter()
      .map(|(id, position, parent, visible)| {
         Spot {
            id,
            position,
            parent_position: parent.map(|p| categories.get(&p).copied().unwrap_or(i64::MAX)),
            visible,
         }
      })
      .collect();
   logic::landing(&spots, land_on, system, rules)
}

async fn go(n: usize, submitted: Option<String>) {
   let Some((id, hit)) = STATE.with_borrow(|state| {
      let shown = state.shown.as_ref()?;
      if let Some(submitted) = submitted
         && (logic::parse_query(&submitted) != shown.query
            || (shown.channels == Channels::Loading
               && logic::searches_channels(shown.query.0, &shown.query.1, shown.include_channels)))
      {
         return None;
      }
      Some((shown.id, shown.hits.get(n)?.clone()))
   }) else {
      return;
   };
   let channel = match hit.channel {
      Some(channel) => Some(channel),
      None => landing_channel(id, hit.guild, Options::load().land_on.landing()).await,
   };
   if with_dialog(id, |_| ()).is_none() {
      return;
   }
   let opened = match channel {
      Some(channel) => navigate(Some(hit.guild), channel, None),
      None => open_url(&format!("discord://-/channels/{}", hit.guild)),
   };
   match opened {
      Ok(()) => STATE.with_borrow_mut(|state| state.shown = None),
      Err(err) => {
         toast(&format!(
            "Server Search: could not open {} ({})",
            hit.name,
            err.name()
         ))
      },
   }
}

fn place_button(options: &Options) {
   STATE.with_borrow_mut(|state| {
      state.button = None;
      if !options.button {
         return;
      }
      let icon = Some(Icon::Svg(SEARCH_SVG.to_owned()));
      let placed = Node::create(
         BUTTON,
         &button(
            options.label.trim().to_owned(),
            icon,
            ButtonStyle::Secondary,
         ),
      )
      .and_then(|node| Ok((mount(Slot::ServerList.name(), &node)?, node)));
      match placed {
         Ok((mounted, node)) => state.button = Some((node, mounted)),
         Err(err) => {
            toast(&format!(
               "Server Search: no room for the button ({})",
               err.name()
            ))
         },
      }
   });
}

fn place_shortcut(options: &Options) {
   let mounted = logic::shortcut(&options.shortcut).and_then(|keys| {
      add_shortcut(SHORTCUT, &Shortcut {
         key:   keys.key,
         ctrl:  keys.ctrl,
         shift: keys.shift,
         alt:   keys.alt,
      })
      .inspect_err(|err| {
         write(
            Level::Info,
            &format!("hc-server-search: no shortcut: {}", err.name()),
         )
      })
      .ok()
   });
   STATE.with_borrow_mut(|state| state.shortcut = mounted);
}

struct ServerSearch;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway],
   description: "Navigate your servers better with a quick search button",
   version: "0.1.1",
   author: "DavidHiFi",
)]
impl Plugin for ServerSearch {
   async fn init() -> Result<(), String> {
      let options = Options::load();
      place_button(&options);
      place_shortcut(&options);
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      match key {
         OptionsKey::Button | OptionsKey::Label => place_button(&settings),
         OptionsKey::Shortcut => place_shortcut(&settings),
         OptionsKey::Channels | OptionsKey::Most => {
            let id = STATE.with_borrow_mut(|state| {
               let shown = state.shown.as_mut()?;
               shown.include_channels = settings.channels;
               shown.most = logic::most(settings.most);
               Some(shown.id)
            });
            if let Some(id) = id {
               refresh(id).await;
            }
         },
         _ => {},
      }
   }

   async fn ui_event(tag: u32, event: UiEvent, _place: Place) {
      match (tag, event) {
         (BUTTON | SHORTCUT, UiEvent::Press) => open_search().await,
         (CLOSE, UiEvent::Press) | (DIALOG, UiEvent::Dismissed) => {
            STATE.with_borrow_mut(|state| state.shown = None);
         },
         (SEARCH, UiEvent::Input(text)) => {
            let query = logic::parse_query(&text);
            let changed = STATE.with_borrow_mut(|state| {
               let shown = state.shown.as_mut().filter(|shown| shown.query != query)?;
               shown.query = query;
               Some(shown.id)
            });
            if let Some(id) = changed {
               refresh(id).await;
            }
         },
         (SEARCH, UiEvent::Submit(text)) => go(0, Some(text)).await,
         (tag, UiEvent::Press) if tag >= HIT => go((tag - HIT) as usize, None).await,
         _ => {},
      }
   }
}
