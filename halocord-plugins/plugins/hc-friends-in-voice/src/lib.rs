//! Friends In Voice (TestCord's FriendsInVoice): a header bar button lists which voice channel
//! your friends are in, with Join beside each. "Watch in voice" on a person keeps them on the
//! list even when they are in no channel. Voice seats come from the gateway, so a friend who
//! appears offline still shows. The original also asked Discord for the voice states of servers
//! you had not opened; Sunbird has no call for that, so such a server shows once it sends them.

mod cache;
mod logic;
mod tracker;

use std::{
   cell::RefCell,
   collections::HashSet,
};

use exports::sunbird::plugin::ui_handler::Event as UiEvent;
use logic::{
   Access,
   Entry,
   Spot,
};
use sunbird::plugin::{
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::{
      current_user,
      defer,
   },
   log::{
      Level,
      write,
   },
   storage,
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
      Icon,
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
      mount,
      open_dialog,
      toast,
   },
   voice,
};
use sunbird_sdk::Slot;
use tracker::{
   EVENTS,
   Tracker,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "includeCalls",
      title = "Include calls",
      description = "Also list friends who are in a DM or group call, not just server voice channels.",
      default = true
   )]
   calls:       bool,
   #[setting(
      key = "showAllFriends",
      title = "Show all friends",
      description = "Besides the people you watch, also list any other friend whose voice channel is already known to the client.",
      default = true
   )]
   all_friends: bool,
}

const BUTTON: u32 = 1;
const ROOT: u32 = 2;
const CLOSE: u32 = 3;
const WATCH: u32 = 4;
const UNWATCH: u32 = 5;
const REDRAW: u32 = 6;
/// Join buttons are `JOIN + index` into the shown list.
const JOIN: u32 = 1000;
/// Gateway hooks are `READ + index` into `EVENTS`.
const READ: u32 = 100;
const WATCHED: &str = "watched";

