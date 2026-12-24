//! Implicit Relationships: a page of people you talk to without being friends.
//!
//! Discord ranks who you talk to most (its "affinities"). Vencord showed the ones who are not
//! friends as an Implicit tab on the Friends page. Plugins cannot add that tab, so `/implicit`
//! opens the same list as a page, with people you have DMs with added when the setting allows.

mod logic;

use std::{
   cell::RefCell,
   collections::HashSet,
};

use exports::sunbird::plugin::ui_handler::Event;
use logic::Implicit;
use sunbird::plugin::{
   commands::{
      Command,
      CommandShape,
      Invocation,
      Outcome,
      declare_command,
   },
   discord::get,
   json::{
      Kind,
      Value,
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
      Mounted,
      Node,
      Scroll,
      Space,
      Stack,
      Text,
      TextStyle,
      copy,
      insert_composer,
      open_page,
      toast,
   },
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "sortByAffinity",
      title = "Sort by closeness",
      description = "Put the people you talk to most at the top",
      default = true
   )]
   by_affinity: bool,
   #[setting(
      key = "includeDMs",
      title = "Add people from your DMs",
      description = "Also list people you have a DM with who are not friends",
      default = true
   )]
   dms:         bool,
   #[setting(
      key = "maxPeople",
      title = "Most people shown",
      description = "How many rows the page shows at most",
      default = 100.0
   )]
   limit:       f64,
   #[setting(
      key = "addSpace",
      title = "Space after a mention",
      description = "Type a space after a mention from the page",
      default = true
   )]
   space:       bool,
   #[setting(
      key = "commandName",
      title = "Command name",
      description = "What you type after the slash. Lowercase letters, digits, - and _",
      default = "implicit"
   )]
   name:        String,
}

const COMMAND: u32 = 1;
const PAGE: u32 = 2;
const STATIC: u32 = 3;
/// Row buttons: two tags per person from here, mention then copy.
const ROWS: u32 = 1000;

/// Discord's affinity lists, newest first.
const AFFINITY_PATHS: [&str; 2] = ["/users/@me/affinities/v2/users", "/users/@me/affinities/users"];

struct Page {
   _mounted: Mounted,
   ids:      Vec<String>,
}

