//! Per-account DM pins, categories and a browsable list of pinned conversations.
mod logic;
mod page;

use std::{
   cell::RefCell,
   collections::HashMap,
};

use logic::{
   Entry,
   PinAction,
   Pins,
};
use exports::sunbird::plugin::ui_handler::Event as UiEvent;
use sunbird::plugin::{
   commands::{
      Argument,
      Command,
      Outcome,
      Parameter,
      ParameterKind,
      Value,
      declare,
   },
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::current_user,
   json::Value as Json,
   log::{
      Level,
      write,
   },
   storage,
   stores::{
      Cell,
      sql,
   },
   types::{Icon, Place},
   ui::{
      Action,
      Choice,
      Decorator,
      MenuAction,
      MenuTarget,
      Piece,
      Rendered,
      add_menu_action,
      decorate,
      toast,
   },
};
use sunbird_sdk::{
   Decoration,
   Event,
};

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum PinOrder {
   #[choice(value = "recent", label = "Most recent message")]
   Recent,
   #[choice(value = "custom", label = "Custom")]
   Custom,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "pinOrder",
      title = "Pinned DM order",
      description = "Sort pinned DMs within each category by latest message or by your own order",
      default = PinOrder::Recent
   )]
   order:   PinOrder,
   #[setting(
      key = "markPinned",
      title = "Mark pinned DMs",
      description = "Show a pin after the name of someone whose DM you pinned (also in server member lists)",
      default = true
   )]
   mark:    bool,
   #[setting(
      key = "mark",
      title = "Mark",
      description = "What is shown after a pinned person's name",
      default = "📌"
   )]
   symbol:  String,
   #[setting(
      key = "pinnedCommand",
      title = "/pinned command",
      description = "Use /pinned to open the Pins page or manage pins and categories",
      default = true
   )]
   command: bool,
}

const PIN: u32 = 1;
const UNPIN: u32 = 2;
const DRAW: u32 = 3;
const PINNED: u32 = 4;
const CHANNELS: u32 = 5;
const MOVE_UP: u32 = 6;
const MOVE_DOWN: u32 = 7;
const DELETED: u32 = 8;

const MENU_ROWS: [(u32, &str, PinAction); 4] = [
   (PIN, "Pin DM", PinAction::Pin),
   (UNPIN, "Unpin DM", PinAction::Unpin),
   (MOVE_UP, "Move pinned DM up", PinAction::Up),
   (MOVE_DOWN, "Move pinned DM down", PinAction::Down),
];

fn action_for_menu_tag(tag: u32) -> Option<PinAction> {
   MENU_ROWS.iter().find_map(|&(id, _, action)| (id == tag).then_some(action))
}

