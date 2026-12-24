//! In Role: who has a role, from `/inrole` or a message that mentions the role.
//!
//! The list comes from the members the client has cached, like Equicord's: in a big server where
//! you cannot see the member list, people who have not been loaded are missing.

mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler::Event;
use sunbird::plugin::{
   commands::{
      Command,
      CommandOption,
      CommandShape,
      Invocation,
      OptionKind,
      OptionValue,
      Outcome,
      declare_command,
   },
   entities::Message,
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
      MessageAction,
      Mounted,
      Node,
      Scroll,
      Space,
      Stack,
      Text,
      TextStyle,
      add_message_action,
      copy,
      current_place,
      insert_composer,
      open_page,
      toast,
   },
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "commandName",
      title = "Command name",
      description = "What you type after the slash. Lowercase letters, digits, - and _",
      default = "inrole"
   )]
   name:    String,
   #[setting(
      key = "messageRow",
      title = "Message menu row",
      description = "Add a row to the menu of messages that mention a role",
      default = true
   )]
   row:     bool,
   #[setting(
      key = "maxPeople",
      title = "Most people shown",
      description = "How many rows the page shows at most",
      default = 200.0
   )]
   limit:   f64,
   #[setting(
      key = "addSpace",
      title = "Space after a mention",
      description = "Type a space after a mention from the page",
      default = true
   )]
   space:   bool,
}

const COMMAND: u32 = 1;
const PAGE: u32 = 2;
const STATIC: u32 = 3;
const MESSAGE_ROW: u32 = 4;
/// Row buttons: two tags per person from here, mention then copy.
const ROWS: u32 = 1000;

/// Members of server ?1 holding role ?2 (the server's own id is @everyone), named from the cache.
/// Member keys are `guild:user`, both zero-padded to 20 digits.
const MEMBERS: &str = "SELECT ltrim(substr(m.k, 22), '0'),
   json_extract(CAST(m.v AS TEXT), '$.nick'),
   json_extract(CAST(u.v AS TEXT), '$.global_name'),
   json_extract(CAST(u.v AS TEXT), '$.username')
   FROM members m LEFT JOIN users u ON u.k = substr(m.k, 22)
   WHERE m.k >= printf('%020d:', ?1) AND m.k < printf('%020d;', ?1)
   AND (?2 = ?1 OR EXISTS (SELECT 1 FROM json_each(CAST(m.v AS TEXT), '$.roles') r
      WHERE r.value = ?2))";

const ROLE_NAME: &str = "SELECT json_extract(r.value, '$.name')
   FROM guilds g, json_each(CAST(g.v AS TEXT), '$.roles') r
   WHERE g.k = printf('%020d', ?1) AND json_extract(r.value, '$.id') = ?2";

struct Page {
   _mounted: Mounted,
   ids:      Vec<String>,
}

