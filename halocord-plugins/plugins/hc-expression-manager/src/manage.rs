//! Editing and deleting the emojis and stickers of servers you manage.

use std::{
   cell::{
      Cell as Flag,
      RefCell,
   },
   collections::HashMap,
};

use crate::{
   logic,
   sunbird::plugin::{
      discord_write::{
         Write,
         WriteMethod,
         send,
      },
      gateway::{
         Filter,
         Subscription,
         subscribe,
      },
      host::{
         current_user,
         defer,
         sleep,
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
      ui::{
         Align,
         Button,
         ButtonStyle,
         Choice,
         Component,
         Dialog,
         DialogSize,
         Input,
         InputStyle,
         Mounted,
         Node,
         Space,
         Stack,
         Text,
         TextStyle,
         UiError,
         choose,
         open_dialog,
         toast,
      },
   },
};

pub const ROOT: u32 = 20;
pub const NAME: u32 = 21;
pub const DESCRIPTION: u32 = 22;
pub const TAGS: u32 = 23;
pub const SAVE: u32 = 24;
pub const CANCEL: u32 = 25;
/// The deferred tag that reads the lists again.
pub const REFRESH: u32 = 30;
const CHANGED: u32 = 31;

/// Servers where you own the place or a role of yours manages expressions.
const MANAGED: &str = "SELECT DISTINCT g.k FROM guilds g JOIN members m ON m.k = g.k || ':' || ?1 JOIN json_each(CAST(g.v AS TEXT), '$.roles') r WHERE (CAST(json_extract(r.value, '$.permissions') AS INTEGER) & 1073741832) != 0 AND (CAST(json_extract(r.value, '$.id') AS INTEGER) = CAST(g.k AS INTEGER) OR EXISTS (SELECT 1 FROM json_each(CAST(m.v AS TEXT), '$.roles') o WHERE CAST(o.value AS TEXT) = CAST(json_extract(r.value, '$.id') AS TEXT))) UNION SELECT k FROM guilds WHERE CAST(json_extract(CAST(v AS TEXT), '$.properties.owner_id') AS INTEGER) = CAST(?1 AS INTEGER)";

/// An emoji or sticker in a server you manage.
#[derive(Clone, PartialEq, Eq)]
pub struct Owned {
   pub id:      u64,
   pub guild:   u64,
   pub name:    String,
   /// A sticker's description and related emoji.
   pub sticker: Option<(String, String)>,
}

impl Owned {
   const fn kind(&self) -> &'static str {
      if self.sticker.is_some() { "Sticker" } else { "Emoji" }
   }

   fn path(&self) -> String {
      let list = if self.sticker.is_some() { "stickers" } else { "emojis" };
      format!("/guilds/{}/{list}/{}", self.guild, self.id)
   }
}

struct Editing {
   item:    Owned,
   #[expect(dead_code, reason = "dropping it closes the dialog")]
   dialog:  Mounted,
   name:    String,
   sticker: (String, String),
}

thread_local! {
   static OWNED: RefCell<HashMap<u64, Owned>> = RefCell::new(HashMap::new());
   static EDITING: RefCell<Option<Editing>> = const { RefCell::new(None) };
   static WATCH: RefCell<Vec<Subscription>> = const { RefCell::new(Vec::new()) };
   static QUEUED: Flag<bool> = const { Flag::new(false) };
}

pub fn watch(on: bool) {
   WATCH.take();
   if !on {
      OWNED.take();
      return;
   }
   let events = ["GUILD_EMOJIS_UPDATE", "GUILD_STICKERS_UPDATE", "GUILD_ROLE_UPDATE"];
   let listen = |event: &&str| {
      subscribe(CHANGED, event, Filter { channel: None, guild: None, author: None })
         .inspect_err(|err| write(Level::Warn, &format!("hc-expression-manager: {event}: {}", err.name())))
         .ok()
   };
   WATCH.set(events.iter().filter_map(listen).collect());
   queue(4000);
}

