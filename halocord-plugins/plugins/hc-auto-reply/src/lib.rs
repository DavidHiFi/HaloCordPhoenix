mod logic;

use std::{
   cell::RefCell,
   collections::HashMap,
};

use exports::sunbird::plugin::ui_handler;
use logic::Pick;
use sunbird::plugin::{
   discord::get,
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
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
   json::Value,
   log::{
      Level,
      write,
   },
   settings::{
      self,
      Value as SettingValue,
   },
   types::Place,
   ui::{
      Button,
      ButtonStyle,
      Component,
      Mounted,
      Node,
      mount,
      toast,
   },
};
use sunbird_sdk::{
   Event,
   Slot,
};

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Location {
   #[choice(value = "chatbar", label = "Beside the message box")]
   ChatBar,
   #[choice(value = "headerbar", label = "In the title bar")]
   HeaderBar,
   #[choice(value = "channeltoolbar", label = "In the channel header")]
   ChannelToolbar,
   #[choice(value = "disabled", label = "Nowhere")]
   Disabled,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Mode {
   #[choice(value = "random", label = "A random message from the list")]
   Random,
   #[choice(value = "sequential", label = "In order, then back to the start")]
   Sequential,
   #[choice(value = "first", label = "Always the first message")]
   First,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "location",
      title = "Where the button goes",
      description = "Beside the message box, in the title bar, in the channel header, or nowhere",
      default = Location::ChatBar
   )]
   location:        Location,
   #[setting(
      key = "active",
      title = "Answer DMs",
      description = "Reply to one-to-one DMs with a line from the list below. The button turns this off and on",
      default = false
   )]
   active:          bool,
   #[setting(
      key = "messages",
      title = "Reply messages",
      description = "Lines to answer with, split by |. Which one is sent follows the pick setting below",
      default = "Hi! I'm currently away, I'll get back to you as soon as possible."
   )]
   messages:        String,
   #[setting(
      key = "replyToUsers",
      title = "Answer these people",
      description = "User IDs to answer, split by commas. Empty answers everyone",
      default = ""
   )]
   reply_to_users:  String,
   #[setting(
      key = "replyToChannels",
      title = "In these chats",
      description = "Channel IDs where answers are sent, split by commas. Empty means every DM",
      default = ""
   )]
   reply_to_channels: String,
   #[setting(
      key = "replyMode",
      title = "Which message",
      description = "Pick a random line each time, go through the list in order, or always use the first",
      default = Mode::Random
   )]
   mode:            Mode,
   #[setting(
      key = "cooldown",
      title = "Wait before answering again (seconds)",
      description = "How long to leave one person alone between answers. 0 means no wait",
      default = 30.0
   )]
   cooldown:        f64,
   #[setting(
      key = "replyWithMention",
      title = "Mention them",
      description = "Start the answer with a mention of the person who wrote",
      default = false
   )]
   mention:         bool,
   #[setting(
      key = "replyAsQuote",
      title = "Answer as a reply",
      description = "Send the answer quoting their message, like a normal Discord reply",
      default = true
   )]
   quote:           bool,
   #[setting(
      key = "ignoreBots",
      title = "Never answer bots",
      description = "Leave messages from bots and apps alone",
      default = true
   )]
   ignore_bots:     bool,
   #[setting(
      key = "minDelayMs",
      title = "Wait at least (milliseconds)",
      description = "Shortest wait before an answer goes out, so it does not look instant",
      default = 1000.0
   )]
   min_delay:       f64,
   #[setting(
      key = "maxDelayMs",
      title = "Wait at most (milliseconds)",
      description = "Longest wait before an answer goes out",
      default = 3000.0
   )]
   max_delay:       f64,
}

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {
   Button,
   Messages,
   Reply,
}