#[derive(Default)]
struct State {
   account:   Option<u64>,
   pins:      Pins,
   /// The one-to-one DM channel with each person, from Discord's cache.
   dm_of:     HashMap<u64, u64>,
   rows:      Vec<Action>,
   destinations: logic::Destinations,
   category_menu: Option<Action>,
   command:   Option<Command>,
   decorator: Option<Decorator>,
   hooks:     Vec<Subscription>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn log(text: &str) {
   write(Level::Warn, &format!("hc-halo-pin-dms: {text}"));
}

fn cell_u64(cell: Option<&Cell>) -> Option<u64> {
   match cell {
      Some(Cell::Text(text)) => text.parse().ok(),
      Some(Cell::Integer(n)) => u64::try_from(*n).ok(),
      _ => None,
   }
}

fn cell_text(cell: Option<&Cell>) -> Option<String> {
   match cell {
      Some(Cell::Text(text)) => Some(text.clone()),
      _ => None,
   }
}

/// Each person's one-to-one DM channel in Discord's cache.
async fn cached_dms() -> HashMap<u64, u64> {
   let query = "SELECT CAST(json_extract(CAST(v AS TEXT), '$.recipient_ids[0]') AS TEXT), \
                json_extract(CAST(v AS TEXT), '$.id') FROM channels \
                WHERE k GLOB '00000000000000000000:*' AND json_valid(CAST(v AS TEXT)) \
                AND json_extract(CAST(v AS TEXT), '$.type') = 1 \
                AND json_array_length(json_extract(CAST(v AS TEXT), '$.recipient_ids')) = 1";
   let rows = sql(query.to_owned(), Vec::new()).await.map(|rows| rows.rows).unwrap_or_default();
   rows.iter().filter_map(|row| Some((cell_u64(row.first())?, cell_u64(row.get(1))?))).collect()
}

fn json_field(value: &Json, field: &str) -> String {
   value.get(field).map(|field| field.to_text()).unwrap_or_default()
}

fn load_pins(account: Option<u64>) -> Pins {
   let Some(raw) = account.and_then(|account| storage::get(&logic::key(account))) else {
      return Pins::default();
   };
   if !raw.trim_start().starts_with('{') {
      return Pins { uncategorised: logic::parse_pins(&raw), ..Pins::default() };
   }
   let Some(value) = Json::parse(&raw) else { return Pins::default() };
   let mut pins = Pins {
      uncategorised: logic::parse_pins(&json_field(&value, "uncategorised")),
      ..Pins::default()
   };
   for group in value.get("categories").map(|groups| groups.items()).unwrap_or_default() {
      let Some(name) = group.get("name").and_then(|name| name.text()) else { continue };
      if pins.add_category(&name).is_err() {
         continue;
      }
      let index = pins.categories.len() - 1;
      pins.categories[index].collapsed = group.get("collapsed").and_then(|value| value.boolean()).unwrap_or(false);
      for channel in logic::parse_pins(&json_field(&group, "pins")) {
         pins.assign(channel, Some(index));
      }
   }
   pins
}

async fn reload() {
   let account = current_user();
   page::close();
   STATE.with_borrow_mut(|state| {
      state.account = account;
      state.pins = load_pins(account);
      state.dm_of.clear();
   });
   sync_categories();
   let dm_of = cached_dms().await;
   if current_user() != account {
      return;
   }
   STATE.with_borrow_mut(|state| state.dm_of.extend(dm_of));
   redraw(None);
}

fn redraw(user: Option<u64>) {
   STATE.with_borrow(|state| {
      if let Some(decorator) = &state.decorator {
         decorator.invalidate(user);
      }
   });
}

const PIN_PATH: &str = "M7 3h10M9 3v7l-4 5h14l-4-5V3M12 15v6";
const FOLDER_PATH: &str = "M3 6a2 2 0 0 1 2-2h5l2 3h7a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2ZM3 10h18";

fn icon(path: &str) -> Icon {
   Icon::Svg(format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" width="24" height="24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="{path}"/></svg>"#))
}

fn choice(label: &str, path: &str) -> Choice {
   Choice { label: label.to_owned(), icon: Some(icon(path)), danger: false }
}

fn row(label: &str, path: &str) -> MenuAction {
   MenuAction {
      row:         choice(label, path),
      priority:    0,
      conditional: true,
      children:    Vec::new(),
   }
}

fn sync_categories() {
   let (tag, children) = STATE.with_borrow_mut(|state| {
      state.category_menu = None;
      state.destinations.rebuild(state.account, &state.pins);
      let children: Vec<_> = state.destinations.names.iter().map(|name| choice(name, FOLDER_PATH)).collect();
      (state.destinations.tag, children)
   });
   if children.is_empty() {
      return;
   }
   let action = MenuAction { children, ..row("Pin DM to category", FOLDER_PATH) };
   match add_menu_action(tag, MenuTarget::User, &action) {
      Ok(handle) => STATE.with_borrow_mut(|state| state.category_menu = Some(handle)),
      Err(err) => log(&format!("category menu: {}", err.name())),
   }
}

fn sync(options: &Options) {
   // Old handles go first: a command name is refused as taken while its old handle lives.
   STATE.with_borrow_mut(|state| {
      state.rows.clear();
      state.decorator = None;
      state.command = None;
   });
   let mut rows = Vec::new();
   for (tag, label, action) in MENU_ROWS {
      let path = match action {
         PinAction::Pin => PIN_PATH,
         PinAction::Unpin => "M3 3l18 18M9 3h8M15 3v7l4 5M8 11l-3 4h10M12 15v6",
         PinAction::Up => "M5 11l7-7 7 7M12 4v16",
         PinAction::Down => "M5 13l7 7 7-7M12 20V4",
      };
      match add_menu_action(tag, MenuTarget::User, &row(label, path)) {
         Ok(action) => rows.push(action),
         Err(err) => log(&format!("{label}: {}", err.name())),
      }
   }
   let decorator = options.mark.then(|| {
      decorate(DRAW, Decoration::MemberName.name(), 0).map_err(|err| log(&format!("mark: {}", err.name()))).ok()
   });
   let command = options.command.then(|| {
      let fields = [
         ("action", "Browse, list, pin, unpin, up, down, move, create, rename, delete, or category-up/down"),
         ("category", "Category name, or Uncategorised when moving a pin out of a category"),
         ("name", "New category name when renaming"),
      ].map(|(name, description)| Parameter {
         name: name.to_owned(), description: description.to_owned(),
         kind: ParameterKind::Text, required: false,
      });
      declare(PINNED, "pinned", "List or manage your pinned DMs", None, &fields)
      .map_err(|err| log(&format!("/pinned: {err:?}")))
      .ok()
   });
   STATE.with_borrow_mut(|state| {
      state.rows = rows;
      state.decorator = decorator.flatten();
      state.command = command.flatten();
   });
}

/// The DM channel with `user`, looking in Discord's cache again when it was not known.
async fn dm_with(user: u64, account: u64) -> Option<u64> {
   if current_user() != Some(account) || STATE.with_borrow(|state| state.account != Some(account)) {
      return None;
   }
   if let Some(channel) = STATE.with_borrow(|state| state.dm_of.get(&user).copied()) {
      return Some(channel);
   }
   let dm_of = cached_dms().await;
   if current_user() != Some(account) {
      return None;
   }
   let channel = dm_of.get(&user).copied();
   STATE.with_borrow_mut(|state| state.dm_of.extend(dm_of));
   channel
}

fn account_pins(account: u64) -> Option<Pins> {
   STATE.with_borrow(|state| {
      (state.account == Some(account) && current_user() == Some(account)).then(|| state.pins.clone())
   })
}

fn save_pins(account: u64, pins: Pins) -> Result<(), &'static str> {
   if let Err(err) = storage::set(&logic::key(account), &pins.to_json()) {
      log(&format!("could not save the pins: {err:?}"));
      return Err("Could not save your pins.");
   }
   STATE.with_borrow_mut(|state| state.pins = pins);
   Ok(())
}

fn change_pin(account: u64, channel: u64, action: PinAction, category: Option<&str>) -> Result<&'static str, &'static str> {
   let mut pins = account_pins(account).ok_or("Your account changed. Try again.")?;
   if matches!(action, PinAction::Up | PinAction::Down) && Options::load().order != PinOrder::Custom {
      return Err("Choose Custom in the Pinned DM order setting to move pins.");
   }
   if let (PinAction::Pin, Some(name)) = (action, category) {
      let index = if name.eq_ignore_ascii_case("Uncategorised") {
         None
      } else {
         Some(pins.category(name).ok_or("That category does not exist.")?)
      };
      if !pins.assign(channel, index) {
         return Err("This DM is already pinned there.");
      }
   } else if !pins.change(channel, action) {
      return Err(match action {
         PinAction::Pin => "This DM is already pinned.",
         PinAction::Unpin => "This DM is already unpinned.",
         PinAction::Up | PinAction::Down => "This DM cannot move any further in that direction.",
      });
   }
   save_pins(account, pins)?;
   page::close();
   if matches!(action, PinAction::Pin | PinAction::Unpin) {
      let user = STATE.with_borrow(|state| {
         state.dm_of.iter().find_map(|(&user, &dm)| (dm == channel).then_some(user))
      });
      redraw(user);
   }
   Ok(match action {
      PinAction::Pin => "DM pinned",
      PinAction::Unpin => "DM unpinned",
      PinAction::Up => "Pinned DM moved up",
      PinAction::Down => "Pinned DM moved down",
   })
}

async fn open_dm(place: Place) -> Result<u64, &'static str> {
   let channel = place.channel.ok_or("Open a DM or group DM to change its pin.")?;
   let query = "SELECT json_extract(CAST(v AS TEXT), '$.type') FROM channels WHERE k = ?1";
   let rows = sql(query.to_owned(), vec![logic::dm_key(channel)]).await
      .map_err(|_| "Could not look up this DM.")?.rows;
   if !logic::is_dm(rows.first().and_then(|row| cell_u64(row.first()))) {
      return Err("Open a DM or group DM to change its pin.");
   }
   Ok(channel)
}