/// Reads the lists again in `wait` milliseconds, once for everything that changes meanwhile.
pub fn queue(wait: u32) {
   if !QUEUED.replace(true) {
      defer(REFRESH, wait.into());
   }
}

fn text(cell: Option<&Cell>) -> Option<String> {
   match cell? {
      Cell::Text(text) => Some(text.clone()),
      Cell::Integer(number) => Some(number.to_string()),
      _ => None,
   }
}

fn number(cell: Option<&Cell>) -> Option<u64> {
   text(cell)?.parse().ok()
}

async fn rows(query: &str, args: Vec<String>) -> Vec<Vec<Cell>> {
   sql(query.to_owned(), args)
      .await
      .inspect_err(|err| write(Level::Warn, &format!("hc-expression-manager: store: {err}")))
      .map(|found| found.rows)
      .unwrap_or_default()
}

pub async fn refresh(wait: u64) {
   sleep(u32::try_from(wait).unwrap_or(0)).await;
   QUEUED.set(false);
   let Some(me) = current_user() else { return };
   let managed: Vec<String> =
      rows(MANAGED, vec![format!("{me:020}")]).await.iter().filter_map(|row| text(row.first())).collect();
   let mut owned = HashMap::new();
   for guilds in managed.chunks(200) {
      let marks = vec!["?"; guilds.len()].join(",");
      let emojis = format!(
         "SELECT json_extract(e.value, '$.id'), g.k, json_extract(e.value, '$.name') FROM guild_emojis g, json_each(CAST(g.v AS TEXT)) e WHERE g.k IN ({marks})"
      );
      let stickers = format!(
         "SELECT json_extract(e.value, '$.id'), g.k, json_extract(e.value, '$.name'), COALESCE(json_extract(e.value, '$.description'), ''), COALESCE(json_extract(e.value, '$.tags'), '') FROM guild_stickers g, json_each(CAST(g.v AS TEXT)) e WHERE g.k IN ({marks})"
      );
      for query in [emojis, stickers] {
         for row in rows(&query, guilds.to_vec()).await {
            let (Some(id), Some(guild), Some(name)) =
               (number(row.first()), number(row.get(1)), text(row.get(2)))
            else {
               continue;
            };
            let sticker = text(row.get(3)).map(|description| (description, text(row.get(4)).unwrap_or_default()));
            owned.insert(id, Owned { id, guild, name, sticker });
         }
      }
   }
   OWNED.set(owned);
}

pub fn find(id: u64) -> Option<Owned> {
   OWNED.with_borrow(|owned| owned.get(&id).cloned())
}

/// Which of `found` to work on, asking when there is more than one.
pub async fn pick(found: Vec<Owned>, title: &str) -> Option<Owned> {
   if found.len() < 2 {
      return found.into_iter().next();
   }
   let rows = found.iter().map(|item| Choice { label: item.name.clone(), icon: None, danger: false }).collect();
   let at = choose(Some(title.to_owned()), None, rows).await?;
   found.into_iter().nth(at as usize)
}

pub async fn delete(item: Owned) {
   let kind = item.kind();
   let asked = choose(
      Some(format!("Delete {}", item.name)),
      Some(format!("Are you sure you want to delete this {}?", kind.to_lowercase())),
      vec![Choice { label: "Delete".to_owned(), icon: None, danger: true }],
   )
   .await;
   if asked != Some(0) {
      return;
   }
   if call(WriteMethod::Delete, &item, None).await {
      OWNED.with_borrow_mut(|owned| owned.remove(&item.id));
      toast(&format!("{kind} deleted successfully."));
   } else {
      toast(&format!("Failed to delete {kind}"));
   }
}

async fn call(method: WriteMethod, item: &Owned, body: Option<String>) -> bool {
   match send(Write { method, path: item.path(), body }).await {
      Ok(reply) if reply.status < 300 => true,
      Ok(reply) => {
         let said = Value::parse(&reply.body).and_then(|json| json.get("message")?.text()).unwrap_or_default();
         write(Level::Warn, &format!("hc-expression-manager: status {}: {said}", reply.status));
         false
      },
      Err(err) => {
         write(Level::Warn, &format!("hc-expression-manager: {}", err.name()));
         false
      },
   }
}

