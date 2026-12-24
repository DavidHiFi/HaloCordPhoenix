//! Leave many servers at once from any server's menu. Nothing leaves until the second question is
//! answered.

mod logic;

use std::cell::{
   Cell,
   RefCell,
};

use exports::sunbird::plugin::ui_handler::Event;
use logic::{
   Outcome,
   Server,
   plural,
};
use sunbird::plugin::{
   discord::get,
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   host::sleep,
   json::Value,
   log::{
      Level,
      write,
   },
   types::Place,
   ui::{
      Action,
      Align,
      Button,
      ButtonStyle,
      Checkbox,
      Choice,
      Component,
      Dialog,
      DialogSize,
      Input,
      InputStyle,
      MenuAction,
      MenuTarget,
      Mounted,
      Node,
      Panel,
      PanelButton,
      PanelProgress,
      Scroll,
      Space,
      Stack,
      Text,
      TextStyle,
      UiError,
      UserPanel,
      add_menu_action,
      add_user_panel,
      choose,
      open_dialog,
      toast,
   },
};

const ROOT: u32 = 0;
const OPEN: u32 = 1;
const SEARCH: u32 = 2;
const ALL: u32 = 3;
const REFRESH: u32 = 4;
const LEAVE: u32 = 5;
const CLOSE: u32 = 6;
const STOP: u32 = 7;
const SERVER: u32 = 100;
const TRIES: u32 = 6;

/// The pause between servers.
const DELAY_MS: u32 = 800;
/// How tall the list grows before it scrolls.
const HEIGHT: u32 = 420;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "safeMode",
      title = "Safe mode",
      description = "Do not show or select servers you own",
      default = true
   )]
   safe: bool,
}

#[derive(Default)]
struct State {
   servers: Vec<Server>,
   ticked:  Vec<bool>,
   shown:   Vec<usize>,
   query:   String,
   dialog:  Option<Mounted>,
   list:    Option<Node>,
   rows:    Vec<Node>,
   all:     Option<Node>,
   summary: Option<Node>,
   leave:   Option<Node>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
   static ROW: RefCell<Option<Action>> = const { RefCell::new(None) };
   static BUSY: Cell<bool> = const { Cell::new(false) };
   static STOPPED: Cell<bool> = const { Cell::new(false) };
}

fn stack(gap: Space, align: Align) -> Stack {
   Stack {
      gap,
      align,
      wrap: false,
   }
}

fn button(label: &str, style: ButtonStyle, disabled: bool) -> Component {
   Component::Button(Button {
      label: label.to_owned(),
      icon: None,
      style,
      active: false,
      disabled,
   })
}

fn leave_button(ticked: usize) -> Component {
   let label = format!("Leave {}", plural(ticked, "server"));
   button(&label, ButtonStyle::Danger, ticked == 0)
}

async fn load() -> Result<Vec<Server>, String> {
   let reply = get("/users/@me/guilds".to_owned()).await.map_err(|err| err.name().to_owned())?;
   if reply.status != 200 {
      return Err(format!("HTTP {}", reply.status));
   }
   let body = Value::parse(&reply.body).ok_or("unreadable reply")?;
   let safe = Options::load().safe;
   let mut servers: Vec<Server> = body
      .items()
      .into_iter()
      .filter_map(|row| {
         let owner = row.get("owner").and_then(|owner| owner.boolean()).unwrap_or(false);
         if safe && owner {
            return None;
         }
         Some(Server {
            id: row.get("id")?.unsigned()?,
            name: row.get("name")?.text()?,
            owner,
         })
      })
      .collect();
   logic::sort(&mut servers);
   Ok(servers)
}

/// Fills the list with the servers the search shows, dropping the old rows.
fn fill(state: &mut State) {
   let Some(list) = &state.list else {
      return;
   };
   for row in state.rows.drain(..) {
      list.remove(&row);
   }
   state.shown = logic::shown(&state.servers, &state.query);
   for &at in &state.shown {
      #[expect(clippy::cast_possible_truncation, reason = "Discord allows 200 servers")]
      let tag = SERVER + at as u32;
      let made = Node::create_checkbox(tag, &Checkbox {
         label:   state.servers[at].label(),
         checked: state.ticked[at],
      });
      if let Ok(row) = made {
         list.insert(&row, None);
         state.rows.push(row);
      }
   }
   counts(state);
}