#[derive(Default)]
struct State {
   tracker: Tracker,
   friends: HashSet<u64>,
   hooks:   Vec<Subscription>,
   rows:    Vec<Action>,
   button:  Option<(Node, Mounted)>,
   count:   Option<usize>,
   dialog:  Option<Mounted>,
   body:    Option<Node>,
   parts:   Vec<Node>,
   shown:   Vec<Entry>,
   redraw:  bool,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

fn log(what: &str, err: &str) {
   write(Level::Info, &format!("hc-friends-in-voice: {what}: {err}"));
}

fn watched() -> Vec<u64> {
   logic::ids(&storage::get(WATCHED).unwrap_or_default())
}

fn toggle_watch(user: u64) {
   let mut list = watched();
   match list.binary_search(&user) {
      Ok(at) => {
         list.remove(at);
      },
      Err(at) => list.insert(at, user),
   }
   if let Err(err) = storage::set(WATCHED, &logic::join_ids(&list)) {
      toast(&format!("Friends In Voice: could not save who you watch ({})", err.name()));
   }
}

fn menu_row(tag: u32, label: &str) -> Option<Action> {
   add_menu_action(tag, MenuTarget::User, &MenuAction {
      row:         Choice {
         label:  label.to_owned(),
         icon:   None,
         danger: false,
      },
      priority:    0,
      conditional: true,
      children:    Vec::new(),
   })
   .inspect_err(|err| log("no menu row", err.name()))
   .ok()
}

/// Everyone worth listing who sits somewhere, once each, without you.
fn seated(options: &Options, watch: &HashSet<u64>) -> Vec<(u64, u64, u64)> {
   let me = current_user();
   STATE.with_borrow(|state| {
      let mut seen = HashSet::new();
      state
         .tracker
         .seats
         .all()
         .filter(|(_, user, _)| Some(*user) != me && seen.insert(*user))
         .filter(|(guild, user, _)| {
            logic::listed(watch.contains(user), state.friends.contains(user), *guild == 0, true, options.all_friends, options.calls)
         })
         .map(|(guild, user, seat)| (user, guild, seat.channel))
         .collect()
   })
}

/// Shows the header button, with the count of people in voice, changing it only when it moved.
fn place_button() {
   let options = Options::load();
   let watch: HashSet<u64> = watched().into_iter().collect();
   let count = seated(&options, &watch).len();
   STATE.with_borrow_mut(|state| {
      if state.count == Some(count) && state.button.is_some() {
         return;
      }
      state.count = Some(count);
      let look = Component::Button(Button {
         label:    logic::tooltip(count),
         icon:     Some(Icon::Mana("EmojiPeople".to_owned())),
         style:    ButtonStyle::Icon,
         active:   count > 0,
         disabled: false,
      });
      if let Some((node, _)) = &state.button {
         if let Err(err) = node.update(&look) {
            log("button", err.name());
         }
         return;
      }
      state.button = Node::create(BUTTON, &look)
         .and_then(|node| mount(Slot::HeaderActions.name(), &node).map(|mounted| (node, mounted)))
         .inspect_err(|err| log("button", err.name()))
         .ok();
   });
}

async fn entries() -> Vec<Entry> {
   let options = Options::load();
   let watch: Vec<u64> = watched();
   let watch_set: HashSet<u64> = watch.iter().copied().collect();
   let seats = seated(&options, &watch_set);
   let mut users: Vec<u64> = seats.iter().map(|(user, _, _)| *user).collect();
   for user in &watch {
      // A watched person with no seat is still listed, unless they sit in a call you hid.
      let hidden_call = STATE.with_borrow(|state| state.tracker.seats.find(*user)).is_some_and(|(guild, _)| guild == 0 && !options.calls);
      if !users.contains(user) && !hidden_call && Some(*user) != current_user() {
         users.push(*user);
      }
   }
   let people = cache::people(&users).await;
   let mut servers: Vec<u64> = seats.iter().map(|(_, guild, _)| *guild).filter(|guild| *guild != 0).collect();
   servers.sort_unstable();
   servers.dedup();
   let servers = cache::guilds(&servers).await;
   let mut list = Vec::with_capacity(users.len());
   for user in users {
      let spot = match seats.iter().find(|(id, _, _)| *id == user) {
         Some(&(_, 0, channel)) => Some(Spot {
            guild: 0,
            channel,
            room: "Call".to_owned(),
            place: "Direct messages".to_owned(),
            access: Access::Open,
         }),
         Some(&(_, guild, channel)) => {
            let room = STATE.with_borrow(|state| state.tracker.rooms.get(&channel).map(|room| room.name.clone()));
            Some(Spot {
               guild,
               channel,
               room: room.unwrap_or_else(|| "Voice channel".to_owned()),
               place: servers.get(&guild).cloned().unwrap_or_default(),
               access: logic::access(cache::permissions(guild, channel).await),
            })
         },
         None => None,
      };
      list.push(Entry {
         user,
         name: people.get(&user).map_or_else(|| format!("User {user}"), |person| person.name.clone()),
         watched: watch_set.contains(&user),
         spot,
      });
   }
   logic::sort(&mut list);
   list
}

fn text(value: String, style: TextStyle) -> Result<Node, UiError> {
   Node::create(ROOT, &Component::Text(Text { value, style, color: None }))
}

fn stack(gap: Space, align: Align) -> Stack {
   Stack { gap, align, wrap: false }
}

/// Fills the open panel's body with `list`.
fn fill(list: Vec<Entry>) -> Result<(), UiError> {
   let Some(body) = STATE.with_borrow_mut(|state| state.body.take()) else {
      return Ok(());
   };
   let result = (|| {
      for part in STATE.with_borrow_mut(|state| std::mem::take(&mut state.parts)) {
         body.remove(&part);
      }
      let part = if list.is_empty() {
         text("Nobody right now. Right-click someone \u{2192} \"Watch in voice\" to always track them here.".to_owned(), TextStyle::Muted)?
      } else {
         let scroll = Node::create(ROOT, &Component::Scroll(Scroll { max_height: Some(420), columns: 1 }))?;
         for (at, entry) in list.iter().enumerate() {
            let row = Node::create(ROOT, &Component::Row(stack(Space::Sm, Align::Center)))?;
            let words = Node::create(ROOT, &Component::Column(stack(Space::Xs, Align::Stretch)))?;
            words.insert(&text(logic::title(entry), TextStyle::Label)?, None);
            words.insert(&text(logic::place(entry), TextStyle::Muted)?, None);
            row.insert(&words, None);
            if let Some(spot) = &entry.spot {
               let open = spot.access == Access::Open;
               row.insert(
                  &Node::create(JOIN + at as u32, &Component::Button(Button {
                     label:    if open { "Join" } else { "No access" }.to_owned(),
                     icon:     None,
                     style:    ButtonStyle::Secondary,
                     active:   false,
                     disabled: !open,
                  }))?,
                  None,
               );
            }
            scroll.insert(&row, None);
         }
         scroll
      };
      body.insert(&part, None);
      STATE.with_borrow_mut(|state| {
         state.parts = vec![part];
         state.shown = list;
      });
      Ok(())
   })();
   STATE.with_borrow_mut(|state| state.body = Some(body));
   result
}

async fn open() {
   let list = entries().await;
   close();
   let opened = (|| {
      let root = Node::create(ROOT, &Component::Column(stack(Space::Sm, Align::Stretch)))?;
      let footer = Node::create(ROOT, &Component::Row(stack(Space::Sm, Align::End)))?;
      footer.insert(
         &Node::create(CLOSE, &Component::Button(Button {
            label:    "Close".to_owned(),
            icon:     None,
            style:    ButtonStyle::Primary,
            active:   false,
            disabled: false,
         }))?,
         None,
      );
      let body = Node::create(ROOT, &Component::Column(stack(Space::Sm, Align::Stretch)))?;
      root.insert(&body, None);
      STATE.with_borrow_mut(|state| state.body = Some(body));
      fill(list)?;
      open_dialog(
         &Dialog { title: "Friends in voice".to_owned(), subtitle: None, size: DialogSize::Small },
         &root,
         Some(&footer),
      )
   })();
   match opened {
      Ok(dialog) => STATE.with_borrow_mut(|state| state.dialog = Some(dialog)),
      Err(err) => {
         close();
         toast(&format!("Friends In Voice: could not open the list ({})", err.name()));
      },
   }
}

fn close() {
   STATE.with_borrow_mut(|state| {
      state.dialog = None;
      state.body = None;
      state.parts.clear();
      state.shown.clear();
   });
}

/// Redraws the open list and the button once, however many people move at the same time.
fn redraw_soon() {
   let wanted = STATE.with_borrow_mut(|state| !std::mem::replace(&mut state.redraw, true));
   if wanted {
      defer(REDRAW, 0);
   }
}

async fn load_friends() {
   let friends: HashSet<u64> = cache::friends().await.into_iter().collect();
   STATE.with_borrow_mut(|state| state.friends = friends);
}

struct FriendsInVoice;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway, voice],
   enabled: false,
   description: "Adds a top bar button listing which voice channel your friends are in, with one click to join them. Right-click anyone to watch them, so they are tracked even in servers you have not opened. Works while they appear offline, because voice state is not tied to status.",
   version: "0.1.0",
   author: "HaloCord (from TestCord's FriendsInVoice by LOSTSTR)",
)]
impl Plugin for FriendsInVoice {
   async fn init() -> Result<(), String> {
      let mut hooks = Vec::with_capacity(EVENTS.len());
      for (index, event) in (0u32..).zip(EVENTS) {
         hooks.push(subscribe(READ + index, event, Filter { channel: None, guild: None, author: None }).map_err(|err| err.name().to_owned())?);
      }
      let rows = [menu_row(WATCH, "Watch in voice"), menu_row(UNWATCH, "Stop watching in voice")];
      STATE.with_borrow_mut(|state| {
         state.hooks = hooks;
         state.rows = rows.into_iter().flatten().collect();
      });
      load_friends().await;
      place_button();
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, _options: Options) {
      redraw_soon();
   }

