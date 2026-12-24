//! Silent Call, from TestCord: starting a call in a DM or group DM no longer rings the other
//! side. The ring request is dropped before it leaves; you join the call and they can join when
//! they see it. A phone button in the chat bar, a person menu row and `/silentcall` flip it.

mod logic;

use std::{
   cell::RefCell,
   collections::HashMap,
};

use exports::sunbird::plugin::{
   discord_write_handler::RequestVerdict,
   ui_handler,
};
use sunbird::plugin::{
   commands::{
      Command,
      Outcome,
      register,
   },
   discord::{
      Endpoint,
      Interceptor,
      Method,
      Pattern,
      Request,
      Route,
      get,
   },
   discord_write::{
      Write,
      WriteMethod,
      intercept_requests,
      send,
   },
   entities::Body,
   host::{
      defer,
      now,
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
   types::{
      Icon,
      Place,
   },
   ui::{
      Action,
      Button,
      ButtonStyle,
      Choice,
      Component,
      MenuAction,
      MenuTarget,
      Mounted,
      Node,
      add_menu_action,
      current_place,
      mount,
      toast,
   },
};
use sunbird_sdk::Slot;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "isEnabled",
      title = "Silent Call",
      description = "Master toggle: Block call ringing in DMs and Group DMs",
      default = true
   )]
   enabled:      bool,
   #[setting(
      key = "showIcon",
      title = "Show the button",
      description = "Show toggle button in the chat bar",
      default = true
   )]
   show_icon:    bool,
   #[setting(
      key = "silenceGroupCalls",
      title = "Group DMs",
      description = "Silence Group DM call ringing",
      default = true
   )]
   silence_group: bool,
   #[setting(
      key = "silenceDMCalls",
      title = "DMs",
      description = "Silence 1-on-1 DM call ringing",
      default = true
   )]
   silence_dm:   bool,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Ring,
   Button,
   Command,
   MenuRow,
}

/// The original's phone, drawn in the colours it took from Discord's own: green while calls
/// ring, the normal icon colour with a red slash while they do not.
const PHONE: &str = concat!(
   "M6.6 10.8c1.4 2.8 3.8 5.1 6.6 6.6l2.2-2.2c.3-.3.7-.4 1-.2 1.1.4 2.3.6 3.6.6.6 0 1 .4 1 1V20",
   "c0 .6-.4 1-1 1C9.6 21 3 14.4 3 6c0-.6.4-1 1-1h3.5c.6 0 1 .4 1 1 0 1.3.2 2.5.6 3.6",
   ".1.3 0 .7-.3 1l-2.2 2.2z",
);
const SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">"#;
const SLASH: &str = concat!(
   r##"<rect x="11" y="1" width="2.5" height="22" rx="1.25" fill="#f38ba8" "##,
   r#"transform="rotate(45 12 12)"/>"#,
);

