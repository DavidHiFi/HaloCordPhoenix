//! Audit Log Channel: a server's audit log as its own page.
//!
//! The TestCord plugin put an Audit Log row in the channel list and a page
//! behind it. Phoenix has no sidebar row slot for plugins, so this puts the
//! row on the server's right-click menu instead, opening the same page: the
//! entries Discord sends, newest first, with a search box over who did what
//! to whom, and a button that loads older entries, like the original's
//! grouped fetch. Names can be hidden for streaming, as its page did.

mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler::Event as UiEvent;
use sunbird::plugin::{
   discord::get,
   json::Value,
   types::Place,
   ui::{
      Action,
      Align,
      Button,
      ButtonStyle,
      Choice,
      Component,
      Input,
      InputStyle,
      MenuAction,
      MenuTarget,
      Mounted,
      Node,
      Scroll,
      Space,
      Stack,
      Text,
      TextStyle,
      UiError,
      add_menu_action,
      open_page,
      toast,
   },
};

const ROW: u32 = 10;
const PAGE: u32 = 11;
const SEARCH: u32 = 12;
const MORE: u32 = 13;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "label",
      title = "Row label",
      description = "The row on a server's right-click menu",
      default = "Audit Log"
   )]
   label:         String,
   #[setting(
      key = "entriesPerPage",
      title = "Entries per load",
      description = "How many audit entries each load fetches, from 10 to 100",
      default = 50.0
   )]
   per_page:      f64,
   #[setting(
      key = "hideNames",
      title = "Hide names",
      description = "Show \"Someone\" in place of names, like the original page did in Streamer Mode",
      default = false
   )]
   hide_names:    bool,
}

struct Entry {
   id:       u64,
   line:     String,
   haystack: String,
}

struct Page {
   _page:  Mounted,
   guild:  u64,
   list:   Node,
   count:  Node,
   rows:   Vec<Node>,
   shown:  Vec<usize>,
   entries: Vec<Entry>,
   query:  String,
}

