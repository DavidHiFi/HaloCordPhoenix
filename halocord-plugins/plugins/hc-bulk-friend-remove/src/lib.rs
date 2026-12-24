mod logic;

use std::cell::{
   Cell,
   RefCell,
};

use exports::sunbird::plugin::ui_handler::Event;
use logic::{
   Friend,
   Outcome,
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
   types::{
      Icon,
      Place,
   },
   ui::{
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
      add_user_panel,
      choose,
      mount,
      open_dialog,
      toast,
   },
};
use sunbird_sdk::Slot;

const ROOT: u32 = 0;
const OPEN: u32 = 1;
const SEARCH: u32 = 2;
const ALL: u32 = 3;
const REFRESH: u32 = 4;
const REMOVE: u32 = 5;
const CLOSE: u32 = 6;
const STOP: u32 = 7;
const FRIEND: u32 = 100;
const TRIES: u32 = 6;

const ICON: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="currentColor" d="M11.53 11A9.53 9.53 0 0 0 2 20.53c0 .81.66 1.47 1.47 1.47h.22c.24 0 .44-.17.5-.4.29-1.12.84-2.17 1.32-2.91.14-.21.43-.1.4.15l-.25 2.61c-.03.3.2.55.5.55h7.63c.12 0 .17-.31.06-.36C12.82 21.14 12 20.22 12 19a3 3 0 0 1 3-3h5.02c.38 0 .61-.4.4-.72A9.52 9.52 0 0 0 12.47 11h-.94ZM12 10a4 4 0 1 0 0-8 4 4 0 0 0 0 8Zm3 8a1 1 0 1 0 0 2h8a1 1 0 0 0 0-2h-8Z"/></svg>"#;

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Spot {
   #[choice(value = "header", label = "Title bar, by the window buttons")]
   Header,
   #[choice(value = "account", label = "Account panel, by mute and deafen")]
   Account,
   #[choice(value = "both", label = "Both")]
   Both,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "spot",
      title = "Where the button goes",
      description = "HaloCord put it in the title bar, at the top right",
      default = Spot::Header
   )]
   spot:     Spot,
   #[setting(
      key = "delayMs",
      title = "Wait between removes (ms)",
      description = "Lower is faster but hits Discord's rate limit sooner",
      default = 800.0
   )]
   delay_ms: f64,
   #[setting(
      key = "listHeight",
      title = "List height",
      description = "The tallest the friend list grows before it scrolls, in pixels",
      default = 420.0
   )]
   height:   f64,
}

#[derive(Default)]
struct State {
   friends: Vec<Friend>,
   ticked:  Vec<bool>,
   shown:   Vec<usize>,
   query:   String,
   dialog:  Option<Mounted>,
   list:    Option<Node>,
   rows:    Vec<Node>,
   all:     Option<Node>,
   summary: Option<Node>,
   remove:  Option<Node>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
   static BUTTONS: RefCell<Vec<Mounted>> = const { RefCell::new(Vec::new()) };
   static BUSY: Cell<bool> = const { Cell::new(false) };
   static STOPPED: Cell<bool> = const { Cell::new(false) };
}

/// A header button goes in the title bar, or the channel header on a Sunbird without that row.
fn attach(slot: Slot, node: &Node) -> Result<Mounted, sunbird::plugin::ui::UiError> {
   if matches!(slot, Slot::HeaderActions) && let Ok(mounted) = mount("title-bar", node) {
      return Ok(mounted);
   }
   mount(slot.name(), node)
}

fn place(slot: Slot) -> Option<Mounted> {
   Node::create(OPEN, &Component::Button(Button {
      label:    "Remove friends".to_owned(),
      icon:     Some(if matches!(slot, Slot::HeaderActions) {
         // The header bar draws only Discord's own icons.
         Icon::Mana("UserMinus".to_owned())
      } else {
         Icon::Svg(ICON.to_owned())
      }),
      style:    ButtonStyle::Icon,
      active:   false,
      disabled: false,
   }))
   .and_then(|node| attach(slot, &node))
   .inspect_err(|err| {
      write(Level::Info, &format!("hc-bulk-friend-remove: no button: {}", err.name()));
   })
   .ok()
}