fn phone(silent: bool) -> String {
   if silent {
      format!(r#"{SVG}<path fill="currentColor" d="{PHONE}"/>{SLASH}</svg>"#)
   } else {
      format!(r##"{SVG}<path fill="#a6e3a1" d="{PHONE}"/></svg>"##)
   }
}

/// How long a ring this plugin sends again may pass its own hook, in ms.
const PASS_FOR: u64 = 10_000;

#[derive(Default)]
struct State {
   calls:   Vec<Interceptor>,
   command: Option<Command>,
   row:     Option<Action>,
   button:  Option<(Node, Mounted)>,
   /// Channel id to Discord's channel type, learned the first time each rings.
   kinds:   HashMap<u64, u64>,
   /// Rings held while the channel's type is looked up, by channel.
   held:    HashMap<u64, Option<String>>,
   /// Rings this plugin sent again, by channel, until the time they may pass.
   passing: HashMap<u64, u64>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn look(on: bool) -> Component {
   Component::Button(Button {
      label:    logic::label(on).to_owned(),
      icon:     Some(Icon::Svg(phone(on))),
      style:    ButtonStyle::Icon,
      active:   on,
      disabled: false,
   })
}

impl State {
   fn refresh(&self) {
      if let Some((node, _)) = &self.button {
         let _ = node.update(&look(Options::load().enabled));
      }
   }

   fn place_button(&mut self, options: &Options) {
      self.button = None;
      if !options.show_icon {
         return;
      }
      let made = Node::create(Hook::Button.into(), &look(options.enabled))
         .and_then(|node| {
            mount(Slot::ComposerActions.name(), &node).map(|mounted| (node, mounted))
         });
      match made {
         Ok(held) => self.button = Some(held),
         Err(err) => write(Level::Info, &format!("silent-call: no button: {}", err.name())),
      }
   }
}

/// Flips the master switch and says what it is now, in the original's words.
fn toggle() -> String {
   let on = !Options::load().enabled;
   let _ = settings::set("isEnabled", &SettingValue::Switch(on));
   STATE.with_borrow(State::refresh);
   logic::reply(on)
}

async fn channel_kind(channel: u64) -> Option<u64> {
   let response = get(format!("/channels/{channel}")).await.ok()?;
   if response.status != 200 {
      return None;
   }
   Value::parse(&response.body)?.get("type")?.unsigned()
}

struct SilentCall;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   tags: Hook,
   grants: [discord_read, discord_write],
   enabled: false,
   description: "Join DM/Group DM calls without ringing anyone.",
   version: "0.1.0",
   author: "HaloCord (from TestCord's SilentCall by sirphantom89 and k1ng_op)",
)]
impl Plugin for SilentCall {
   async fn init() -> Result<(), String> {
      let route = Route {
         method:   Some(Method::Post),
         endpoint: Endpoint::Path(Pattern {
            prefix: "/channels/".to_owned(),
            suffix: Some("/call/ring".to_owned()),
         }),
      };
      let calls = vec![intercept_requests(Hook::Ring.into(), &route)];
      let about = "Toggle Silent Call (block ringing in DMs)";
      let command = register(Hook::Command.into(), "silentcall", about, None)
         .map_err(|err| format!("/silentcall: {err:?}"))?;
      let row = MenuAction {
         row:         Choice {
            label:  "Silent Call (No Ringing)".to_owned(),
            icon:   None,
            danger: false,
         },
         priority:    0,
         conditional: true,
         children:    Vec::new(),
      };
      let row = match add_menu_action(Hook::MenuRow.into(), MenuTarget::User, &row) {
         Ok(placed) => Some(placed),
         Err(err) => {
            write(Level::Info, &format!("silent-call: no person menu row ({})", err.name()));
            None
         },
      };
      let options = Options::load();
      STATE.with_borrow_mut(|state| {
         state.calls = calls;
         state.command = Some(command);
         state.row = row;
         state.place_button(&options);
      });
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      STATE.with_borrow_mut(|state| match key {
         OptionsKey::ShowIcon => state.place_button(&options),
         _ => state.refresh(),
      });
   }

   fn discord_request(_tag: Hook, request: Request, body: &Body) -> RequestVerdict {
      let options = Options::load();
      if !options.enabled {
         return RequestVerdict::Keep;
      }
      let Some(channel) = request.channel.or_else(|| logic::ring_channel(&request.path)) else {
         return RequestVerdict::Keep;
      };
      let at = now();
      let verdict = STATE.with_borrow_mut(|state| {
         if state.passing.remove(&channel).is_some_and(|until| at <= until) {
            return Some(RequestVerdict::Keep);
         }
         let kind = state.kinds.get(&channel).copied();
         match kind {
            Some(kind) if logic::blocks(true, options.silence_dm, options.silence_group, kind) => {
               Some(RequestVerdict::Drop)
            },
            Some(_) => Some(RequestVerdict::Keep),
            None => {
               // The type is not known yet: hold the ring, look it up, and send it again if
               // this chat should ring after all.
               state.held.insert(channel, body.text());
               None
            },
         }
      });
      match verdict {
         Some(RequestVerdict::Drop) => {
            write(Level::Info, &format!("silent-call: blocked call ring for channel {channel}"));
            RequestVerdict::Drop
         },
         Some(verdict) => verdict,
         None => {
            defer(Hook::Ring.into(), channel);
            RequestVerdict::Drop
         },
      }
   }

   async fn deferred(_tag: Hook, channel: u64) {
      let Some(body) = STATE.with_borrow_mut(|state| state.held.remove(&channel)) else {
         return;
      };
      let kind = channel_kind(channel).await;
      if let Some(kind) = kind {
         STATE.with_borrow_mut(|state| {
            state.kinds.insert(channel, kind);
         });
      }
      let options = Options::load();
      // A chat that could not be looked up rings as usual, so a call is never lost silently.
      let (dm, group) = (options.silence_dm, options.silence_group);
      if kind.is_some_and(|kind| logic::blocks(options.enabled, dm, group, kind)) {
         write(Level::Info, &format!("silent-call: blocked call ring for channel {channel}"));
         return;
      }
      STATE.with_borrow_mut(|state| {
         state.passing.insert(channel, now() + PASS_FOR);
      });
      let path = format!("/channels/{channel}/call/ring");
      let ring = Write { method: WriteMethod::Post, path, body };
      if let Err(err) = send(ring).await {
         write(Level::Warn, &format!("silent-call: the ring did not go out ({err:?})"));
      }
   }

   async fn command(_tag: Hook, _args: String, _place: Place) -> Outcome {
      Outcome::Reply(toggle())
   }

   async fn ui_event(_tag: Hook, event: ui_handler::Event, _place: Place) {
      if let ui_handler::Event::Press = event {
         toggle();
      }
   }

   fn menu_action_visible(_tag: Hook, _target: MenuTarget, _id: u64) -> bool {
      // The original showed the row only on menus opened from a DM or group DM.
      let here = current_place();
      here.guild.is_none() && here.channel.is_some()
   }

   async fn menu_action(_tag: Hook, _child: Option<u32>, _target: MenuTarget, _id: u64) {
      toast(&toggle());
   }
}