#[derive(Default)]
struct State {
   row:   Option<Action>,
   page:  Option<Page>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn id(json: &Value, key: &str) -> Option<u64> {
   let value = json.get(key)?;
   value.text().and_then(|text| text.parse().ok()).or_else(|| value.unsigned())
}

fn text_of(value: String, style: TextStyle) -> Component {
   Component::Text(Text { value, style, color: None })
}

fn stack(gap: Space, align: Align) -> Stack {
   Stack { gap, align, wrap: false }
}

/// The name Discord sends for one user in an audit log reply.
fn user_name(users: &[Value], user: u64) -> String {
   for person in users {
      if id(person, "id") == Some(user) {
         let name = person
            .get("global_name")
            .and_then(|name| name.text())
            .filter(|name| !name.is_empty())
            .or_else(|| person.get("username").and_then(|name| name.text()));
         if let Some(name) = name {
            return name;
         }
      }
   }
   format!("User {user}")
}

/// Fetches audit entries for `guild`, older than `before` when loading more.
async fn fetch(guild: u64, before: Option<u64>, hide_names: bool) -> Result<Vec<Entry>, String> {
   let options = Options::load();
   let mut path = format!("/guilds/{guild}/audit-logs?limit={}", logic::page_size(options.per_page));
   if let Some(before) = before {
      path.push_str(&format!("&before={before}"));
   }
   let response = get(path).await.map_err(|err| err.name().to_owned())?;
   if response.status == 403 {
      return Err("Discord refused: you need the View Audit Log permission in this server".to_owned());
   }
   if response.status != 200 {
      return Err(format!("Discord said {}", response.status));
   }
   let json = Value::parse(&response.body).ok_or("Discord sent no audit log".to_owned())?;
   let users = json.get("users").map(|list| list.items()).unwrap_or_default();
   let mut out = Vec::new();
   for entry in json.get("audit_log_entries").map(|list| list.items()).unwrap_or_default() {
      let (Some(entry_id), Some(action), Some(actor)) = (
         id(&entry, "id"),
         entry.get("action_type").and_then(|kind| kind.unsigned()),
         id(&entry, "user_id"),
      ) else {
         continue;
      };
      let target = id(&entry, "target_id").unwrap_or(0);
      let reason = entry.get("reason").and_then(|reason| reason.text()).unwrap_or_default();
      let actor_name = user_name(&users, actor);
      let target_name = (target != 0).then(|| user_name(&users, target));
      let line = logic::entry_line(action, &actor_name, target_name.as_deref(), &reason, hide_names);
      let haystack = logic::haystack(&line, actor, target);
      out.push(Entry { id: entry_id, line, haystack });
   }
   out.sort_by_key(|entry| std::cmp::Reverse(entry.id));
   Ok(out)
}

/// Rebuilds the page list from the entries matching its search box.
fn fill(state: &mut State) {
   let Some(page) = &mut state.page else {
      return;
   };
   for old in page.rows.drain(..) {
      page.list.remove(&old);
   }
   page.shown = page
      .entries
      .iter()
      .enumerate()
      .filter(|(_, entry)| logic::matches(&entry.haystack, &page.query))
      .map(|(index, _)| index)
      .collect();
   let total = page.entries.len();
   let shown = page.shown.len();
   let _ = page.count.update(&text_of(
      if page.query.trim().is_empty() {
         format!("{total} entries loaded")
      } else {
         format!("{shown} of {total} loaded entries match")
      },
      TextStyle::Muted,
   ));
   for index in &page.shown {
      if let Ok(node) = Node::create(PAGE, &text_of(page.entries[*index].line.clone(), TextStyle::Body)) {
         page.list.insert(&node, None);
         page.rows.push(node);
      }
   }
}

/// Opens the audit log page for one server, after a first fetch succeeds.
async fn open(guild: u64) {
   let options = Options::load();
   let entries = match fetch(guild, None, options.hide_names).await {
      Ok(entries) => entries,
      Err(err) => {
         toast(&format!("Audit Log Channel: {err}"));
         return;
      },
   };
   let built = (|| -> Result<(Node, Node, Mounted), UiError> {
      let root = Node::create(PAGE, &Component::Column(stack(Space::Md, Align::Stretch)))?;
      root.insert(
         &Node::create(SEARCH, &Component::Input(Input {
            initial:     String::new(),
            placeholder: "Search who did what to whom".to_owned(),
            style:       InputStyle::Search,
            multiline:   false,
         }))?,
         None,
      );
      let count = Node::create(PAGE, &text_of(String::new(), TextStyle::Muted))?;
      root.insert(&count, None);
      let list = Node::create(PAGE, &Component::Scroll(Scroll { max_height: None, columns: 1 }))?;
      root.insert(&list, None);
      root.insert(
         &Node::create(MORE, &Component::Button(Button {
            label:    "Load older entries".to_owned(),
            icon:     None,
            style:    ButtonStyle::Secondary,
            active:   false,
            disabled: false,
         }))?,
         None,
      );
      let page = open_page("Audit Log", &root)?;
      Ok((count, list, page))
   })();
   let (count, list, page) = match built {
      Ok(built) => built,
      Err(err) => {
         toast(&format!("Audit Log Channel: could not open the page ({})", err.name()));
         return;
      },
   };
   STATE.with_borrow_mut(|state| {
      state.page = Some(Page {
         _page:   page,
         guild,
         list,
         count,
         rows:    Vec::new(),
         shown:   Vec::new(),
         entries,
         query:   String::new(),
      });
      fill(state);
   });
}

struct AuditLogChannel;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [discord_read],
   description: "Opens a server's audit log as a page from the server menu",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for AuditLogChannel {
   async fn init() -> Result<(), String> {
      let options = Options::load();
      let row = MenuAction {
         row:         Choice { label: options.label.clone(), icon: None, danger: false },
         priority:    0,
         conditional: false,
         children:    Vec::new(),
      };
      let placed = match add_menu_action(ROW, MenuTarget::Guild, &row) {
         Ok(placed) => Some(placed),
         Err(err) => {
            toast(&format!("Audit Log Channel: no server menu row here ({})", err.name()));
            None
         },
      };
      STATE.with_borrow_mut(|state| state.row = placed);
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      if matches!(key, OptionsKey::Label) {
         let row = MenuAction {
            row:         Choice { label: options.label.clone(), icon: None, danger: false },
            priority:    0,
            conditional: false,
            children:    Vec::new(),
         };
         if let Ok(placed) = add_menu_action(ROW, MenuTarget::Guild, &row) {
            STATE.with_borrow_mut(|state| state.row = Some(placed));
         }
      }
   }

   async fn ui_event(tag: u32, event: UiEvent, _place: Place) {
      match (tag, event) {
         (SEARCH, UiEvent::Input(query) | UiEvent::Submit(query)) => {
            STATE.with_borrow_mut(|state| {
               if let Some(page) = &mut state.page {
                  page.query = query;
               }
               fill(state);
            });
         },
         (PAGE, UiEvent::Dismissed) => STATE.with_borrow_mut(|state| state.page = None),
         (MORE, UiEvent::Press) => {
            let (guild, before, hide) = STATE.with_borrow(|state| {
               state.page.as_ref().map_or((0, None, false), |page| {
                  (page.guild, page.entries.last().map(|entry| entry.id), Options::load().hide_names)
               })
            });
            if guild == 0 {
               return;
            }
            match fetch(guild, before, hide).await {
               Ok(more) if more.is_empty() => toast("Audit Log Channel: no older entries"),
               Ok(more) => STATE.with_borrow_mut(|state| {
                  if let Some(page) = &mut state.page {
                     for entry in more {
                        if !page.entries.iter().any(|kept| kept.id == entry.id) {
                           page.entries.push(entry);
                        }
                     }
                     page.entries.sort_by_key(|entry| std::cmp::Reverse(entry.id));
                  }
                  fill(state);
               }),
               Err(err) => toast(&format!("Audit Log Channel: {err}")),
            }
         },
         _ => {},
      }
   }

   async fn menu_action(_tag: u32, _child: Option<u32>, _target: MenuTarget, id: u64) {
      open(id).await;
   }
}