fn sync(options: &Options) {
   let mut held = Vec::new();
   if matches!(options.spot, Spot::Header | Spot::Both) {
      held.extend(place(Slot::HeaderActions));
   }
   if matches!(options.spot, Spot::Account | Spot::Both) {
      held.extend(place(Slot::AccountActions));
   }
   BUTTONS.set(Vec::new());
   BUTTONS.set(held);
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

fn remove_button(ticked: usize) -> Component {
   let label = if ticked == 0 { "Remove".to_owned() } else { format!("Remove {ticked}") };
   button(&label, ButtonStyle::Danger, ticked == 0)
}

async fn load() -> Result<Vec<Friend>, String> {
   let reply = get("/users/@me/relationships".to_owned()).await.map_err(|err| err.name().to_owned())?;
   if reply.status != 200 {
      return Err(format!("HTTP {}", reply.status));
   }
   let body = Value::parse(&reply.body).ok_or("unreadable reply")?;
   let mut friends: Vec<Friend> = body
      .items()
      .into_iter()
      .filter(|row| row.get("type").and_then(|kind| kind.integer()) == Some(1))
      .filter_map(|row| {
         let user = row.get("user")?;
         let id = user.get("id")?.unsigned()?;
         let username = user.get("username")?.text()?;
         let name = user
            .get("global_name")
            .and_then(|name| name.text())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| username.clone());
         Some(Friend {
            id,
            username,
            name,
         })
      })
      .collect();
   logic::sort(&mut friends);
   Ok(friends)
}

/// Fills the list with the friends the search shows, dropping the old rows.
fn fill(state: &mut State) {
   let Some(list) = &state.list else {
      return;
   };
   for row in state.rows.drain(..) {
      list.remove(&row);
   }
   state.shown = logic::shown(&state.friends, &state.query);
   for &at in &state.shown {
      #[expect(clippy::cast_possible_truncation, reason = "a friend list is far under u32")]
      let tag = FRIEND + at as u32;
      let made = Node::create_checkbox(tag, &Checkbox {
         label:   state.friends[at].label(),
         checked: state.ticked[at],
      });
      if let Ok(row) = made {
         list.insert(&row, None);
         state.rows.push(row);
      }
   }
   counts(state);
}

/// Redraws the line over the list, the select-all box and the Remove button.
fn counts(state: &State) {
   let ticked = state.ticked.iter().filter(|&&on| on).count();
   if let Some(summary) = &state.summary {
      let _ = summary.update(&Component::Text(Text {
         value: logic::summary(state.friends.len(), ticked),
         style: TextStyle::Muted,
         color: None,
      }));
   }
   if let Some(all) = &state.all {
      let _ = all.update_checkbox(&Checkbox {
         label:   "Tick everyone shown".to_owned(),
         checked: logic::all_ticked(&state.shown, &state.ticked),
      });
   }
   if let Some(remove) = &state.remove {
      let _ = remove.update(&remove_button(ticked));
   }
}