async fn entries(pins: &Pins) -> Result<HashMap<u64, Entry>, String> {
   let ids = pins.uncategorised.iter().chain(pins.categories.iter().flat_map(|group| &group.pins));
   let keys = ids.clone().map(|&id| format!("\"{}\"", logic::dm_key(id))).collect::<Vec<_>>();
   if keys.is_empty() {
      return Ok(HashMap::new());
   }
   let query = "SELECT substr(c.k, 22), json_extract(CAST(c.v AS TEXT), '$.type'), \
       CAST(json_extract(CAST(c.v AS TEXT), '$.recipient_ids[0]') AS TEXT), \
       json_extract(CAST(c.v AS TEXT), '$.name'), \
       CAST(json_extract(CAST(c.v AS TEXT), '$.last_message_id') AS TEXT), \
       COALESCE(json_extract(CAST(u.v AS TEXT), '$.global_name'), json_extract(CAST(u.v AS TEXT), '$.username')) \
       FROM channels c LEFT JOIN users u ON u.k = printf('%020d', json_extract(CAST(c.v AS TEXT), '$.recipient_ids[0]')) \
       AND json_valid(CAST(u.v AS TEXT)) \
       WHERE c.k IN (SELECT value FROM json_each(?1)) AND json_valid(CAST(c.v AS TEXT))";
   let rows = sql(query.to_owned(), vec![format!("[{}]", keys.join(","))]).await?.rows;
   let mut entries: HashMap<_, _> = rows.iter().filter_map(|row| {
      let channel = cell_u64(row.first())?;
      let kind = cell_u64(row.get(1));
      if !logic::is_dm(kind) {
         return None;
      }
      let (user, name) = if kind == Some(1) {
         (cell_u64(row.get(2)), cell_text(row.get(5)))
      } else {
         (None, cell_text(row.get(3)))
      };
      Some((channel, Entry { channel, user, name, last_message: cell_u64(row.get(4)) }))
   }).collect();
   for &channel in ids {
      entries.entry(channel).or_insert_with(|| Entry {
         channel, user: None, name: Some("Saved DM".to_owned()), last_message: None,
      });
   }
   Ok(entries)
}

