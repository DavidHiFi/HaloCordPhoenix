mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler::Event;
use logic::Member;
use sunbird::plugin::{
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
      Dialog,
      DialogSize,
      Image,
      Input,
      InputStyle,
      MenuAction,
      MenuTarget,
      Mounted,
      Node,
      Scroll,
      Select,
      SelectEntry,
      Space,
      Stack,
      Text,
      TextStyle,
      Toggle,
      UiError,
      add_menu_action,
      copy,
      open_dialog,
      toast,
   },
};

#[derive(Clone, Copy, sunbird_sdk::Choice)]
enum Click {
   #[choice(value = "mention", label = "Copy a mention")]
   Mention,
   #[choice(value = "id", label = "Copy their ID")]
   Id,
   #[choice(value = "name", label = "Copy their name")]
   Name,
   #[choice(value = "nothing", label = "Do nothing")]
   Nothing,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "label",
      title = "Menu row label",
      description = "The text of the row on a server's right-click menu",
      default = "Mutual Server Members"
   )]
   label:   String,
   #[setting(
      key = "showBots",
      title = "Show bots",
      description = "Whether bots are listed when the window opens. The switch in the window changes it for that look",
      default = false
   )]
   bots:    bool,
   #[setting(
      key = "avatars",
      title = "Show pictures",
      description = "Show each person's profile picture beside their name",
      default = true
   )]
   avatars: bool,
   #[setting(
      key = "avatarSize",
      title = "Picture size",
      description = "How big the profile pictures are, in pixels",
      default = 24.0
   )]
   size:    f64,
   #[setting(
      key = "height",
      title = "List height",
      description = "The tallest the list grows before it scrolls, in pixels",
      default = 420.0
   )]
   height:  f64,
   #[setting(
      key = "maxShown",
      title = "Most names shown",
      description = "The list stops after this many names to stay quick. Search to find the rest",
      default = 500.0
   )]
   cap:     f64,
   #[setting(
      key = "onClick",
      title = "Clicking a name",
      description = "What clicking someone's name does",
      default = Click::Mention
   )]
   click:   Click,
}

impl Options {
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped to a small positive range")]
   fn cap(&self) -> usize {
      self.cap.clamp(10.0, 5000.0) as usize
   }
}

const MENU: u32 = 0;
const ROOT: u32 = 1;
const CLOSE: u32 = 2;
const PICK: u32 = 3;
const SEARCH: u32 = 4;
const BOTS: u32 = 5;
const COPY: u32 = 6;
/// Name buttons are tagged from here, one per shown member in list order.
const PERSON: u32 = 1000;