fn build(state: &mut State, height: f64) -> Result<(), UiError> {
   let root = Node::create(ROOT, &Component::Column(stack(Space::Sm, Align::Stretch)))?;
   root.insert(
      &Node::create(SEARCH, &Component::Input(Input {
         initial:     state.query.clone(),
         placeholder: "Search your friends".to_owned(),
         style:       InputStyle::Search,
         multiline:   false,
      }))?,
      None,
   );
   let top = Node::create(ROOT, &Component::Row(stack(Space::Md, Align::Center)))?;
   let all = Node::create_checkbox(ALL, &Checkbox {
      label:   "Tick everyone shown".to_owned(),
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
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
   let tallest = height.clamp(120.0, 2000.0) as u32;
   let list = Node::create(ROOT, &Component::Scroll(Scroll {
      max_height: Some(tallest),
      columns:    1,
   }))?;
   root.insert(&list, None);

   let footer = Node::create(ROOT, &Component::Row(stack(Space::Sm, Align::End)))?;
   footer.insert(&Node::create(REFRESH, &button("Refresh", ButtonStyle::Secondary, false))?, None);
   footer.insert(&Node::create(CLOSE, &button("Close", ButtonStyle::Secondary, false))?, None);
   let remove = Node::create(REMOVE, &remove_button(0))?;
   footer.insert(&remove, None);

   let dialog = open_dialog(
      &Dialog {
         title:    "Remove friends".to_owned(),
         subtitle: Some("Tick the friends to remove, then press Remove".to_owned()),
         size:     DialogSize::Medium,
      },
      &root,
      Some(&footer),
   )?;
   state.dialog = Some(dialog);
   state.list = Some(list);
   state.all = Some(all);
   state.summary = Some(summary);
   state.remove = Some(remove);
   state.rows.clear();
   fill(state);
   Ok(())
}

fn close() {
   STATE.set(State::default());
}

async fn open() {
   if BUSY.get() {
      toast("Still removing friends. Use Stop on the panel first");
      return;
   }
   let friends = match load().await {
      Ok(friends) => friends,
      Err(err) => {
         toast(&format!("Remove friends: could not load your friends ({err})"));
         return;
      },
   };
   let height = Options::load().height;
   STATE.with_borrow_mut(|state| {
      *state = State {
         ticked: vec![false; friends.len()],
         friends,
         ..State::default()
      };
      if let Err(err) = build(state, height) {
         toast(&format!("Remove friends: could not open the list ({})", err.name()));
         *state = State::default();
      }
   });
}

async fn refresh() {
   let friends = match load().await {
      Ok(friends) => friends,
      Err(err) => {
         toast(&format!("Remove friends: could not reload ({err})"));
         return;
      },
   };
   STATE.with_borrow_mut(|state| {
      state.ticked = vec![false; friends.len()];
      state.friends = friends;
      fill(state);
   });
}

fn panel(done: usize, total: usize) -> Panel {
   #[expect(clippy::cast_precision_loss, reason = "a friend list is small")]
   let value = if total == 0 { 0.0 } else { done as f32 / total as f32 };
   Panel {
      image:    None,
      title:    "Removing friends".to_owned(),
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

async fn unfriend(id: u64) -> Outcome {
   for _ in 0..TRIES {
      let reply = send(Write {
         method: WriteMethod::Delete,
         path:   format!("/users/@me/relationships/{id}"),
         body:   None,
      })
      .await;
      let outcome = match reply {
         Ok(reply) => logic::outcome(reply.status, retry_after(&reply.body)),
         Err(err) => {
            write(Level::Warn, &format!("hc-bulk-friend-remove: {err:?}"));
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
         label:  format!("Remove {}", plural(count, "friend")),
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
      "{} will be removed. To be friends again you would have to send new friend requests.",
      plural(count, "friend")
   );
   choose(Some("Remove friends?".to_owned()), Some(text), Vec::from(rows)).await == Some(0)
}

async fn remove_ticked() {
   let picked: Vec<u64> = STATE.with_borrow(|state| {
      state
         .friends
         .iter()
         .zip(&state.ticked)
         .filter(|(_, on)| **on)
         .map(|(friend, _)| friend.id)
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
   let delay = logic::delay(Options::load().delay_ms);
   let total = picked.len();
   let shown: Option<UserPanel> = add_user_panel(Some(&panel(0, total))).ok();
   let (mut removed, mut failed) = (0, 0);
   for (at, id) in picked.into_iter().enumerate() {
      if STOPPED.get() {
         break;
      }
      match unfriend(id).await {
         Outcome::Removed => removed += 1,
         _ => failed += 1,
      }
      if let Some(shown) = &shown {
         shown.update(Some(&panel(at + 1, total)));
      }
      if delay > 0 && at + 1 < total {
         sleep(delay).await;
      }
   }
   drop(shown);
   BUSY.set(false);
   let mut text = format!("Removed {}", plural(removed, "friend"));
   if failed > 0 {
      text.push_str(&format!(", {failed} failed"));
   }
   if STOPPED.get() {
      text.push_str(", stopped early");
   }
   toast(&text);
}

struct BulkFriendRemove;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [discord_read, discord_write],
   description: "A button that lists your friends with tick boxes and removes the ticked ones",
   warning: "Removing friends can't be undone. You would have to send them new friend requests.",
   version: "0.1.2",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for BulkFriendRemove {
   async fn init() -> Result<(), String> {
      sync(&Options::load());
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      if matches!(key, OptionsKey::Spot) {
         sync(&options);
      }
   }

   async fn ui_event(tag: u32, event: Event, _place: Place) {
      match (tag, event) {
         (OPEN, Event::Press) => open().await,
         (ROOT, Event::Dismissed) | (CLOSE, Event::Press) => close(),
         (REFRESH, Event::Press) => refresh().await,
         (REMOVE, Event::Press) => remove_ticked().await,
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
         (at, Event::Toggled(on)) if at >= FRIEND => STATE.with_borrow_mut(|state| {
            if let Some(slot) = state.ticked.get_mut((at - FRIEND) as usize) {
               *slot = on;
            }
            counts(state);
         }),
         _ => {},
      }
   }
}
