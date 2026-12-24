mod logic;

use std::{
   cell::{
      Cell,
      RefCell,
   },
   collections::HashMap,
};

use exports::sunbird::plugin::ui_handler;
use logic::{
   AccountLimit,
   DraftCount,
   NITRO,
   STANDARD,
   Shape,
   Tier,
};
use sunbird::plugin::{
   discord::get,
   host::{
      current_user,
      now,
   },
   json::Value,
   log::{
      Level,
      write,
   },
   messages::{
      ComposerHook,
      hook_composer_changes,
   },
   types::{
      ComposerText,
      Place,
   },
   ui::{
      Button,
      ButtonStyle,
      Component,
      Mounted,
      Node,
      composer,
      mount,
      toast,
   },
};
use sunbird_sdk::Slot;

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Limit {
   #[choice(value = "auto", label = "Match my account (4000 with Nitro)")]
   Auto,
   #[choice(value = "2000", label = "2000")]
   Standard,
   #[choice(value = "4000", label = "4000")]
   Nitro,
}

impl Limit {
   fn account(self) -> Option<u64> {
      if self == Self::Auto { current_user() } else { None }
   }
}

#[derive(Clone, Copy, sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "colorEffects",
      title = "Colour effects",
      description = "The counter turns to the accent colour near the limit and red at it",
      default = true
   )]
   color_effects:  bool,
   #[setting(
      key = "nearAt",
      title = "Near the limit at",
      description = "How full the message is, in percent, before the counter turns to the accent colour",
      default = 75.0
   )]
   near_at:        f64,
   #[setting(
      key = "fullAt",
      title = "At the limit at",
      description = "How full the message is, in percent, before the counter turns red",
      default = 90.0
   )]
   full_at:        f64,
   #[setting(
      key = "limit",
      title = "Limit",
      description = "The most characters one message can hold",
      default = Limit::Auto
   )]
   limit:          Limit,
   #[setting(
      key = "showSelected",
      title = "Count the selection",
      description = "While text is selected, its count comes first, as 12/340/2000",
      default = true
   )]
   show_selected:  bool,
   #[setting(
      key = "showMax",
      title = "Show the limit",
      description = "End the count with the limit, as 340/2000",
      default = true
   )]
   show_max:       bool,
   #[setting(
      key = "countDown",
      title = "Count down",
      description = "Show how many characters are left in place of how many are used",
      default = false
   )]
   count_down:     bool,
   #[setting(
      key = "hideWhenEmpty",
      title = "Hide when empty",
      description = "No counter while the message box is empty",
      default = true
   )]
   hide_when_empty: bool,
   #[setting(
      key = "pressForDetails",
      title = "Press for details",
      description = "Pressing the counter shows the characters, words and room left",
      default = true
   )]
   press_for_details: bool,
}

impl Options {
   fn shape(&self) -> Shape {
      Shape {
         selected: self.show_selected,
         max:      self.show_max,
         left:     self.count_down,
      }
   }
}

#[derive(Default)]
struct State {
   _hook:  Option<ComposerHook>,
   shown:  Option<(Node, Mounted, Display)>,
   limits: HashMap<u64, AccountLimit>,
   draft:  DraftCount,
}

#[derive(PartialEq, Eq)]
struct Display {
   count:    usize,
   selected: usize,
   max:      usize,
   shape:    Shape,
   tier:     Tier,
}

thread_local! {
   static OPTIONS: Cell<Options> = Cell::new(Options::load());
   static STATE: RefCell<State> = RefCell::new(State::default());
}

async fn fetch_nitro(user: u64) -> Option<bool> {
   let response = get("/users/@me".to_owned()).await.ok()?;
   if !(200..300).contains(&response.status) {
      return None;
   }
   let me = Value::parse(&response.body)?;
   if me.get("id")?.unsigned()? != user {
      return None;
   }
   match me.get("premium_type") {
      Some(kind) => Some(kind.unsigned()? == 2),
      None => Some(false),
   }
}

fn max(options: &Options, user: Option<u64>) -> usize {
   match options.limit {
      Limit::Standard => STANDARD,
      Limit::Nitro => NITRO,
      Limit::Auto => STATE.with_borrow(|state| {
         user.and_then(|user| state.limits.get(&user))
            .map_or(STANDARD, AccountLimit::max)
      }),
   }
}