#[derive(Default)]
struct State {
   command: Option<Command>,
   page:    Option<Page>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn declare() -> Result<(), String> {
   let name = logic::command_name(&Options::load().name).unwrap_or_else(|| "implicit".to_owned());
   STATE.with_borrow_mut(|state| state.command = None);
   let command = declare_command(
      COMMAND,
      &name,
      "Lists people you talk to who are not your friends",
      None,
      &CommandShape::Options(Vec::new()),
   )
   .map_err(|err| format!("/{name}: {err:?}"))?;
   STATE.with_borrow_mut(|state| state.command = Some(command));
   Ok(())
}

fn text(cell: Option<&Cell>) -> Option<String> {
   match cell {
      Some(Cell::Text(text)) => Some(text.clone()),
      Some(Cell::Integer(n)) => Some(n.to_string()),
      _ => None,
   }
}

fn id_of(value: &Value) -> Option<String> {
   if value.kind() == Kind::Text {
      return value.text();
   }
   value.unsigned().map(|id| id.to_string())
}

/// Discord's affinity list, closest first. Empty when neither endpoint answers.
async fn affinities() -> Vec<Implicit> {
   for path in AFFINITY_PATHS {
      let Ok(response) = get(path.to_owned()).await else {
         continue;
      };
      if !(200..300).contains(&response.status) {
         continue;
      }
      let Some(list) = Value::parse(&response.body).and_then(|body| body.get("user_affinities"))
      else {
         continue;
      };
      return list
         .items()
         .iter()
         .filter_map(|row| {
            let id = row
               .get("other_user_id")
               .or_else(|| row.get("user_id"))
               .and_then(|id| id_of(&id))?;
            let rank = row.get("communication_rank").and_then(|rank| rank.unsigned());
            Some(Implicit { id, rank })
         })
         .collect();
   }
   Vec::new()
}

async fn ids(query: &str) -> Vec<String> {
   sql(query.to_owned(), Vec::new())
      .await
      .map(|rows| rows.rows.iter().filter_map(|row| text(row.first())).collect())
      .unwrap_or_default()
}

/// Labels for `people`, from the user cache.
async fn labels(people: &[Implicit]) -> Vec<String> {
   let list = format!(
      "[{}]",
      people.iter().map(|p| format!("\"{}\"", p.id)).collect::<Vec<_>>().join(",")
   );
   let query = "SELECT ltrim(k, '0'), json_extract(CAST(v AS TEXT), '$.username'), \
                json_extract(CAST(v AS TEXT), '$.global_name') FROM users \
                WHERE k IN (SELECT printf('%020d', value) FROM json_each(?1))";
   let rows = sql(query.to_owned(), vec![list]).await.map(|rows| rows.rows).unwrap_or_default();
   people
      .iter()
      .map(|person| {
         let row = rows.iter().find(|row| text(row.first()).as_deref() == Some(&person.id));
         let username = row.and_then(|row| text(row.get(1)));
         let global = row.and_then(|row| text(row.get(2)));
         logic::label(username.as_deref(), global.as_deref(), &person.id)
      })
      .collect()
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

fn label_node(value: String, style: TextStyle) -> Result<Node, String> {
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

async fn show() -> Result<(), String> {
   let options = Options::load();
   let related: HashSet<String> =
      ids("SELECT ltrim(k, '0') FROM relationships").await.into_iter().collect();
   let dms = if options.dms {
      ids("SELECT r.value FROM channels c, \
           json_each(json_extract(CAST(c.v AS TEXT), '$.recipient_ids')) r \
           WHERE json_extract(CAST(c.v AS TEXT), '$.type') = 1 \
           ORDER BY CAST(json_extract(CAST(c.v AS TEXT), '$.last_message_id') AS INTEGER) DESC")
      .await
   } else {
      Vec::new()
   };
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
   let limit = options.limit.clamp(1.0, 500.0) as usize;
   let people = logic::merge(affinities().await, dms, &related, options.by_affinity, limit);
   let names = labels(&people).await;

   let root = node(PAGE, &Component::Column(stack(Space::Md, Align::Stretch)))?;
   let heading = if people.is_empty() {
      "Nobody here yet. Discord lists people once you talk to them for a while.".to_owned()
   } else {
      format!("{} people you talk to who are not friends", people.len())
   };
   root.insert(&label_node(heading, TextStyle::Heading)?, None);
   let list = node(STATIC, &Component::Scroll(Scroll {
      max_height: None,
      columns:    1,
   }))?;
   let mut tag = ROWS;
   for (person, name) in people.iter().zip(names) {
      let row = node(STATIC, &Component::Row(stack(Space::Sm, Align::Center)))?;
      let info = node(STATIC, &Component::Column(stack(Space::None, Align::Start)))?;
      info.insert(&label_node(name, TextStyle::Body)?, None);
      let detail = match person.rank {
         Some(rank) => format!("Closeness rank {}", rank + 1),
         None => "From your DMs".to_owned(),
      };
      info.insert(&label_node(detail, TextStyle::Muted)?, None);
      row.insert(&info, None);
      row.insert(&button(tag, "Mention")?, None);
      row.insert(&button(tag + 1, "Copy ID")?, None);
      list.insert(&row, None);
      tag += 2;
   }
   root.insert(&list, None);
   let mounted = open_page("Implicit friends", &root).map_err(|err| format!("{err:?}"))?;
   STATE.with_borrow_mut(|state| {
      state.page = Some(Page {
         _mounted: mounted,
         ids:      people.into_iter().map(|person| person.id).collect(),
      });
   });
   Ok(())
}

struct ImplicitRelationships;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway, discord_read],
   description: "A /implicit page of people you talk to who are not your friends",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for ImplicitRelationships {
   async fn init() -> Result<(), String> {
      declare()
   }

   async fn setting_changed(key: OptionsKey, _settings: Options) {
      if matches!(key, OptionsKey::Name)
         && let Err(err) = declare()
      {
         toast(&format!("Implicit Relationships: {err}"));
      }
   }

   async fn invoked(_tag: u32, _invocation: Invocation, _place: Place) -> Outcome {
      match show().await {
         Ok(()) => Outcome::None,
         Err(err) => Outcome::Reply(format!("Could not open the list: {err}")),
      }
   }

   async fn ui_event(tag: u32, event: Event, _place: Place) {
      if tag == PAGE && matches!(event, Event::Dismissed) {
         STATE.with_borrow_mut(|state| state.page = None);
         return;
      }
      if tag < ROWS || !matches!(event, Event::Press) {
         return;
      }
      let index = ((tag - ROWS) / 2) as usize;
      let Some(id) = STATE.with_borrow(|state| state.page.as_ref()?.ids.get(index).cloned()) else {
         return;
      };
      if (tag - ROWS) % 2 == 0 {
         let space = if Options::load().space { " " } else { "" };
         match insert_composer(&format!("<@{id}>{space}")) {
            Ok(()) => toast("Typed the mention in the message box"),
            Err(err) => toast(&format!("Could not type the mention ({err:?})")),
         }
      } else {
         copy(&id);
         toast("Copied the user ID");
      }
   }
}
