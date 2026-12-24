//! Mutual Group DMs: a profile tab listing the group DMs you share with someone.
//!
//! Desktop has no profile tabs, so Sunbird shows the tab as a row on a message's menu that opens
//! the list for the message's author as a page.

mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler::Event;
use sunbird::plugin::{
   host::current_user,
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
      Mounted,
      Node,
      ProfileTab,
      Scroll,
      Space,
      Stack,
      Text,
      TextStyle,
      add_profile_tab,
      copy,
      open_url,
      toast,
   },
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "title",
      title = "Tab name",
      description = "The name of the tab, and of the message menu row on desktop",
      default = "Mutual Groups"
   )]
   title: String,
   #[setting(
      key = "showEmpty",
      title = "Say when there are none",
      description = "Show the page even when you share no groups",
      default = true
   )]
   empty: bool,
}

const TAB: u32 = 1;
const STATIC: u32 = 2;
/// Row buttons: two tags per group from here, open then copy link.
const ROWS: u32 = 1000;

/// Group DMs (type 3, under server 0) whose members include ?1, newest first. The third column
/// is the other members' names joined by the unit separator.
const GROUPS: &str = "SELECT ltrim(substr(c.k, 22), '0'), json_extract(CAST(c.v AS TEXT), '$.name'),
   (SELECT group_concat(COALESCE(json_extract(CAST(u.v AS TEXT), '$.global_name'),
      json_extract(CAST(u.v AS TEXT), '$.username')), char(31))
      FROM json_each(CAST(c.v AS TEXT), '$.recipient_ids') r
      LEFT JOIN users u ON u.k = printf('%020d', r.value)),
   json_array_length(CAST(c.v AS TEXT), '$.recipient_ids')
   FROM channels c
   WHERE c.k >= '00000000000000000000:' AND c.k < '00000000000000000000;'
   AND json_extract(CAST(c.v AS TEXT), '$.type') = 3
   AND EXISTS (SELECT 1 FROM json_each(CAST(c.v AS TEXT), '$.recipient_ids') r WHERE r.value = ?1)
   ORDER BY CAST(json_extract(CAST(c.v AS TEXT), '$.last_message_id') AS INTEGER) DESC";

#[derive(Default)]
struct State {
   tab:    Option<ProfileTab>,
   shown:  Option<Mounted>,
   /// Channel ids of the rows on the open page.
   groups: Vec<String>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn add_tab(title: &str) -> Result<(), String> {
   STATE.with_borrow_mut(|state| state.tab = None);
   let title = if title.trim().is_empty() { "Mutual Groups" } else { title.trim() };
   let tab = add_profile_tab(TAB, title, 0).map_err(|err| format!("{err:?}"))?;
   STATE.with_borrow_mut(|state| state.tab = Some(tab));
   Ok(())
}

fn text(cell: Option<&Cell>) -> Option<String> {
   match cell {
      Some(Cell::Text(text)) => Some(text.clone()),
      Some(Cell::Blob(bytes)) => String::from_utf8(bytes.clone()).ok(),
      Some(Cell::Integer(n)) => Some(n.to_string()),
      _ => None,
   }
}

fn node(tag: u32, component: &Component) -> Result<Node, String> {
   Node::create(tag, component).map_err(|err| format!("{err:?}"))
}

fn stack(gap: Space, align: Align) -> Stack {
   Stack {
      gap,
      align,
      wrap: false,
   }
}

fn label(value: String, style: TextStyle) -> Result<Node, String> {
   node(STATIC, &Component::Text(Text {
      value,
      style,
      color: None,
   }))
}

fn button(tag: u32, label: &str) -> Result<Node, String> {
   node(tag, &Component::Button(Button {
      label:    label.to_owned(),
      icon:     None,
      style:    ButtonStyle::Secondary,
      active:   false,
      disabled: false,
   }))
}

async fn show(user: u64) -> Result<(), String> {
   let options = Options::load();
   let rows = sql(GROUPS.to_owned(), vec![user.to_string()]).await?.rows;
   let groups: Vec<(String, String, usize)> = rows
      .iter()
      .filter_map(|row| {
         let id = text(row.first())?;
         let members: Vec<String> = text(row.get(2))
            .map(|names| names.split('\u{1f}').map(str::to_owned).collect())
            .unwrap_or_default();
         let name = logic::group_name(text(row.get(1)).as_deref(), &members);
         let count = match row.get(3) {
            Some(Cell::Integer(n)) => usize::try_from(*n).unwrap_or(0),
            _ => members.len(),
         };
         Some((id, name, count))
      })
      .collect();
   if groups.is_empty() && !options.empty {
      toast(&logic::heading(0));
      return Ok(());
   }
   let root = node(STATIC, &Component::Column(stack(Space::Md, Align::Stretch)))?;
   root.insert(&label(logic::heading(groups.len()), TextStyle::Heading)?, None);
   let list = node(STATIC, &Component::Scroll(Scroll {
      max_height: None,
      columns:    1,
   }))?;
   let mut tag = ROWS;
   for (_, name, count) in &groups {
      let row = node(STATIC, &Component::Row(stack(Space::Sm, Align::Center)))?;
      let info = node(STATIC, &Component::Column(stack(Space::None, Align::Start)))?;
      info.insert(&label(name.clone(), TextStyle::Body)?, None);
      info.insert(&label(logic::members_line(*count), TextStyle::Muted)?, None);
      row.insert(&info, None);
      row.insert(&button(tag, "Open")?, None);
      row.insert(&button(tag + 1, "Copy link")?, None);
      list.insert(&row, None);
      tag += 2;
   }
   root.insert(&list, None);
   let mounted = STATE
      .with_borrow(|state| state.tab.as_ref().map(|tab| tab.show(user, &root)))
      .ok_or("the tab is not registered")?
      .map_err(|err| format!("{err:?}"))?;
   STATE.with_borrow_mut(|state| {
      state.shown = Some(mounted);
      state.groups = groups.into_iter().map(|(id, ..)| id).collect();
   });
   Ok(())
}

fn link(channel: &str) -> String {
   format!("https://discord.com/channels/@me/{channel}")
}

struct MutualGroupDms;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway],
   description: "Shows the group DMs you share with someone, from their profile or a message's menu",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for MutualGroupDms {
   async fn init() -> Result<(), String> {
      add_tab(&Options::load().title)
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      if matches!(key, OptionsKey::Title)
         && let Err(err) = add_tab(&settings.title)
      {
         toast(&format!("Mutual Group DMs: {err}"));
      }
   }

   async fn ui_event(tag: u32, event: Event, _place: Place) {
      if tag == TAB {
         if let Event::Opened(user) = event {
            if current_user() == Some(user) {
               toast("That is you");
               return;
            }
            if let Err(err) = show(user).await {
               toast(&format!("Could not list mutual groups: {err}"));
            }
         }
         return;
      }
      if tag < ROWS || !matches!(event, Event::Press) {
         return;
      }
      let index = ((tag - ROWS) / 2) as usize;
      let Some(channel) = STATE.with_borrow(|state| state.groups.get(index).cloned()) else {
         return;
      };
      if (tag - ROWS) % 2 == 0 {
         if let Err(err) = open_url(&link(&channel)) {
            toast(&format!("Could not open the link ({err:?})"));
         }
      } else {
         copy(&link(&channel));
         toast("Copied the group's link");
      }
   }
}
