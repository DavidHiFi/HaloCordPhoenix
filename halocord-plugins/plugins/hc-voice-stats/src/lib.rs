mod logic;
mod tracker;

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler::Event as UiEvent;
use logic::Stats;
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
      now,
      sleep,
   },
   json::{
      Kind,
      Value,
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
      Choice,
      Component,
      MenuTarget,
      MessageAction,
      Mounted,
      Node,
      ProfileTab,
      Space,
      Stack,
      Text,
      TextStyle,
      add_menu_action,
      add_profile_tab,
      toast,
   },
};
use tracker::{
   EVENTS,
   Tracker,
};

/// Where VoiceStats kept the totals, so they carry over.
const KEY: &str = "VoiceStats_totals";

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "saveSeconds",
      title = "Save every",
      description = "Seconds between saves while you are in a call (10 to 600)",
      default = 30.0
   )]
   save_seconds: f64,
   #[setting(
      key = "maxPeople",
      title = "People remembered",
      description = "The most people to keep times for. The ones with the least time go first \
                     (100 to 50000)",
      default = 5000.0
   )]
   max_people:   f64,
   #[setting(
      key = "menuRow",
      title = "Voice Time on the person menu",
      description = "Adds a Voice Time row to a person's right-click menu",
      default = true
   )]
   menu_row:     bool,
}

impl Options {
   fn cap(&self) -> usize {
      self.max_people.clamp(100.0, 50_000.0) as usize
   }

   fn save_ms(&self) -> u32 {
      (self.save_seconds.clamp(10.0, 600.0) * 1000.0) as u32
   }
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Ready,
   Supplemental,
   Guild,
   GuildGone,
   Voice,
   Passive,
   ChannelNew,
   ChannelChanged,
   ChannelGone,
   Tab,
   Menu,
   Save,
}

const READS: [Hook; 9] = [
   Hook::Ready,
   Hook::Supplemental,
   Hook::Guild,
   Hook::GuildGone,
   Hook::Voice,
   Hook::Passive,
   Hook::ChannelNew,
   Hook::ChannelChanged,
   Hook::ChannelGone,
];

