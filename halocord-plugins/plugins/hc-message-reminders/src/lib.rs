//! TestCord's MessageReminders: remind me about this message later.

mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler::Event;
use logic::{
   Reminder,
   Reminders,
   Wake,
};
use sunbird::plugin::{
   commands::{
      Argument,
      Command,
      Outcome,
      declare,
   },
   entities::Message,
   host::{
      defer,
      local_offset,
      now,
      sleep,
   },
   json::Value,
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
      MessageAction,
      Mounted,
      Node,
      Scroll,
      Space,
      Stack,
      Text,
      TextStyle,
      UiError,
      add_message_action,
      navigate,
      notify_jump,
      open_dialog,
      toast,
   },
};

#[derive(sunbird_sdk::Settings)]
struct Options {}

/// Matches the original's data store key, so a list carried over reads the same.
const KEY: &str = "Testcord_Reminders";
const REMIND: u32 = 0;
const ROOT: u32 = 1;
const CLOSE: u32 = 2;
const WATCH: u32 = 3;
/// Row buttons are tagged from here: Jump and Cancel per reminder.
const ROW: u32 = 1000;

#[derive(Default)]
struct State {
   action:          Option<Action>,
   command:         Option<Command>,
   dialog:          Option<Mounted>,
   shown:           Vec<Reminder>,
   reminders:       Option<Reminders>,
   wake:            Wake,
   delivery_failed: bool,
}

impl State {
   fn load_if_missing(&mut self) {
      if self.reminders.is_none() {
         self.reminders = load();
      }
   }
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

fn load() -> Option<Reminders> {
   let list = storage::get(KEY).and_then(|text| Value::parse(&text))?;
   let number = |item: &Value, key: &str| {
      let value = item.get(key)?;
      value.unsigned().or_else(|| value.text()?.parse().ok())
   };
   let words = |item: &Value, key: &str| item.get(key).and_then(|value| value.text()).unwrap_or_default();
   let reminders = list
      .items()
      .iter()
      .filter_map(|item| {
         Some(Reminder {
            message:   number(item, "messageId")?,
            channel:   number(item, "channelId")?,
            guild:     number(item, "guildId"),
            author:    words(item, "author"),
            content:   words(item, "content"),
            remind_at: number(item, "remindAt")?,
         })
      })
      .collect();
   Some(Reminders::new(reminders))
}

fn store(list: &[Reminder]) -> bool {
   storage::set(KEY, &logic::save(list)).is_ok()
}

fn edit(change: impl FnOnce(&mut Reminders) -> bool) -> bool {
   let saved = STATE.with_borrow_mut(|state| {
      state.load_if_missing();
      let mut empty = Reminders::default();
      let reminders = state.reminders.as_mut().unwrap_or(&mut empty);
      let saved = change(reminders);
      if !saved {
         // Sunbird may report an earlier disk error after queuing the new value.
         let _ = store(reminders.list());
      } else if state.reminders.is_none() {
         state.reminders = Some(empty);
      }
      saved
   });
   if !saved {
      toast("Message Reminders: could not save the list");
   }
   saved
}

fn offset(at: u64) -> i64 {
   i64::from(local_offset(at).unwrap_or(0))
}

fn fire(reminder: &Reminder) {
   let body = if reminder.content.is_empty() { "Jump to the message you saved." } else { reminder.content.as_str() };
   notify_jump(
      &format!("Reminder: message from {}", reminder.author),
      Some(body),
      false,
      None,
      reminder.guild,
      reminder.channel,
      Some(reminder.message),
   );
}

fn check() {
   let time = now();
   let Some((due, warn, wake)) = STATE.with_borrow_mut(|state| {
      state.load_if_missing();
      let reminders = state.reminders.as_mut()?;
      let due = reminders.take_due(time, store);
      let failed = due.is_none();
      let warn = failed && !state.delivery_failed;
      state.delivery_failed = failed;
      let next = if failed {
         let _ = store(reminders.list());
         Some(time.saturating_add(u64::from(logic::CHECK_MS)))
      } else {
         reminders.next()
      };
      Some((due, warn, state.wake.plan(time, next)))
   }) else {
      return;
   };
   if warn {
      toast("Message Reminders: could not save the list. Trying again shortly.");
   }
   if let Some(due) = due {
      due.iter().for_each(fire);
   }
   if let Some(generation) = wake {
      defer(WATCH, generation);
   }
}

fn stack(gap: Space, align: Align) -> Stack {
   Stack { gap, align, wrap: false }
}

fn words(value: String, style: TextStyle) -> Component {
   Component::Text(Text { value, style, color: None })
}

fn button(tag: u32, label: &str, style: ButtonStyle) -> Result<Node, UiError> {
   Node::create(tag, &Component::Button(Button { label: label.to_owned(), icon: None, style, active: false, disabled: false }))
}

fn open() -> Result<(), UiError> {
   let list = STATE.with_borrow(|state| {
      state.reminders.as_ref().map_or_else(Vec::new, |list| list.list().to_vec())
   });
   let root = Node::create(ROOT, &Component::Column(stack(Space::Sm, Align::Stretch)))?;
   if list.is_empty() {
      let empty = "No reminders yet. Right-click a message and choose Remind me.".to_owned();
      root.insert(&Node::create(ROOT, &words(empty, TextStyle::Body))?, None);
   } else {
      let scroll = Node::create(ROOT, &Component::Scroll(Scroll { max_height: Some(480), columns: 1 }))?;
      for (at, reminder) in list.iter().enumerate() {
         let row = Node::create(ROOT, &Component::Row(stack(Space::Sm, Align::Center)))?;
         let text = Node::create(ROOT, &Component::Column(stack(Space::Xs, Align::Stretch)))?;
         let when = logic::clock(reminder.remind_at, offset(reminder.remind_at));
         text.insert(&Node::create(ROOT, &words(when, TextStyle::Label))?, None);
         let content = if reminder.content.is_empty() { "(no text)" } else { reminder.content.as_str() };
         text.insert(&Node::create(ROOT, &words(format!("{}: {content}", reminder.author), TextStyle::Muted))?, None);
         row.insert(&text, None);
         #[expect(clippy::cast_possible_truncation, reason = "a list this long never fits a dialog")]
         let base = ROW + 2 * at as u32;
         row.insert(&button(base, "Jump", ButtonStyle::Primary)?, None);
         row.insert(&button(base + 1, "Cancel", ButtonStyle::Danger)?, None);
         scroll.insert(&row, None);
      }
      root.insert(&scroll, None);
   }
   let footer = Node::create(ROOT, &Component::Row(stack(Space::Sm, Align::End)))?;
   footer.insert(&button(CLOSE, "Close", ButtonStyle::Secondary)?, None);
   let dialog = Dialog { title: format!("Reminders ({})", list.len()), subtitle: None, size: DialogSize::Medium };
   STATE.with_borrow_mut(|state| state.dialog = None);
   let mounted = open_dialog(&dialog, &root, Some(&footer))?;
   STATE.with_borrow_mut(|state| {
      state.dialog = Some(mounted);
      state.shown = list;
   });
   Ok(())
}

fn show() {
   if let Err(err) = open() {
      toast(&format!("Message Reminders: could not open the list ({})", err.name()));
   }
}

fn close() {
   STATE.with_borrow_mut(|state| {
      state.dialog = None;
      state.shown.clear();
   });
}

struct MessageReminders;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   description: "Right-click a message to be reminded about it later. A notification brings you right back to it.",
   version: "0.1.1",
   author: "HaloCord (from TestCord's MessageReminders by sirphantom89)",
   enabled: false,
)]
impl Plugin for MessageReminders {
   async fn init() -> Result<(), String> {
      let children = logic::PRESETS
         .iter()
         .map(|label| Choice { label: (*label).to_owned(), icon: None, danger: false })
         .collect();
      let action = add_message_action(REMIND, &MessageAction {
         row: Choice { label: "Remind me".to_owned(), icon: None, danger: false },
         priority: 0,
         conditional: false,
         children,
      })
      .map_err(|err| format!("Remind me: {}", err.name()))?;
      let command =
         declare(0, "reminders", "Open Reminders", None, &[]).map_err(|err| format!("/reminders: {err:?}"))?;
      STATE.with_borrow_mut(|state| {
         state.action = Some(action);
         state.command = Some(command);
      });
      check();
      Ok(())
   }

