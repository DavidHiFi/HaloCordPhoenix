//! Draft Navigator (Equicord's DraftNavigator): a chat bar button opens every
//! unsent draft, with a search over channel names, servers and draft text, a
//! preview of each draft and a Jump button. Drafts come from the client's own
//! `drafts` cache table; channel, server and people names from its `channels`,
//! `guilds` and `users` tables. The dialog reads a fresh snapshot each time it
//! opens. `/drafts` opens it too, standing in for the original's toolbox entry.

mod logic;

use std::{
   cell::RefCell,
   collections::{
      HashMap,
      HashSet,
   },
};

use exports::sunbird::plugin::ui_handler::Event;
use logic::{
   Draft,
   Entry,
};
use sunbird::plugin::{
   commands::{
      Argument,
      Command,
      Outcome,
      declare,
   },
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
   types::{
      Icon,
      Place,
   },
   ui::{
      Align,
      Button,
      ButtonStyle,
      Component,
      Dialog,
      DialogSize,
      Input,
      InputStyle,
      Mounted,
      Node,
      Scroll,
      Space,
      Stack,
      Text,
      TextStyle,
      UiError,
      mount,
      navigate,
      open_dialog,
      toast,
   },
};
use sunbird_sdk::Slot;

const OPEN: u32 = 1;
const ROOT: u32 = 2;
const SEARCH: u32 = 3;
const CLOSE: u32 = 4;
const PREVIOUS: u32 = 5;
const NEXT: u32 = 6;
/// Jump buttons are `JUMP + index` into the full list, so filtering cannot
/// retarget a press.
const JUMP: u32 = 100;
const PREVIEW: usize = 500;

#[derive(Default)]
struct State {
   button:  Option<Mounted>,
   command: Option<Command>,
   dialog:  Option<Mounted>,
   panel:   Option<Panel>,
}