/// Redraws the line over the list, the select-all box and the Leave button.
fn counts(state: &State) {
   let ticked = state.ticked.iter().filter(|&&on| on).count();
   if let Some(summary) = &state.summary {
      let _ = summary.update(&Component::Text(Text {
         value: logic::summary(ticked, Options::load().safe),
         style: TextStyle::Muted,
         color: None,
      }));
   }
   if let Some(all) = &state.all {
      let _ = all.update_checkbox(&Checkbox {
         label:   "All".to_owned(),
         checked: logic::all_ticked(&state.shown, &state.ticked),
      });
   }
   if let Some(leave) = &state.leave {
      let _ = leave.update(&leave_button(ticked));
   }
}

fn build(state: &mut State) -> Result<(), UiError> {
   let root = Node::create(ROOT, &Component::Column(stack(Space::Sm, Align::Stretch)))?;
   root.insert(
      &Node::create(SEARCH, &Component::Input(Input {
         initial:     state.query.clone(),
         placeholder: "Search servers".to_owned(),
         style:       InputStyle::Search,
         multiline:   false,
      }))?,
      None,
   );
   let top = Node::create(ROOT, &Component::Row(stack(Space::Md, Align::Center)))?;
   let all = Node::create_checkbox(ALL, &Checkbox {
      label:   "All".to_owned(),
      checked: false,
   })?;
   top.insert(&all, None);
   let summary = Node::create(ROOT, &Component::Text(Text {
      value: String::new(),
      style: TextStyle::Muted,
      color: None,
   }))?;
   top.insert(&summary, None);
   root.insert(&top, None);
   let list = Node::create(ROOT, &Component::Scroll(Scroll {
      max_height: Some(HEIGHT),
      columns:    1,
   }))?;
   root.insert(&list, None);

   let footer = Node::create(ROOT, &Component::Row(stack(Space::Sm, Align::End)))?;
   footer.insert(&Node::create(REFRESH, &button("Refresh", ButtonStyle::Secondary, false))?, None);
   footer.insert(&Node::create(CLOSE, &button("Close", ButtonStyle::Secondary, false))?, None);
   let leave = Node::create(LEAVE, &leave_button(0))?;
   footer.insert(&leave, None);

   let dialog = open_dialog(
      &Dialog {
         title:    "Leave All Servers".to_owned(),
         subtitle: Some("Untick the servers to keep, then press Leave".to_owned()),
         size:     DialogSize::Medium,
      },
      &root,
      Some(&footer),
   )?;
   state.dialog = Some(dialog);
   state.list = Some(list);
   state.all = Some(all);
   state.summary = Some(summary);
   state.leave = Some(leave);
   state.rows.clear();
   fill(state);
   Ok(())
}

fn close() {
   STATE.set(State::default());
}

async fn open() {
   if BUSY.get() {
      toast("Still leaving servers. Use Stop on the panel first");
      return;
   }
   let servers = match load().await {
      Ok(servers) => servers,
      Err(err) => {
         toast(&format!("Leave all servers: could not load your servers ({err})"));
         return;
      },
   };
   STATE.with_borrow_mut(|state| {
      *state = State {
         ticked: vec![true; servers.len()],
         servers,
         ..State::default()
      };
      if let Err(err) = build(state) {
         toast(&format!("Leave all servers: could not open the list ({})", err.name()));
         *state = State::default();
      }
   });
}

async fn refresh() {
   let servers = match load().await {
      Ok(servers) => servers,
      Err(err) => {
         toast(&format!("Leave all servers: could not reload ({err})"));
         return;
      },
   };
   STATE.with_borrow_mut(|state| {
      state.ticked = vec![true; servers.len()];
      state.servers = servers;
      fill(state);
   });
}

fn panel(done: usize, total: usize) -> Panel {
   #[expect(clippy::cast_precision_loss, reason = "Discord allows 200 servers")]
   let value = if total == 0 { 0.0 } else { done as f32 / total as f32 };
   Panel {
      image:    None,
      title:    "Leaving servers".to_owned(),
      subtitle: format!("{done} of {total}"),
      progress: Some(PanelProgress {
         value,
         start: done.to_string(),
         end: total.to_string(),
      }),
      buttons:  vec![PanelButton {
         tag:    STOP,
         label:  "Stop".to_owned(),
         icon:   None,
         active: false,
      }],
   }
}

fn retry_after(body: &str) -> Option<f64> {
   Value::parse(body)?.get("retry_after")?.number()
}