   fn menu_action_visible(tag: u32, _target: MenuTarget, id: u64) -> bool {
      current_user() != Some(id) && (tag == WATCH) != watched().contains(&id)
   }

   async fn menu_action(_tag: u32, _child: Option<u32>, _target: MenuTarget, id: u64) {
      toggle_watch(id);
      redraw_soon();
   }

   async fn ui_event(tag: u32, event: UiEvent, _place: Place) {
      match (tag, event) {
         (BUTTON, UiEvent::Press) => open().await,
         (CLOSE, UiEvent::Press) | (ROOT, UiEvent::Dismissed) => close(),
         (at, UiEvent::Press) if at >= JOIN => {
            let spot = STATE.with_borrow(|state| state.shown.get((at - JOIN) as usize).and_then(|entry| entry.spot.clone()));
            let Some(spot) = spot.filter(|spot| spot.access == Access::Open) else {
               return;
            };
            match voice::join((spot.guild != 0).then_some(spot.guild), spot.channel).await {
               Ok(()) => close(),
               Err(err) => {
                  log("join", err.name());
                  toast("Friends In Voice: could not join that channel");
               },
            }
         },
         _ => {},
      }
   }

   async fn deferred(_tag: u32, _id: u64) {
      STATE.with_borrow_mut(|state| state.redraw = false);
      place_button();
      if STATE.with_borrow(|state| state.dialog.is_some()) {
         let list = entries().await;
         if let Err(err) = fill(list) {
            log("redraw", err.name());
         }
      }
   }

   async fn gateway_event(tag: u32, payload: &Payload) {
      let Some(index) = tag.checked_sub(READ) else {
         return;
      };
      let json = payload.json();
      let moved = STATE.with_borrow_mut(|state| state.tracker.read(index as usize, &json));
      if index == 0 {
         load_friends().await;
      } else if moved.is_empty() {
         return;
      }
      redraw_soon();
   }
}