struct Panel {
   account:     Option<u64>,
   body:        Node,
   count:       Node,
   list:        Option<Node>,
   entries:     Vec<Entry>,
   fields:      Vec<[String; 4]>,
   shown:       Vec<usize>,
   query:       String,
   page:        usize,
   has_next:    bool,
   match_count: usize,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

fn stack(gap: Space, align: Align) -> Stack {
   Stack {
      gap,
      align,
      wrap: false,
   }
}

fn text(value: String, style: TextStyle) -> Result<Node, UiError> {
   Node::create(
      ROOT,
      &Component::Text(Text {
         value,
         style,
         color: None,
      }),
   )
}

fn button(tag: u32, label: &str, style: ButtonStyle, disabled: bool) -> Result<Node, UiError> {
   Node::create(
      tag,
      &Component::Button(Button {
         label: label.to_owned(),
         icon: None,
         style,
         active: false,
         disabled,
      }),
   )
}

fn cell_text(cell: Option<&Cell>) -> Option<&str> {
   match cell? {
      Cell::Text(text) => Some(text),
      Cell::Blob(bytes) => std::str::from_utf8(bytes).ok(),
      _ => None,
   }
}

fn snowflake(value: &Value) -> Option<u64> {
   value.unsigned().filter(|&id| id != 0)
}

/// The keys are formatted snowflakes, so the JSON argument needs no escaping.
async fn cache_values(query: &str, keys: impl Iterator<Item = String>) -> Vec<(String, Value)> {
   let keys: HashSet<_> = keys.collect();
   if keys.is_empty() {
      return Vec::new();
   }
   let keys = keys
      .into_iter()
      .map(|key| format!("\"{key}\""))
      .collect::<Vec<_>>()
      .join(",");
   let Ok(rows) = sql(query.to_owned(), vec![format!("[{keys}]")]).await else {
      return Vec::new();
   };
   rows
      .rows
      .iter()
      .filter_map(|row| {
         Some((
            cell_text(row.first())?.to_owned(),
            Value::parse(cell_text(row.get(1))?)?,
         ))
      })
      .collect()
}

fn name(json: &Value, field: &str) -> Option<String> {
   json.get(field)?.text().filter(|name| !name.is_empty())
}

struct Channel {
   guild:      u64,
   name:       Option<String>,
   parent:     Option<u64>,
   recipients: Vec<u64>,
   group:      bool,
}

impl Channel {
   fn read(guild: u64, json: &Value) -> Self {
      let kind = json.get("type").and_then(|kind| kind.integer());
      let guild = if matches!(kind, Some(1 | 3)) {
         0
      } else {
         guild
      };
      let recipient_ids = |key| {
         json
            .get(key)
            .into_iter()
            .flat_map(|items| items.items())
            .filter_map(|item| {
               snowflake(&item).or_else(|| item.get("id").as_ref().and_then(snowflake))
            })
            .collect::<Vec<_>>()
      };
      let mut recipients = Vec::new();
      if guild == 0 {
         recipients = recipient_ids("recipient_ids");
         if recipients.is_empty() {
            recipients = recipient_ids("recipients");
         }
         let mut seen = HashSet::new();
         recipients.retain(|id| seen.insert(*id));
      }
      Self {
         guild,
         name: name(json, "name"),
         parent: json.get("parent_id").as_ref().and_then(snowflake),
         recipients,
         group: kind == Some(3),
      }
   }
}

/// One draft row as `logic::draft` reads it: a JSON object, a JSON string or
/// plain text.
fn parse(key: &str, raw: &str) -> Option<Draft> {
   let Some(json) = Value::parse(raw) else {
      return logic::draft(key, Some(raw), &[]);
   };
   match json.kind() {
      Kind::Text => logic::draft(key, json.text().as_deref(), &[]),
      Kind::Number | Kind::Boolean => logic::draft(key, Some(raw), &[]),
      Kind::Object => {
         let fields: Vec<_> = json
            .entries()
            .into_iter()
            .filter_map(|(name, value)| {
               let field = match name.as_str() {
                  "draft" | "content" | "text" | "message" => value.text()?,
                  "channel_id" | "channelId" | "type" | "draft_type" | "draftType"
                  | "timestamp" | "updated_at" | "updatedAt" | "last_updated" => {
                     value.text().unwrap_or_else(|| value.to_text())
                  },
                  _ => return None,
               };
               Some((name, field))
            })
            .collect();
         logic::draft(key, None, &fields)
      },
      Kind::Array | Kind::Null => None,
   }
}

/// The name and place a draft's channel is shown under, as the original words
/// them.
fn describe(
   draft: Draft,
   channel: Option<&Channel>,
   guilds: &HashMap<u64, String>,
   parents: &HashMap<(u64, u64), String>,
   people: &HashMap<u64, String>,
) -> Entry {
   let Some(channel) = channel else {
      let (name, location) = logic::unknown(draft.channel);
      return Entry {
         draft,
         guild: None,
         name,
         location,
         known: false,
      };
   };
   if channel.guild == 0 {
      let name = if let Some(name) = &channel.name {
         name.clone()
      } else if channel.recipients.is_empty() {
         "Direct message".to_owned()
      } else {
         channel
            .recipients
            .iter()
            .map(|id| people.get(id).cloned().unwrap_or_else(|| id.to_string()))
            .collect::<Vec<_>>()
            .join(", ")
      };
      let location = if channel.group {
         "Group message"
      } else {
         "Direct message"
      };
      return Entry {
         draft,
         guild: None,
         name,
         location: location.to_owned(),
         known: true,
      };
   }
   let guild = channel.guild;
   let server = guilds.get(&guild).map_or("Server", String::as_str);
   let category = channel
      .parent
      .and_then(|id| parents.get(&(guild, id)))
      .map(String::as_str);
   let name = match &channel.name {
      Some(name) => format!("#{name}"),
      None => format!("#{}", draft.channel),
   };
   Entry {
      draft,
      guild: Some(guild),
      name,
      location: logic::place(server, category),
      known: true,
   }
}

async fn load(account: u64) -> Result<Vec<Entry>, String> {
   // Bind the cache owner's ID too, in case Discord switches accounts while the
   // query starts.
   let rows = sql(
      "SELECT k, CAST(v AS TEXT) FROM drafts WHERE EXISTS (SELECT 1 FROM meta WHERE k = 'me' AND \
       CAST(json_extract(CAST(v AS TEXT), '$.id') AS TEXT) = ?)"
         .to_owned(),
      vec![account.to_string()],
   )
   .await?;
   let drafts: Vec<_> = rows
      .rows
      .iter()
      .filter_map(|row| parse(cell_text(row.first())?, cell_text(row.get(1))?))
      .collect();

   // Channel IDs are globally unique. Scan the channel keys once, then use
   // exact keys for parent, guild and user lookups.
   let channels: HashMap<_, _> = cache_values(
      "SELECT k, CAST(v AS TEXT) FROM channels WHERE substr(k, 22) IN (SELECT value FROM \
       json_each(?))",
      drafts.iter().map(|draft| format!("{:020}", draft.channel)),
   )
   .await
   .into_iter()
   .filter_map(|(key, json)| {
      let (guild, channel) = logic::channel_key(&key)?;
      (json.kind() == Kind::Object).then(|| (channel, Channel::read(guild, &json)))
   })
   .collect();
   let servers = channels.values().filter(|channel| channel.guild != 0);
   let guilds = cache_values(
      "SELECT k, CAST(v AS TEXT) FROM guilds WHERE k IN (SELECT value FROM json_each(?))",
      servers
         .clone()
         .map(|channel| format!("{:020}", channel.guild)),
   )
   .await
   .into_iter()
   .filter_map(|(key, json)| {
      let name = name(&json, "name").or_else(|| name(&json.get("properties")?, "name"))?;
      Some((key.parse().ok()?, name))
   })
   .collect();
   let parents = cache_values(
      "SELECT k, CAST(v AS TEXT) FROM channels WHERE k IN (SELECT value FROM json_each(?))",
      servers.filter_map(|channel| Some(format!("{:020}:{:020}", channel.guild, channel.parent?))),
   )
   .await
   .into_iter()
   .filter_map(|(key, json)| Some((logic::channel_key(&key)?, name(&json, "name")?)))
   .collect();
   let people = cache_values(
      "SELECT k, CAST(v AS TEXT) FROM users WHERE k IN (SELECT value FROM json_each(?))",
      channels
         .values()
         .filter(|channel| channel.name.is_none())
         .flat_map(|channel| channel.recipients.iter().map(|id| format!("{id:020}"))),
   )
   .await
   .into_iter()
   .filter_map(|(key, json)| {
      Some((
         key.parse().ok()?,
         name(&json, "global_name").or_else(|| name(&json, "username"))?,
      ))
   })
   .collect();
   let mut list = Vec::with_capacity(drafts.len());
   for draft in drafts {
      let channel = channels.get(&draft.channel);
      list.push(describe(draft, channel, &guilds, &parents, &people));
   }
   logic::sort(&mut list);
   let mut seen = HashSet::new();
   list.retain(|entry| seen.insert(entry.draft.channel));
   Ok(list)
}

impl Panel {
   fn fill(&mut self, query: &str, requested: usize) -> Result<(), UiError> {
      let matches = logic::matching_indices(&self.fields, query);
      let (page, shown, has_next) = logic::page(&matches, requested);
      let searching = !query.trim().is_empty();
      let was_searching = !self.query.trim().is_empty();
      let changed = self.list.is_none()
         || shown != self.shown
         || page != self.page
         || has_next != self.has_next;
      // Build before removing the old list, so an error leaves its buttons and
      // mapping intact.
      let next = if changed {
         Some(self.rows(shown, page, has_next)?)
      } else {
         None
      };
      if matches.len() != self.match_count || searching != was_searching {
         self.count.update(&Component::Text(Text {
            value: logic::count(matches.len(), self.entries.len(), searching),
            style: TextStyle::Muted,
            color: None,
         }))?;
      }
      if let Some(next) = next {
         if let Some(old) = self.list.take() {
            self.body.remove(&old);
         }
         self.body.insert(&next, None);
         self.list = Some(next);
         self.shown = shown.to_vec();
      }
      self.match_count = matches.len();
      self.query.clear();
      self.query.push_str(query);
      self.page = page;
      self.has_next = has_next;
      Ok(())
   }