fn groups<'a>(pins: &'a Pins, entries: &'a HashMap<u64, Entry>) -> Vec<logic::Group<'a>> {
   let recent = Options::load().order == PinOrder::Recent;
   let group = |name, channels: &[u64], collapsed| logic::Group {
      name,
      collapsed,
      entries: logic::ordered(channels, recent, |id| entries.get(&id)?.last_message)
         .iter().filter_map(|id| entries.get(id)).collect(),
   };
   let mut groups: Vec<_> = pins.categories.iter().map(|category| {
      group(category.name.as_str(), &category.pins, category.collapsed)
   }).collect();
   if !pins.uncategorised.is_empty() {
      groups.push(group("Uncategorised", &pins.uncategorised, false));
   }
   groups
}

fn edit_category(account: u64, action: &str, category: Option<&str>, name: Option<&str>) -> Result<&'static str, &'static str> {
   let mut pins = account_pins(account).ok_or("Your account changed. Try again.")?;
   let category = category.ok_or("Enter a category name in the category field.")?;
   let reply = if action == "create" {
      pins.add_category(category)?;
      "Category created"
   } else {
      let index = pins.category(category).ok_or("That category does not exist.")?;
      match action {
         "rename" => {
            pins.rename_category(index, name.ok_or("Enter the new name in the name field.")?)?;
            "Category renamed"
         }
         "delete" => {
            pins.categories.remove(index);
            "Category deleted and its DMs unpinned"
         }
         "category-up" | "category-down" => {
            let direction = if action == "category-up" { -1 } else { 1 };
            if !logic::move_item(&mut pins.categories, index, direction) {
               return Err("This category cannot move any further in that direction.");
            }
            "Category moved"
         }
         _ => return Err("Unknown category action."),
      }
   };
   save_pins(account, pins)?;
   sync_categories();
   page::close();
   if action == "delete" {
      redraw(None);
   }
   Ok(reply)
}