#[derive(Default)]
struct State {
   row:     Option<Action>,
   #[expect(dead_code, reason = "held so the window stays open")]
   dialog:  Option<Mounted>,
   first:   u64,
   picked:  bool,
   /// Everyone in both servers, sorted.
   members: Vec<Member>,
   /// What the list shows now, in order, for name clicks.
   shown:   Vec<Member>,
   search:  String,
   bots:    bool,
   summary: Option<Node>,
   list:    Option<Node>,
   rows:    Vec<Node>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn add_row(label: String) -> Result<(), String> {
   STATE.with_borrow_mut(|state| state.row = None);
   let row = MenuAction {
      row:         Choice {
         label,
         icon: None,
         danger: false,
      },
      priority:    0,
      conditional: false,
      children:    Vec::new(),
   };
   let action =
      add_menu_action(MENU, MenuTarget::Guild, &row).map_err(|err| format!("menu row: {}", err.name()))?;
   STATE.with_borrow_mut(|state| state.row = Some(action));
   Ok(())
}

fn cell_text(cell: Cell) -> Option<String> {
   match cell {
      Cell::Text(text) => Some(text),
      Cell::Blob(bytes) => String::from_utf8(bytes).ok(),
      Cell::Integer(number) => Some(number.to_string()),
      Cell::Real(_) | Cell::Null => None,
   }
}

fn cell_true(cell: &Cell) -> bool {
   match cell {
      Cell::Integer(number) => *number != 0,
      Cell::Text(text) => text == "true" || text == "1",
      _ => false,
   }
}

/// Every server the client knows, by name.
async fn guilds() -> Vec<(u64, String)> {
   let query = "SELECT k, COALESCE(json_extract(CAST(v AS TEXT), '$.name'), \
                json_extract(CAST(v AS TEXT), '$.properties.name')) FROM guilds";
   let Ok(rows) = sql(query.to_owned(), Vec::new()).await else {
      return Vec::new();
   };
   let mut found: Vec<(u64, String)> = rows
      .rows
      .into_iter()
      .filter_map(|row| {
         let mut cells = row.into_iter();
         let id = logic::key_id(&cell_text(cells.next()?)?)?;
         let name = cells.next().and_then(cell_text).unwrap_or_else(|| id.to_string());
         Some((id, name))
      })
      .collect();
   found.sort_by_key(|(_, name)| name.to_lowercase());
   found
}

/// Everyone cached as a member of both servers. Member keys are `guild:user`, each 20 digits.
async fn mutual(first: u64, second: u64) -> Result<Vec<Member>, String> {
   let query = "SELECT substr(a.k, 22), \
                json_extract(CAST(a.v AS TEXT), '$.user.global_name'), \
                json_extract(CAST(a.v AS TEXT), '$.user.username'), \
                json_extract(CAST(a.v AS TEXT), '$.user.bot'), \
                json_extract(CAST(a.v AS TEXT), '$.user.avatar') \
                FROM members a WHERE a.k LIKE ? \
                AND EXISTS (SELECT 1 FROM members b WHERE b.k = ? || substr(a.k, 22))";
   let rows = sql(query.to_owned(), vec![format!("{first:020}:%"), format!("{second:020}:")]).await?;
   let mut members: Vec<Member> = rows
      .rows
      .into_iter()
      .filter_map(|row| {
         let mut cells = row.into_iter();
         let id = logic::key_id(&cell_text(cells.next()?)?)?;
         let global = cells.next().and_then(cell_text);
         let username = cells.next().and_then(cell_text);
         let bot = cells.next().is_some_and(|cell| cell_true(&cell));
         let avatar = cells.next().and_then(cell_text);
         Some(Member {
            id,
            name: logic::name(id, global.as_deref(), username.as_deref()),
            bot,
            avatar,
         })
      })
      .collect();
   logic::sort(&mut members);
   Ok(members)
}

fn stack(gap: Space, align: Align) -> Stack {
   Stack {
      gap,
      align,
      wrap: false,
   }
}

fn text(value: String, style: TextStyle) -> Component {
   Component::Text(Text {
      value,
      style,
      color: None,
   })
}

fn button(label: &str, style: ButtonStyle) -> Component {
   Component::Button(Button {
      label: label.to_owned(),
      icon: None,
      style,
      active: false,
      disabled: false,
   })
}

fn person_row(at: usize, member: &Member, options: &Options) -> Result<Node, UiError> {
   let row = Node::create(ROOT, &Component::Row(stack(Space::Sm, Align::Center)))?;
   if options.avatars {
      #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped to a small positive range")]
      let size = options.size.clamp(16.0, 128.0) as u32;
      let image = Component::Image(Image {
         url:    logic::avatar_url(member.id, member.avatar.as_deref(), size * 2),
         width:  size,
         height: size,
      });
      // A refused picture leaves the name on its own.
      if let Ok(picture) = Node::create(ROOT, &image) {
         row.insert(&picture, None);
      }
   }
   let label = if member.bot { format!("{} (bot)", member.name) } else { member.name.clone() };
   let name = if matches!(options.click, Click::Nothing) {
      Node::create(ROOT, &text(label, TextStyle::Body))?
   } else {
      #[expect(clippy::cast_possible_truncation, reason = "rows are capped at 5000")]
      let tag = PERSON + at as u32;
      Node::create(tag, &button(&label, ButtonStyle::Ghost))?
   };
   row.insert(&name, None);
   Ok(row)
}

/// Redraws the summary and the list from the members, the search and the bots switch.
fn refresh() {
   let options = Options::load();
   let cap = options.cap();
   STATE.with_borrow_mut(|state| {
      let Some(list) = state.list.as_ref() else {
         return;
      };
      for row in state.rows.drain(..) {
         list.remove(&row);
      }
      let matching: Vec<Member> = logic::filter(&state.members, &state.search, state.bots).into_iter().cloned().collect();
      let line = if !state.picked {
         "Pick the server to compare with.".to_owned()
      } else {
         logic::summary(state.members.len(), matching.len(), cap)
      };
      if let Some(summary) = state.summary.as_ref() {
         let _ = summary.update(&text(line, TextStyle::Muted));
      }
      state.shown = matching.into_iter().take(cap).collect();
      for (at, member) in state.shown.iter().enumerate() {
         if let Ok(row) = person_row(at, member, &options) {
            list.insert(&row, None);
            state.rows.push(row);
         }
      }
   });
}

fn build(first: u64, others: &[(u64, String)], options: &Options) -> Result<(Node, Node, Node, Node), UiError> {
   let root = Node::create(ROOT, &Component::Column(stack(Space::Sm, Align::Stretch)))?;
   let entries = others
      .iter()
      .filter(|(id, _)| *id != first)
      .map(|(id, name)| SelectEntry {
         value: id.to_string(),
         label: name.clone(),
      })
      .collect();
   root.insert(&Node::create(ROOT, &text("Compare with".to_owned(), TextStyle::Label))?, None);
   root.insert(&Node::create_select(PICK, &Select {
      entries,
      selected: None,
   })?, None);
   let controls = Node::create(ROOT, &Component::Row(stack(Space::Sm, Align::Center)))?;
   controls.insert(
      &Node::create(SEARCH, &Component::Input(Input {
         initial:     String::new(),
         placeholder: "Search names or IDs".to_owned(),
         style:       InputStyle::Search,
         multiline:   false,
      }))?,
      None,
   );
   controls.insert(
      &Node::create(BOTS, &Component::Toggle(Toggle {
         label: "Show bots".to_owned(),
         on:    options.bots,
      }))?,
      None,
   );
   root.insert(&controls, None);
   let summary = Node::create(ROOT, &text("Pick the server to compare with.".to_owned(), TextStyle::Muted))?;
   root.insert(&summary, None);
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped to a small positive range")]
   let height = options.height.clamp(120.0, 2000.0) as u32;
   let list = Node::create(ROOT, &Component::Scroll(Scroll {
      max_height: Some(height),
      columns:    1,
   }))?;
   root.insert(&list, None);
   let footer = Node::create(ROOT, &Component::Row(stack(Space::Sm, Align::End)))?;
   footer.insert(&Node::create(COPY, &button("Copy list", ButtonStyle::Secondary))?, None);
   footer.insert(&Node::create(CLOSE, &button("Close", ButtonStyle::Primary))?, None);
   Ok((root, footer, summary, list))
}

fn close() {
   STATE.with_borrow_mut(|state| *state = State {
      row: state.row.take(),
      ..State::default()
   });
}

struct MutualServerMembers;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway],
   description: "Adds Mutual Server Members to a server's right-click menu: pick a second server and see who is in both",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for MutualServerMembers {
   async fn init() -> Result<(), String> {
      add_row(Options::load().label)
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      match key {
         OptionsKey::Label => {
            let _ = add_row(settings.label);
         },
         _ => refresh(),
      }
   }

   async fn menu_action(_tag: u32, _child: Option<u32>, _target: MenuTarget, id: u64) {
      let all = guilds().await;
      let name = all.iter().find(|(guild, _)| *guild == id).map(|(_, name)| name.clone());
      if all.iter().all(|(guild, _)| *guild == id) {
         toast("Mutual members: no other server to compare with");
         return;
      }
      let options = Options::load();
      let opened = build(id, &all, &options).and_then(|(root, footer, summary, list)| {
         let dialog = open_dialog(
            &Dialog {
               title:    "Mutual Server Members".to_owned(),
               subtitle: name,
               size:     DialogSize::Medium,
            },
            &root,
            Some(&footer),
         )?;
         Ok((dialog, summary, list))
      });
      match opened {
         Ok((dialog, summary, list)) => STATE.with_borrow_mut(|state| {
            *state = State {
               row: state.row.take(),
               dialog: Some(dialog),
               first: id,
               bots: options.bots,
               summary: Some(summary),
               list: Some(list),
               ..State::default()
            };
         }),
         Err(err) => toast(&format!("Mutual members: could not open the window ({})", err.name())),
      }
   }

   async fn ui_event(tag: u32, event: Event, _place: Place) {
      match (tag, event) {
         (ROOT, Event::Dismissed) | (CLOSE, Event::Press) => close(),
         (PICK, Event::Input(value)) => {
            let Ok(second) = value.parse::<u64>() else {
               return;
            };
            let first = STATE.with_borrow(|state| state.first);
            match mutual(first, second).await {
               Ok(members) => {
                  STATE.with_borrow_mut(|state| {
                     state.members = members;
                     state.picked = true;
                  });
                  refresh();
               },
               Err(err) => toast(&format!("Mutual members: could not read the member lists ({err})")),
            }
         },
         (SEARCH, Event::Input(value) | Event::Submit(value)) => {
            STATE.with_borrow_mut(|state| state.search = value);
            refresh();
         },
         (BOTS, Event::Toggled(on)) => {
            STATE.with_borrow_mut(|state| state.bots = on);
            refresh();
         },
         (COPY, Event::Press) => {
            let all = STATE.with_borrow(|state| {
               logic::list(&logic::filter(&state.members, &state.search, state.bots))
            });
            if all.is_empty() {
               toast("Nothing to copy yet");
            } else {
               copy(&all);
               toast("Copied the list");
            }
         },
         (at, Event::Press) if at >= PERSON => {
            let Some(member) = STATE.with_borrow(|state| state.shown.get((at - PERSON) as usize).cloned())
            else {
               return;
            };
            let what = match Options::load().click {
               Click::Mention => format!("<@{}>", member.id),
               Click::Id => member.id.to_string(),
               Click::Name => member.name,
               Click::Nothing => return,
            };
            copy(&what);
            toast("Copied");
         },
         _ => {},
      }
   }
}