   fn rows(&self, shown: &[usize], page: usize, has_next: bool) -> Result<Node, UiError> {
      if shown.is_empty() {
         let empty = if self.entries.is_empty() {
            "No unsent drafts."
         } else {
            "No matching drafts."
         };
         return text(empty.to_owned(), TextStyle::Muted);
      }
      let scroll = Node::create(
         ROOT,
         &Component::Scroll(Scroll {
            max_height: Some(520),
            columns:    1,
         }),
      )?;
      for &index in shown {
         let entry = &self.entries[index];
         let row = Node::create(ROOT, &Component::Row(stack(Space::Sm, Align::Center)))?;
         let words = Node::create(ROOT, &Component::Column(stack(Space::Xs, Align::Stretch)))?;
         words.insert(&text(entry.name.clone(), TextStyle::Label)?, None);
         words.insert(&text(entry.location.clone(), TextStyle::Muted)?, None);
         words.insert(
            &text(logic::preview(&entry.draft.text, PREVIEW), TextStyle::Body)?,
            None,
         );
         row.insert(&words, None);
         row.insert(
            &button(
               JUMP + index as u32,
               "Jump",
               ButtonStyle::Secondary,
               !entry.known,
            )?,
            None,
         );
         scroll.insert(&row, None);
         scroll.insert(&Node::create(ROOT, &Component::Divider)?, None);
      }
      if page == 0 && !has_next {
         return Ok(scroll);
      }
      let rows = Node::create(ROOT, &Component::Column(stack(Space::Sm, Align::Stretch)))?;
      rows.insert(&scroll, None);
      let navigation = Node::create(ROOT, &Component::Row(stack(Space::Sm, Align::End)))?;
      navigation.insert(
         &button(PREVIOUS, "Previous", ButtonStyle::Secondary, page == 0)?,
         None,
      );
      navigation.insert(
         &button(NEXT, "Next", ButtonStyle::Secondary, !has_next)?,
         None,
      );
      rows.insert(&navigation, None);
      Ok(rows)
   }
}

async fn show() {
   let account = current_user();
   if STATE.with_borrow(|state| {
      state
         .panel
         .as_ref()
         .is_some_and(|panel| panel.account == account)
   }) {
      return;
   }
   close();
   let loaded = match account {
      Some(account) => load(account).await,
      None => Ok(Vec::new()),
   };
   if current_user() != account {
      return;
   }
   let entries = match loaded {
      Ok(all) => all,
      Err(err) => {
         write(
            Level::Warn,
            &format!("Draft Navigator: could not read drafts ({err})"),
         );
         toast("Draft Navigator: could not read your drafts");
         return;
      },
   };
   let opened = (|| {
      let root = Node::create(ROOT, &Component::Column(stack(Space::Sm, Align::Stretch)))?;
      root.insert(
         &Node::create(
            SEARCH,
            &Component::Input(Input {
               initial:     String::new(),
               placeholder: "Search channels, servers, or draft text".to_owned(),
               style:       InputStyle::Search,
               multiline:   false,
            }),
         )?,
         None,
      );
      let body = Node::create(ROOT, &Component::Column(stack(Space::Sm, Align::Stretch)))?;
      let count = text(
         logic::count(entries.len(), entries.len(), false),
         TextStyle::Muted,
      )?;
      body.insert(&count, None);
      root.insert(&body, None);
      let footer = Node::create(ROOT, &Component::Row(stack(Space::Sm, Align::End)))?;
      footer.insert(&button(CLOSE, "Close", ButtonStyle::Primary, false)?, None);
      let fields = entries.iter().map(logic::search_fields).collect();
      let mut panel = Panel {
         account,
         body,
         count,
         list: None,
         match_count: entries.len(),
         entries,
         fields,
         shown: Vec::new(),
         query: String::new(),
         page: 0,
         has_next: false,
      };
      panel.fill("", 0)?;
      let dialog = open_dialog(
         &Dialog {
            title:    "Draft Navigator".to_owned(),
            subtitle: None,
            size:     DialogSize::Medium,
         },
         &root,
         Some(&footer),
      )?;
      Ok::<_, UiError>((panel, dialog))
   })();
   match opened {
      Ok((panel, dialog)) => {
         STATE.with_borrow_mut(|state| {
            state.panel = Some(panel);
            state.dialog = Some(dialog);
         })
      },
      Err(err) => toast(&format!("Draft Navigator: could not open ({})", err.name())),
   }
}

fn close() {
   STATE.with_borrow_mut(|state| {
      state.dialog = None;
      state.panel = None;
   });
}

fn chat_button() -> Result<Mounted, UiError> {
   let node = Node::create(
      OPEN,
      &Component::Button(Button {
         label:    "Draft Navigator".to_owned(),
         icon:     Some(Icon::Mana("Pencil".to_owned())),
         style:    ButtonStyle::Ghost,
         active:   false,
         disabled: false,
      }),
   )?;
   mount(Slot::ComposerActions.name(), &node)
}

struct DraftNavigator;

#[sunbird_sdk::plugin(
   platform: "desktop",
   grants: [gateway],
   enabled: false,
   description: "Search unsent drafts, preview their text, and jump to the channel.",
   version: "0.1.1",
   author: "HaloCord (from Equicord's DraftNavigator by rot)",
)]
impl Plugin for DraftNavigator {
   async fn init() -> Result<(), String> {
      let button = chat_button().map_err(|err| format!("chat bar button: {}", err.name()))?;
      let command = declare(0, "drafts", "Open Draft Navigator", None, &[])
         .map_err(|err| format!("/drafts: {err:?}"))?;
      STATE.with_borrow_mut(|state| {
         state.button = Some(button);
         state.command = Some(command);
      });
      Ok(())
   }