struct PinDms;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway],
   description: "Pin, group and reorder DMs and group chats with /pinned",
   version: "0.2.2",
   author: "Halo",
)]
impl Plugin for PinDms {
   async fn init() -> Result<(), String> {
      let none = Filter { channel: None, guild: None, author: None };
      let hook = subscribe(CHANNELS, Event::ChannelCreate.name(), none)
         .map_err(|err| format!("CHANNEL_CREATE: {}", err.name()))?;
      let deleted = subscribe(DELETED, Event::ChannelDelete.name(), none)
         .map_err(|err| format!("CHANNEL_DELETE: {}", err.name()))?;
      STATE.with_borrow_mut(|state| state.hooks = vec![hook, deleted]);
      sync(&Options::load());
      reload().await;
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, settings: Options) {
      sync(&settings);
   }

   async fn account_switched(_user: u64) {
      reload().await;
   }

   async fn gateway_event(tag: u32, payload: &Payload) {
      if tag == DELETED {
         if let Some(channel) = payload.id() {
            STATE.with_borrow_mut(|state| state.dm_of.retain(|_, dm| *dm != channel));
            redraw(None);
         }
         return;
      }
      let json = payload.json();
      if json.get("type").and_then(|kind| kind.unsigned()) != Some(1) {
         return;
      }
      let recipients = json.get("recipient_ids").or_else(|| json.get("recipients")).map(|list| list.items()).unwrap_or_default();
      let user = recipients.first().and_then(|first| first.unsigned().or_else(|| first.get("id")?.unsigned()));
      if let (Some(user), Some(channel), 1) = (user, payload.id(), recipients.len()) {
         STATE.with_borrow_mut(|state| state.dm_of.insert(user, channel));
         redraw(Some(user));
      }
   }

   fn render(_tag: u32, user: u64) -> Option<Rendered> {
      let pinned = STATE.with_borrow(|state| {
         state.account == current_user() && state.dm_of.get(&user)
            .is_some_and(|&channel| state.pins.group(channel).is_some())
      });
      if !pinned {
         return None;
      }
      let symbol = Options::load().symbol;
      let text = if symbol.trim().is_empty() { "📌".to_owned() } else { symbol };
      Some(Rendered { pieces: vec![Piece { text, color: None, icons: Vec::new() }], tint: None })
   }