async fn leave(id: u64) -> Outcome {
   for _ in 0..TRIES {
      let reply = send(Write {
         method: WriteMethod::Delete,
         path:   format!("/users/@me/guilds/{id}"),
         body:   Some(r#"{"lurking":false}"#.to_owned()),
      })
      .await;
      let outcome = match reply {
         Ok(reply) => logic::outcome(reply.status, retry_after(&reply.body)),
         Err(err) => {
            write(Level::Warn, &format!("hc-leave-all-servers: {err:?}"));
            Outcome::Failed
         },
      };
      match outcome {
         Outcome::Wait(ms) => sleep(ms).await,
         done => return done,
      }
   }
   Outcome::Failed
}

async fn ask(count: usize) -> bool {
   let rows = [
      Choice {
         label:  format!("Leave {}", plural(count, "server")),
         icon:   None,
         danger: true,
      },
      Choice {
         label:  "Cancel".to_owned(),
         icon:   None,
         danger: false,
      },
   ];
   let text = format!(
      "You will leave {}. To come back you would need a new invite to each one.",
      plural(count, "server")
   );
   choose(Some("Leave these servers?".to_owned()), Some(text), Vec::from(rows)).await == Some(0)
}

async fn leave_ticked() {
   let picked: Vec<u64> = STATE.with_borrow(|state| {
      state
         .servers
         .iter()
         .zip(&state.ticked)
         .filter(|(_, on)| **on)
         .map(|(server, _)| server.id)
         .collect()
   });
   if picked.is_empty() || BUSY.get() {
      return;
   }
   if !ask(picked.len()).await {
      return;
   }
   close();
   BUSY.set(true);
   STOPPED.set(false);
   let total = picked.len();
   let shown: Option<UserPanel> = add_user_panel(Some(&panel(0, total))).ok();
   let (mut left, mut failed) = (0, 0);
   for (at, id) in picked.into_iter().enumerate() {
      if STOPPED.get() {
         break;
      }
      match leave(id).await {
         Outcome::Left => left += 1,
         _ => failed += 1,
      }
      if let Some(shown) = &shown {
         shown.update(Some(&panel(at + 1, total)));
      }
      if at + 1 < total {
         sleep(DELAY_MS).await;
      }
   }
   drop(shown);
   BUSY.set(false);
   let mut text = format!("{} left", plural(left, "server"));
   if failed > 0 {
      text.push_str(&format!(", {failed} failed"));
   }
   if STOPPED.get() {
      text.push_str(", stopped early");
   }
   toast(&text);
}

struct LeaveAllServers;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [discord_read, discord_write],
   description: "Adds a server menu row that lists your servers, all ticked, and leaves the ticked ones at once",
   warning: "Leaving a server can't be undone. You would need a new invite to come back.",
   version: "0.1.0",
   author: "HaloCord (from Nightcord's LeaveAllServers)",
   enabled: false,
)]
impl Plugin for LeaveAllServers {
   async fn init() -> Result<(), String> {
      let row = add_menu_action(OPEN, MenuTarget::Guild, &MenuAction {
         row:         Choice {
            label:  "Leave All Servers".to_owned(),
            icon:   None,
            danger: true,
         },
         priority:    0,
         conditional: false,
         children:    Vec::new(),
      })
      .map_err(|err| err.name().to_owned())?;
      ROW.set(Some(row));
      Ok(())
   }

   async fn menu_action(_tag: u32, _child: Option<u32>, _target: MenuTarget, _id: u64) {
      open().await;
   }

   async fn ui_event(tag: u32, event: Event, _place: Place) {
      match (tag, event) {
         (ROOT, Event::Dismissed) | (CLOSE, Event::Press) => close(),
         (REFRESH, Event::Press) => refresh().await,
         (LEAVE, Event::Press) => leave_ticked().await,
         (STOP, Event::Press) => STOPPED.set(true),
         (SEARCH, Event::Input(text)) => STATE.with_borrow_mut(|state| {
            state.query = text;
            fill(state);
         }),
         (ALL, Event::Toggled(on)) => STATE.with_borrow_mut(|state| {
            for at in state.shown.clone() {
               state.ticked[at] = on;
            }
            fill(state);
         }),
         (at, Event::Toggled(on)) if at >= SERVER => STATE.with_borrow_mut(|state| {
            if let Some(slot) = state.ticked.get_mut((at - SERVER) as usize) {
               *slot = on;
            }
            counts(state);
         }),
         _ => {},
      }
   }
}