   async fn command_with(_tag: u32, _arguments: Vec<Argument>, _place: Place) -> Outcome {
      show().await;
      Outcome::None
   }

   async fn ui_event(tag: u32, event: Event, _place: Place) {
      if matches!((tag, &event), (OPEN, Event::Press)) {
         show().await;
         return;
      }
      let account = current_user();
      if STATE.with_borrow(|state| {
         state
            .panel
            .as_ref()
            .is_some_and(|panel| panel.account != account)
      }) {
         close();
         return;
      }
      match (tag, event) {
         (SEARCH, Event::Input(query)) => {
            if let Some(Err(err)) = STATE
               .with_borrow_mut(|state| state.panel.as_mut().map(|panel| panel.fill(&query, 0)))
            {
               write(
                  Level::Warn,
                  &format!("Draft Navigator: search failed ({})", err.name()),
               );
            }
         },
         (PREVIOUS | NEXT, Event::Press) => {
            if let Some(Err(err)) = STATE.with_borrow_mut(|state| {
               let panel = state.panel.as_mut()?;
               let page = if tag == NEXT {
                  panel.page + 1
               } else {
                  panel.page.saturating_sub(1)
               };
               Some(panel.fill(&panel.query.clone(), page))
            }) {
               write(
                  Level::Warn,
                  &format!("Draft Navigator: could not change page ({})", err.name()),
               );
            }
         },
         (ROOT, Event::Dismissed) | (CLOSE, Event::Press) => close(),
         (at, Event::Press) if at >= JUMP => {
            let target = STATE.with_borrow(|state| {
               let panel = state.panel.as_ref()?;
               logic::jump_target(
                  &panel.entries,
                  &panel.shown,
                  (at - JUMP) as usize,
                  panel.account,
                  account,
               )
            });
            let Some((guild, channel)) = target else {
               return;
            };
            if navigate(guild, channel, None).is_ok() {
               close();
            } else {
               toast("Draft Navigator: could not open that channel");
            }
         },
         _ => {},
      }
   }
}