async fn refresh() {
   let options = OPTIONS.get();
   let Some(draft) = visible_draft(&options) else {
      return;
   };
   let user = options.limit.account();
   show(draft, &options, max(&options, user));

   let Some(user) = user else {
      return;
   };
   let request_due = STATE.with_borrow_mut(|state| {
      state.limits.entry(user).or_default().start_refresh(now())
   });
   if !request_due {
      return;
   }

   let has_nitro = fetch_nitro(user).await;
   let needs_redraw = STATE.with_borrow_mut(|state| {
      let limit_changed = state.limits.entry(user).or_default().finish_refresh(now(), has_nitro);
      limit_changed || state.shown.is_none()
   });
   if needs_redraw && current_user() == Some(user) {
      // Typing, navigation and settings can all change while the request is in flight.
      let options = OPTIONS.get();
      if options.limit == Limit::Auto && let Some(draft) = visible_draft(&options) {
         show(draft, &options, max(&options, Some(user)));
      }
   }
}

fn visible_draft(options: &Options) -> Option<ComposerText> {
   let draft = composer().filter(|draft| !draft.text.is_empty() || !options.hide_when_empty);
   if draft.is_none() {
      STATE.with_borrow_mut(|state| {
         state.shown = None;
         state.draft = DraftCount::default();
      });
   }
   draft
}

fn show(draft: ComposerText, options: &Options, max: usize) {
   STATE.with_borrow_mut(|state| {
      let selection = options.show_selected.then_some((draft.start, draft.end));
      let (count, selected) = state.draft.measure(draft.text, selection);
      let tier = if options.color_effects {
         logic::tier(count, max, options.near_at, options.full_at)
      } else {
         Tier::Calm
      };
      let display = Display {
         count,
         selected,
         max,
         shape: options.shape(),
         tier,
      };
      if state.shown.as_ref().is_some_and(|(_, _, current)| current == &display) {
         return;
      }
      let button = Component::Button(Button {
         label:    logic::label(count, selected, max, display.shape),
         icon:     None,
         style:    if tier == Tier::Full {
            ButtonStyle::Danger
         } else {
            ButtonStyle::Ghost
         },
         active:   tier == Tier::Near,
         disabled: false,
      });
      if let Some((node, _, current)) = &mut state.shown {
         if node.update(&button).is_ok() {
            *current = display;
            return;
         }
         state.shown = None;
      }
      let made = Node::create(0, &button).and_then(|node| {
         let mounted = mount(Slot::ComposerActions.name(), &node)?;
         Ok((node, mounted))
      });
      match made {
         Ok((node, mounted)) => state.shown = Some((node, mounted, display)),
         Err(err) => write(Level::Info, &format!("hc-character-counter: no counter: {}", err.name())),
      }
   });
}

fn details(options: &Options) {
   let Some(ComposerText { text, .. }) = composer() else {
      return;
   };
   let max = max(options, options.limit.account());
   let count = logic::count(&text);
   let words = logic::words(&text);
   let room = if count > max {
      format!("{} over the limit", count - max)
   } else {
      format!("{} left", max - count)
   };
   toast(&format!("{count} characters, {words} words, {room} of {max}"));
}

struct CharacterCounter;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [messages, discord_read],
   description: "Shows how many characters the message has beside the message box, coloured as it nears the limit",
   version: "0.1.3",
   author: "DavidHiFi",
)]
impl Plugin for CharacterCounter {
   async fn init() -> Result<(), String> {
      STATE.with_borrow_mut(|state| state._hook = Some(hook_composer_changes(0)));
      refresh().await;
      Ok(())
   }

   async fn composer_changed(_tag: u32, _draft: ComposerText, _place: Place) {
      // The draw snapshot can be queued behind newer edits or a channel switch.
      refresh().await;
   }

   async fn account_switched(_user: u64) {
      STATE.with_borrow_mut(|state| state.draft = DraftCount::default());
      refresh().await;
   }

   async fn ui_event(_tag: u32, event: ui_handler::Event, _place: Place) {
      if matches!(event, ui_handler::Event::Press) {
         let options = OPTIONS.get();
         if options.press_for_details {
            details(&options);
         }
      }
   }

   async fn setting_changed(_key: OptionsKey, options: Options) {
      OPTIONS.set(options);
      refresh().await;
   }
}