   fn menu_action_visible(tag: u32, _target: MenuTarget, user: u64) -> bool {
      if tag >= 100 {
         return STATE.with_borrow(|state| {
            state.destinations.tag == tag && state.category_menu.is_some()
               && state.account == current_user() && state.dm_of.contains_key(&user)
         });
      }
      let Some(action) = action_for_menu_tag(tag) else { return false };
      if matches!(action, PinAction::Up | PinAction::Down) && Options::load().order != PinOrder::Custom {
         return false;
      }
      STATE.with_borrow(|state| {
         if state.account != current_user() {
            return false;
         }
         let Some(channel) = state.dm_of.get(&user) else { return false };
         action.available(state.pins.group(*channel).unwrap_or_default(), *channel)
      })
   }

   async fn menu_action(tag: u32, child: Option<u32>, _target: MenuTarget, user: u64) {
      if let Some(index) = child {
         let Some(account) = current_user() else { return };
         let selection = STATE.with_borrow(|state| {
            let category = state.destinations.resolve(tag, account, index)?;
            Some((*state.dm_of.get(&user)?, category.to_owned()))
         });
         if let Some((channel, category)) = selection {
            toast(change_pin(account, channel, PinAction::Pin, Some(&category)).unwrap_or_else(|message| message));
         }
         return;
      }
      let (Some(action), Some(account)) = (action_for_menu_tag(tag), current_user()) else { return };
      let Some(channel) = dm_with(user, account).await else {
         toast("You have no DM with them to pin");
         return;
      };
      toast(change_pin(account, channel, action, None).unwrap_or_else(|message| message));
   }

   async fn command_with(_tag: u32, arguments: Vec<Argument>, place: Place) -> Outcome {
      let Some(account) = current_user() else {
         return Outcome::Reply("Sign in to see your pins.".to_owned());
      };
      let field = |name| arguments.iter().find_map(|argument| {
         match &argument.value {
            Value::Text(text) if argument.name == name => Some(text.trim()),
            _ => None,
         }
      }).filter(|text| !text.is_empty());
      let action = field("action").unwrap_or_default().to_ascii_lowercase();
      if matches!(action.as_str(), "" | "browse" | "list") {
         let Some(pins) = account_pins(account) else {
            return Outcome::Reply("Your account changed. Try again.".to_owned());
         };
         let Ok(entries) = entries(&pins).await else {
            return Outcome::Reply("Could not look up your pinned DMs.".to_owned());
         };
         if account_pins(account).as_ref() != Some(&pins) {
            return Outcome::Reply("Your pins changed while loading. Try again.".to_owned());
         }
         if action != "list" {
            return match page::show(account, &pins, entries, place.channel) {
               Ok(()) => Outcome::None,
               Err(err) => Outcome::Reply(format!("Could not open Pin DMs: {err:?}")),
            };
         }
         return Outcome::Reply(logic::reply(&groups(&pins, &entries)));
      }
      let category = field("category");
      let result = if matches!(action.as_str(), "create" | "rename" | "delete" | "category-up" | "category-down") {
         edit_category(account, &action, category, field("name"))
      } else if let Some(pin_action) = PinAction::parse(&action) {
         match open_dm(place).await {
            Ok(channel) => change_pin(account, channel, pin_action, category),
            Err(err) => Err(err),
         }
      } else if action == "move" {
         match (category, open_dm(place).await) {
            (Some(category), Ok(channel)) => change_pin(account, channel, PinAction::Pin, Some(category)),
            (_, Err(err)) => Err(err),
            (None, _) => Err("Enter a category name, or Uncategorised."),
         }
      } else {
         Err("Use browse, list, pin, unpin, up, down, move, create, rename, delete, category-up or category-down.")
      };
      Outcome::Reply(result.unwrap_or_else(|message| message).to_owned())
   }

   async fn ui_event(tag: u32, event: UiEvent, _place: Place) {
      page::on_event(tag, event);
   }
}