fn label(value: &str) -> Result<Node, UiError> {
   Node::create(ROOT, &Component::Text(Text {
      value: value.to_owned(),
      style: TextStyle::Label,
      color: None,
   }))
}

fn field(tag: u32, value: &str, placeholder: &str) -> Result<Node, UiError> {
   Node::create(tag, &Component::Input(Input {
      initial:     value.to_owned(),
      placeholder: placeholder.to_owned(),
      style:       InputStyle::Plain,
      multiline:   false,
   }))
}

fn button(tag: u32, label: &str, style: ButtonStyle) -> Result<Node, UiError> {
   Node::create(tag, &Component::Button(Button {
      label: label.to_owned(),
      icon: None,
      style,
      active: false,
      disabled: false,
   }))
}

fn build(item: &Owned) -> Result<Mounted, UiError> {
   let stack = |align| Stack { gap: Space::Sm, align, wrap: false };
   let root = Node::create(ROOT, &Component::Column(stack(Align::Stretch)))?;
   root.insert(&label("Name")?, None);
   root.insert(&field(NAME, &item.name, "Name")?, None);
   if let Some((description, tags)) = &item.sticker {
      root.insert(&label("Description")?, None);
      root.insert(&field(DESCRIPTION, description, "What the sticker shows")?, None);
      root.insert(&label("Related Emoji")?, None);
      root.insert(&field(TAGS, tags, "An emoji or its name")?, None);
   }
   let footer = Node::create(ROOT, &Component::Row(stack(Align::End)))?;
   footer.insert(&button(CANCEL, "Cancel", ButtonStyle::Secondary)?, None);
   footer.insert(&button(SAVE, "Save", ButtonStyle::Primary)?, None);
   let dialog = Dialog {
      title:    format!("Edit {}", item.kind()),
      subtitle: Some(item.name.clone()),
      size:     DialogSize::Small,
   };
   open_dialog(&dialog, &root, Some(&footer))
}

pub fn edit(item: Owned) {
   match build(&item) {
      Ok(dialog) => EDITING.set(Some(Editing {
         name: item.name.clone(),
         sticker: item.sticker.clone().unwrap_or_default(),
         dialog,
         item,
      })),
      Err(err) => toast(&format!("Couldn't open the editor ({})", err.name())),
   }
}

pub fn typed(tag: u32, text: String) {
   EDITING.with_borrow_mut(|editing| {
      let Some(editing) = editing else { return };
      match tag {
         NAME => editing.name = text,
         DESCRIPTION => editing.sticker.0 = text,
         TAGS => editing.sticker.1 = text,
         _ => {},
      }
   });
}

pub fn close() {
   EDITING.take();
}

pub async fn save() {
   let wanted = EDITING.with_borrow(|editing| {
      let editing = editing.as_ref()?;
      Some((editing.item.clone(), editing.name.trim().to_owned(), editing.sticker.clone()))
   });
   let Some((mut item, name, (description, tags))) = wanted else { return };
   let is_sticker = item.sticker.is_some();
   if !logic::name_fits(&name, is_sticker) {
      toast(if is_sticker {
         "Name must be between 2 and 30 characters"
      } else {
         "Name must be 2 to 32 letters, numbers or _"
      });
      return;
   }
   let body = logic::edit_body(&name, is_sticker.then_some((description.as_str(), tags.as_str())));
   if !call(WriteMethod::Patch, &item, Some(body)).await {
      toast(&format!("Failed to edit {}", item.kind()));
      return;
   }
   close();
   toast(&format!("{} saved.", item.kind()));
   item.name = name;
   if is_sticker {
      item.sticker = Some((description, tags));
   }
   OWNED.with_borrow_mut(|owned| owned.insert(item.id, item));
}