#[derive(Default)]
struct State {
   tracker: Tracker,
   stats:   Stats,
   /// Bumped each time you join a call, so an older save timer knows to stop.
   session: u64,
   hooks:   Vec<Subscription>,
   tab:     Option<ProfileTab>,
   shown:   Option<Mounted>,
   row:     Option<Action>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

fn load() -> Stats {
   let mut stats = Stats::default();
   let Some(saved) = storage::get(KEY).and_then(|json| Value::parse(&json)) else {
      return stats;
   };
   if saved.kind() != Kind::Object {
      return stats;
   }
   for (user, secs) in saved.entries() {
      if let (Ok(user), Some(secs)) = (user.parse(), secs.unsigned()) {
         stats.totals.insert(user, secs);
      }
   }
   stats
}

fn save(stats: &Stats) {
   if let Err(err) = storage::set(KEY, &stats.to_json()) {
      write(
         Level::Warn,
         &format!("could not save voice times: {}", err.name()),
      );
   }
}

/// Starts counting in `channel` and a save timer that ends when this session
/// does.
fn join(state: &mut State, channel: u64, me: u64, at: u64) {
   let others: Vec<u64> = state
      .tracker
      .seats
      .users(channel)
      .into_iter()
      .filter(|&user| user != me)
      .collect();
   state.stats.start(channel, &others, at);
   state.session += 1;
   defer(Hook::Save.into(), state.session);
}

fn read(state: &mut State, index: usize, json: &Value, options: &Options) {
   let me = current_user();
   let at = now();
   let cap = options.cap();
   let mut dirty = false;
   for moved in state.tracker.read(index, json) {
      let old = moved.old.map(|seat| seat.channel);
      let new = moved.new.map(|seat| seat.channel);
      if Some(moved.user) == me {
         if old != new {
            if state.stats.tracked.is_some() {
               state.stats.stop(at, cap);
               dirty = true;
            }
            if let Some(channel) = new {
               join(state, channel, moved.user, at);
            }
         }
         continue;
      }
      dirty |= state.stats.moved(moved.user, old, new, at, cap);
   }
   // READY drops the moves it reads, so pick up a call already running after a
   // reconnect.
   if let Some(me) = me
      && state.stats.tracked.is_none()
      && let Some((_, seat)) = state.tracker.seats.find(me)
   {
      join(state, seat.channel, me, at);
   }
   if dirty {
      save(&state.stats);
   }
}

fn line(user: u64) -> Option<String> {
   let seconds = STATE.with_borrow(|state| state.stats.live(user, now()));
   (seconds > 0).then(|| logic::format_duration(seconds))
}

fn page(user: u64) -> Result<Node, sunbird::plugin::ui::UiError> {
   let stack = Stack {
      gap:   Space::Sm,
      align: Align::Start,
      wrap:  false,
   };
   let root = Node::create(Hook::Tab.into(), &Component::Column(stack))?;
   let (value, style) = match line(user) {
      Some(text) => (text, TextStyle::Heading),
      None => ("No voice time together yet".to_owned(), TextStyle::Muted),
   };
   let text = Component::Text(Text {
      value,
      style,
      color: None,
   });
   root.insert(&Node::create(Hook::Tab.into(), &text)?, None);
   Ok(root)
}

fn menu_row(on: bool) -> Result<(), String> {
   let row = if on {
      let action = MessageAction {
         row:         Choice {
            label:  "Voice Time".to_owned(),
            icon:   None,
            danger: false,
         },
         priority:    0,
         conditional: true,
         children:    Vec::new(),
      };
      Some(
         add_menu_action(Hook::Menu.into(), MenuTarget::User, &action)
            .map_err(|err| format!("person menu: {}", err.name()))?,
      )
   } else {
      None
   };
   STATE.with_borrow_mut(|state| state.row = row);
   Ok(())
}

struct VoiceStats;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   tags: Hook,
   grants: [gateway],
   description: "Counts how long you have spent in voice with each person and shows it on their \
                 profile",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for VoiceStats {
   async fn init() -> Result<(), String> {
      let options = Options::load();
      let mut stats = load();
      stats.trim(options.cap());
      let mut hooks = Vec::with_capacity(EVENTS.len());
      for (hook, event) in READS.into_iter().zip(EVENTS) {
         let filter = Filter {
            channel: None,
            guild:   None,
            author:  None,
         };
         hooks.push(subscribe(hook.into(), event, filter).map_err(|err| err.name().to_owned())?);
      }
      let tab = add_profile_tab(Hook::Tab.into(), "Voice Time", 0)
         .map_err(|err| format!("profile tab: {}", err.name()))?;
      STATE.with_borrow_mut(|state| {
         state.stats = stats;
         state.hooks = hooks;
         state.tab = Some(tab);
      });
      menu_row(options.menu_row)
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      match key {
         OptionsKey::MenuRow => {
            if let Err(err) = menu_row(settings.menu_row) {
               toast(&format!("Voice Time: {err}"));
            }
         },
         OptionsKey::MaxPeople => {
            STATE.with_borrow_mut(|state| {
               state.stats.trim(settings.cap());
               save(&state.stats);
            })
         },
         OptionsKey::SaveSeconds => {},
      }
   }

   async fn gateway_event(tag: Hook, payload: &Payload) {
      let Some(index) = READS.iter().position(|&read| read == tag) else {
         return;
      };
      let json = payload.json();
      let options = Options::load();
      STATE.with_borrow_mut(|state| read(state, index, &json, &options));
   }

   async fn deferred(tag: Hook, session: u64) {
      if tag != Hook::Save {
         return;
      }
      loop {
         sleep(Options::load().save_ms()).await;
         let cap = Options::load().cap();
         let going = STATE.with_borrow_mut(|state| {
            if state.session != session || state.stats.tracked.is_none() {
               return false;
            }
            state.stats.flush(now(), cap);
            save(&state.stats);
            true
         });
         if !going {
            return;
         }
      }
   }

   async fn ui_event(tag: Hook, event: UiEvent, _place: Place) {
      let (Hook::Tab, UiEvent::Opened(user)) = (tag, event) else {
         return;
      };
      let shown = page(user).and_then(|root| {
         STATE.with_borrow(|state| {
            match &state.tab {
               Some(tab) => tab.show(user, &root).map(Some),
               None => Ok(None),
            }
         })
      });
      match shown {
         Ok(shown) => STATE.with_borrow_mut(|state| state.shown = shown),
         Err(err) => toast(&format!("Voice Time: {}", err.name())),
      }
   }

   fn menu_action_visible(_tag: Hook, _target: MenuTarget, user: u64) -> bool {
      line(user).is_some()
   }

   async fn menu_action(_tag: Hook, _child: Option<u32>, _target: MenuTarget, user: u64) {
      match line(user) {
         Some(text) => toast(&format!("Voice time together: {text}")),
         None => toast("No voice time together yet"),
      }
   }
}