#[derive(Default)]
struct State {
   command: Option<Command>,
   row:     Option<Action>,
   page:    Option<Page>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn declare() -> Result<(), String> {
   let name = logic::command_name(&Options::load().name).unwrap_or_else(|| "inrole".to_owned());
   STATE.with_borrow_mut(|state| state.command = None);
   let shape = CommandShape::Options(vec![CommandOption {
      name: "role".to_owned(),
      description: "The role".to_owned(),
      kind: OptionKind::Role,
      required: true,
      ..Default::default()
   }]);
   let command = declare_command(COMMAND, &name, "Lists who has a role in this server", None, &shape)
      .map_err(|err| format!("/{name}: {err:?}"))?;
   STATE.with_borrow_mut(|state| state.command = Some(command));
   Ok(())
}

fn add_row(on: bool) -> Result<(), String> {
   STATE.with_borrow_mut(|state| state.row = None);
   if !on {
      return Ok(());
   }
   let row = MessageAction {
      row:         Choice {
         label:  "Members in Role".to_owned(),
         icon:   None,
         danger: false,
      },
      priority:    0,
      conditional: true,
      children:    Vec::new(),
   };
   let action =
      add_message_action(MESSAGE_ROW, &row).map_err(|err| format!("message row: {}", err.name()))?;
   STATE.with_borrow_mut(|state| state.row = Some(action));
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

/// Opens the page of members of `guild` who hold `role`.
async fn show(guild: u64, role: u64) -> Result<(), String> {
   let options = Options::load();
   let args = vec![guild.to_string(), role.to_string()];
   let role_name = if guild == role {
      Some("everyone".to_owned())
   } else {
      sql(ROLE_NAME.to_owned(), args.clone())
         .await
         .ok()
         .and_then(|rows| text(rows.rows.first()?.first()))
   }
   .unwrap_or_else(|| role.to_string());
   let rows = sql(MEMBERS.to_owned(), args).await?.rows;
   let mut people: Vec<(String, String)> = rows
      .iter()
      .filter_map(|row| {
         let id = text(row.first())?;
         let name = logic::label(
            text(row.get(1)).as_deref(),
            text(row.get(2)).as_deref(),
            text(row.get(3)).as_deref(),
            &id,
         );
         Some((id, name))
      })
      .collect();
   people.sort_by_key(|(_, name)| name.to_lowercase());
   let total = people.len();
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
   let limit = options.limit.clamp(1.0, 2000.0) as usize;
   people.truncate(limit);

   let root = node(PAGE, &Component::Column(stack(Space::Md, Align::Stretch)))?;
   let heading = match total {
      0 => format!("Nobody loaded has @{role_name}."),
      1 => format!("1 member has @{role_name}"),
      n if n > limit => format!("{n} members have @{role_name}, first {limit} shown"),
      n => format!("{n} members have @{role_name}"),
   };
   root.insert(&label_node(heading, TextStyle::Heading)?, None);
   root.insert(
      &label_node(
         "Only members this client has loaded are listed. In big servers, scroll the member \
          list to load more."
            .to_owned(),
         TextStyle::Muted,
      )?,
      None,
   );
   let list = node(STATIC, &Component::Scroll(Scroll {
      max_height: None,
      columns:    1,
   }))?;
   let mut tag = ROWS;
   for (_, name) in &people {
      let row = node(STATIC, &Component::Row(stack(Space::Sm, Align::Center)))?;
      row.insert(&label_node(name.clone(), TextStyle::Body)?, None);
      row.insert(&button(tag, "Mention")?, None);
      row.insert(&button(tag + 1, "Copy ID")?, None);
      list.insert(&row, None);
      tag += 2;
   }
   root.insert(&list, None);
   let mounted = open_page(&format!("In @{role_name}"), &root).map_err(|err| format!("{err:?}"))?;
   STATE.with_borrow_mut(|state| {
      state.page = Some(Page {
         _mounted: mounted,
         ids:      people.into_iter().map(|(id, _)| id).collect(),
      });
   });
   Ok(())
}

struct InRole;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway],
   description: "See who has a role, with /inrole or from a message that mentions the role",
   version: "0.3.1",
   author: "DavidHiFi",
)]
impl Plugin for InRole {
   async fn init() -> Result<(), String> {
      declare()?;
      add_row(Options::load().row)
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      let done = match key {
         OptionsKey::Name => declare(),
         OptionsKey::Row => add_row(settings.row),
         _ => Ok(()),
      };
      if let Err(err) = done {
         toast(&format!("In Role: {err}"));
      }
   }

   async fn invoked(_tag: u32, invocation: Invocation, place: Place) -> Outcome {
      let Some(guild) = place.guild else {
         return Outcome::Reply("Run this in a server.".to_owned());
      };
      let role = invocation.arguments.iter().find_map(|arg| match arg.value {
         OptionValue::Role(id) | OptionValue::Mentionable(id) => Some(id),
         _ => None,
      });
      let Some(role) = role else {
         return Outcome::Reply("Pick a role.".to_owned());
      };
      match show(guild, role).await {
         Ok(()) => Outcome::None,
         Err(err) => Outcome::Reply(format!("Could not open the list: {err}")),
      }
   }

   fn action_visible(_tag: u32, message: &Message) -> bool {
      let content = message.content().unwrap_or_default();
      message.guild().is_some() && !logic::role_mentions(&content).is_empty()
   }

   async fn message_action(_tag: u32, _child: Option<u32>, message: &Message) {
      let guild = message.guild().or_else(|| current_place().guild);
      let role = logic::role_mentions(&message.content().unwrap_or_default()).first().copied();
      let (Some(guild), Some(role)) = (guild, role) else {
         toast("This message does not mention a role");
         return;
      };
      if let Err(err) = show(guild, role).await {
         toast(&format!("Could not open the list: {err}"));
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