const ICON: &str = concat!(
   r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">"#,
   r#"<path fill="currentColor" d="M21 2a1 1 0 0 1 1 1v6a1 1 0 0 1-1 1h-6a1 1 0 1 1 0-2h3.93A8 8 0 0 0 6.97 5.78a1 1 0 0 1-1.26-1.56A9.98 9.98 0 0 1 20 6V3a1 1 0 0 1 1-1ZM3 22a1 1 0 0 1-1-1v-6a1 1 0 0 1 1-1h6a1 1 0 1 1 0 2H5.07a8 8 0 0 0 11.96 2.22 1 1 0 1 1 1.26 1.56A9.99 9.99 0 0 1 4 18v3a1 1 0 0 1-1 1Z"/></svg>"#
);

struct Pending {
   channel:   u64,
   author:    u64,
   message:   u64,
   guild:     Option<u64>,
   delay_ms:  u64,
}

#[derive(Default)]
struct State {
   _events:        Option<Subscription>,
   button:         Option<(Node, Mounted)>,
   pending:        HashMap<u64, Pending>,
   last_replied:   HashMap<u64, u64>,
   channel_kinds:  HashMap<u64, u64>,
   sequential:     usize,
   next_pending:   u64,
   seen:           u64,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn look(on: bool) -> Component {
   Component::Button(Button {
      label:    if on { "Auto Reply (on)".to_owned() } else { "Auto Reply (off)".to_owned() },
      icon:     Some(if matches!(Options::load().location, Location::HeaderBar | Location::ChannelToolbar) {
         // The header bar draws only Discord's own icons.
         sunbird::plugin::types::Icon::Mana("ChatArrowRight".to_owned())
      } else {
         sunbird::plugin::types::Icon::Svg(ICON.to_owned())
      }),
      style:    ButtonStyle::Icon,
      active:   on,
      disabled: false,
   })
}

/// The title bar is where HaloCord put header buttons. A Sunbird without that row has the channel
/// header.
fn attach(slot: Slot, title_bar: bool, node: &Node) -> Result<Mounted, sunbird::plugin::ui::UiError> {
   if title_bar && let Ok(mounted) = mount("title-bar", node) {
      return Ok(mounted);
   }
   mount(slot.name(), node)
}

fn sync_button(location: Location, on: bool) {
   STATE.with_borrow_mut(|state| {
      state.button = None;
      let slot = match location {
         Location::ChatBar => Slot::ComposerActions,
         Location::HeaderBar | Location::ChannelToolbar => Slot::HeaderActions,
         Location::Disabled => return,
      };
      let made = Node::create(Hook::Button.into(), &look(on))
         .map_err(|err| err.name().to_owned())
         .and_then(|node| attach(slot, matches!(location, Location::HeaderBar), &node).map(|mounted| (node, mounted)).map_err(|err| err.name().to_owned()));
      match made {
         Ok(button) => state.button = Some(button),
         Err(err) => write(Level::Info, &format!("hc-auto-reply: no button: {err}")),
      }
   });
}

fn refresh_button(on: bool) {
   STATE.with_borrow(|state| {
      if let Some((node, _)) = &state.button {
         let _ = node.update(&look(on));
      }
   });
}

/// Discord's channel number for `channel` (1 is a one-to-one DM), asked once and kept.
async fn channel_kind(channel: u64) -> Option<u64> {
   if let Some(kind) = STATE.with_borrow(|state| state.channel_kinds.get(&channel).copied()) {
      return Some(kind);
   }
   let response = get(format!("/channels/{channel}")).await.ok()?;
   if response.status != 200 {
      return None;
   }
   let kind = Value::parse(&response.body)?.get("type")?.unsigned()?;
   STATE.with_borrow_mut(|state| {
      state.channel_kinds.insert(channel, kind);
   });
   Some(kind)
}

async fn answer(pending: Pending) {
   let options = Options::load();
   let lines = logic::messages(&options.messages);
   let mode = match options.mode {
      Mode::Random => Pick::Random,
      Mode::Sequential => Pick::Sequential,
      Mode::First => Pick::First,
   };
   let seed = now() ^ pending.channel << 7 ^ pending.message;
   let mut text = STATE
      .with_borrow_mut(|state| {
         let picked = logic::pick(&lines, mode, state.sequential, seed);
         if let Some((_, after)) = &picked {
            state.sequential = *after;
         }
         picked
      })
      .map(|(text, _)| text)
      .unwrap_or_else(|| "...".to_owned());
   if options.mention {
      text = format!("<@{}> {text}", pending.author);
   }
   STATE.with_borrow_mut(|state| {
      state.last_replied.insert(pending.author, now());
   });
   let quote = options.quote.then_some((pending.message, pending.channel, pending.guild));
   let request = Write {
      method: WriteMethod::Post,
      path:   format!("/channels/{}/messages", pending.channel),
      body:   Some(logic::body(&text, quote, options.mention)),
   };
   if let Err(err) = send(request).await {
      write(Level::Warn, &format!("hc-auto-reply: answer failed: {}", err.name()));
   }
}

struct AutoReply;

#[sunbird_sdk::plugin(
   tags: Hook,
   settings: Options,
   grants: [gateway, discord_read, discord_write],
   description: "Answers one-to-one DMs for you with a line from your list",
   version: "0.1.2",
   author: "HaloCord (from TestCord's AutoReply)",
   enabled: false,
)]
impl Plugin for AutoReply {
   async fn init() -> Result<(), String> {
      let options = Options::load();
      let events = subscribe(
         Hook::Messages.into(),
         Event::MessageCreate.name(),
         Filter { channel: None, guild: None, author: None },
      )
      .map_err(|err| err.name().to_owned())?;
      STATE.with_borrow_mut(|state| state._events = Some(events));
      sync_button(options.location, options.active);
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      match key {
         OptionsKey::Location => sync_button(options.location, options.active),
         OptionsKey::Active => refresh_button(options.active),
         _ => {},
      }
   }