   async fn command_with(_tag: u32, _arguments: Vec<Argument>, _place: Place) -> Outcome {
      check();
      show();
      Outcome::None
   }

   async fn message_action(_tag: u32, child: Option<u32>, message: &Message) {
      let (Some(id), Some(channel)) = (message.id(), message.channel()) else {
         toast("Message Reminders: this message has no id yet");
         return;
      };
      let Some(at) = child.and_then(|pick| logic::preset(pick as usize, now(), offset)) else {
         return;
      };
      let reminder = Reminder {
         message: id,
         channel,
         guild: message.guild(),
         author: message.author().and_then(|author| author.username()).unwrap_or_else(|| "Unknown".to_owned()),
         content: logic::cut(&message.content().unwrap_or_default(), 140),
         remind_at: at,
      };
      if edit(|list| list.add(reminder, store)) {
         toast(&format!("Reminder set for {}.", logic::clock(at, offset(at))));
         check();
      }
   }

   async fn deferred(tag: u32, generation: u64) {
      if tag != WATCH {
         return;
      }
      let time = now();
      let Some(wait) = STATE.with_borrow(|state| state.wake.delay(generation, time)) else { return };
      sleep(wait).await;
      if STATE.with_borrow_mut(|state| state.wake.finish(generation)) {
         check();
      }
   }

   async fn ui_event(tag: u32, event: Event, _place: Place) {
      match (tag, event) {
         (ROOT, Event::Dismissed) | (CLOSE, Event::Press) => close(),
         (tag, Event::Press) if tag >= ROW => {
            let at = ((tag - ROW) / 2) as usize;
            let Some(reminder) = STATE.with_borrow(|state| state.shown.get(at).cloned()) else { return };
            if (tag - ROW) % 2 == 0 {
               close();
               if navigate(reminder.guild, reminder.channel, Some(reminder.message)).is_err() {
                  toast("Message Reminders: could not open that message");
               }
            } else if edit(|list| list.cancel(&reminder, store)) {
               check();
               show();
            }
         },
         _ => {},
      }
   }
}