   async fn ui_event(tag: Hook, event: ui_handler::Event, _place: Place) {
      if !matches!((tag, event), (Hook::Button, ui_handler::Event::Press)) {
         return;
      }
      let on = !Options::load().active;
      if settings::set("active", &SettingValue::Switch(on)) {
         refresh_button(on);
         toast(if on {
            "Auto Reply on. New DMs get an answer from your list"
         } else {
            "Auto Reply off"
         });
      }
   }

   async fn gateway_event(_tag: Hook, payload: &Payload) {
      let options = Options::load();
      if !options.active {
         return;
      }
      let Some(message) = payload.message() else {
         return;
      };
      let (Some(channel), Some(author_user)) = (message.channel(), message.author()) else {
         return;
      };
      let Some(author) = author_user.id() else {
         return;
      };
      if message.guild().is_some() {
         return;
      }
      let Some(kind) = channel_kind(channel).await else {
         return;
      };
      let at = now();
      let seen = STATE.with_borrow_mut(|state| {
         state.seen += 1;
         state.seen
      });
      let last = STATE.with_borrow(|state| state.last_replied.get(&author).copied());
      let allowed_users = logic::ids(&options.reply_to_users);
      let allowed_channels = logic::ids(&options.reply_to_channels);
      let wanted = logic::should_answer(
         options.active,
         current_user() == Some(author),
         author_user.bot(),
         options.ignore_bots,
         kind,
         message.reply_to().is_some(),
         author,
         channel,
         &allowed_users,
         &allowed_channels,
         options.cooldown,
         last,
         at,
      );
      if !wanted {
         return;
      }
      let id = STATE.with_borrow_mut(|state| {
         state.next_pending += 1;
         state.next_pending
      });
      let delay = logic::delay_ms(options.min_delay, options.max_delay, at ^ (seen << 17) ^ channel);
      STATE.with_borrow_mut(|state| {
         state.pending.insert(
            id,
            Pending {
               channel,
               author,
               message:   message.id().unwrap_or_default(),
               guild:     message.guild(),
               delay_ms:  delay,
            },
         );
      });
      defer(Hook::Reply.into(), id);
   }

   async fn deferred(tag: Hook, id: u64) {
      if !matches!(tag, Hook::Reply) {
         return;
      }
      let Some(pending) = STATE.with_borrow(|state| state.pending.get(&id).map(|p| p.delay_ms)) else {
         return;
      };
      sleep(pending.min(3_600_000) as u32).await;
      let Some(pending) = STATE.with_borrow_mut(|state| state.pending.remove(&id)) else {
         return;
      };
      answer(pending).await;
   }
}
