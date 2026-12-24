mod logic;

use std::{
   cell::{
      Cell,
      RefCell,
   },
   collections::HashMap,
};

use logic::Typing;
use sunbird::plugin::{
   gateway::{
      Filter,
      GatewayError,
      Payload,
      Subscription,
      subscribe,
   },
   host::{
      defer,
      now,
      sleep,
   },
   json::{
      Kind,
      Value,
   },
   ui::{
      Panel,
      UserPanel,
      add_user_panel,
   },
};
use sunbird_sdk::Event;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "showDms",
      title = "Typing in DMs",
      description = "List friends typing to you or in group DMs",
      default = true
   )]
   dms:     bool,
   #[setting(
      key = "showServers",
      title = "Typing on servers",
      description = "List friends typing in server channels",
      default = true
   )]
   servers: bool,
   #[setting(
      key = "maxShown",
      title = "Names shown",
      description = "How many friends the panel names before it says how many more",
      default = 3.0
   )]
   most:    f64,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Ready,
   Guild,
   Friend,
   Unfriend,
   Typing,
   Message,
   Tick,
}

#[derive(Default)]
struct State {
   typing: Typing,
   guilds: HashMap<u64, String>,
   panel:  Option<UserPanel>,
   hooks:  Vec<Subscription>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
   static TICKING: Cell<bool> = const { Cell::new(false) };
}

fn id(json: &Value, key: &str) -> Option<u64> {
   json.get(key).and_then(|inner| inner.unsigned())
}

fn text(json: &Value, key: &str) -> Option<String> {
   json.get(key)?.text().filter(|text| !text.is_empty())
}

fn user_name(user: &Value) -> Option<String> {
   text(user, "global_name").or_else(|| text(user, "username"))
}

fn member_name(member: &Value) -> Option<String> {
   text(member, "nick").or_else(|| member.get("user").and_then(|user| user_name(&user)))
}

fn items(json: &Value, key: &str) -> Vec<Value> {
   json.get(key)
      .filter(|list| list.kind() == Kind::Array)
      .map(|list| list.items())
      .unwrap_or_default()
}

impl State {
   fn friend(&mut self, json: &Value) {
      let Some(user) = id(json, "id").or_else(|| id(json, "user_id")) else {
         return;
      };
      if id(json, "type") != Some(1) {
         self.typing.unfriend(user);
         return;
      }
      let name = text(json, "nickname")
         .or_else(|| json.get("user").and_then(|user| user_name(&user)));
      self.typing.befriend(user, name);
   }

   fn guild(&mut self, json: &Value) {
      let name = json
         .get("properties")
         .and_then(|inner| text(&inner, "name"))
         .or_else(|| text(json, "name"));
      if let (Some(guild), Some(name)) = (id(json, "id"), name) {
         self.guilds.insert(guild, name);
      }
   }

   fn draw(&mut self) {
      #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
      let most = Options::load().most.clamp(1.0, 20.0) as usize;
      let Some((title, subtitle)) = self.typing.panel(most) else {
         if let Some(panel) = &self.panel {
            panel.update(None);
         }
         return;
      };
      let panel = Panel { image: None, title, subtitle, progress: None, buttons: Vec::new() };
      match &self.panel {
         Some(shown) => shown.update(Some(&panel)),
         None => self.panel = add_user_panel(Some(&panel)).ok(),
      }
   }
}

fn start_ticking() {
   if !TICKING.replace(true) {
      defer(Hook::Tick.into(), 0);
   }
}

struct TypingFriends;

#[sunbird_sdk::plugin(
   settings: Options,
   tags: Hook,
   grants: [gateway],
   description: "Lists the friends typing right now in a small panel above your account",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for TypingFriends {
   async fn init() -> Result<(), String> {
      let all = || Filter { channel: None, guild: None, author: None };
      let gateway = |err: GatewayError| err.name().to_owned();
      let hooks = vec![
         subscribe(Hook::Ready.into(), Event::Ready.name(), all()).map_err(gateway)?,
         subscribe(Hook::Guild.into(), Event::GuildCreate.name(), all()).map_err(gateway)?,
         subscribe(Hook::Friend.into(), Event::RelationshipAdd.name(), all()).map_err(gateway)?,
         subscribe(Hook::Friend.into(), Event::RelationshipUpdate.name(), all())
            .map_err(gateway)?,
         subscribe(Hook::Unfriend.into(), Event::RelationshipRemove.name(), all())
            .map_err(gateway)?,
         subscribe(Hook::Typing.into(), Event::TypingStart.name(), all()).map_err(gateway)?,
         subscribe(Hook::Message.into(), Event::MessageCreate.name(), all()).map_err(gateway)?,
      ];
      STATE.with_borrow_mut(|state| state.hooks = hooks);
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, _options: Options) {
      STATE.with_borrow_mut(State::draw);
   }

   async fn gateway_event(tag: Hook, payload: &Payload) {
      let json = payload.json();
      let changed = STATE.with_borrow_mut(|state| match tag {
         Hook::Ready => {
            state.typing.forget_friends();
            for relationship in items(&json, "relationships") {
               state.friend(&relationship);
            }
            for guild in items(&json, "guilds") {
               state.guild(&guild);
            }
            true
         },
         Hook::Guild => {
            state.guild(&json);
            false
         },
         Hook::Friend => {
            state.friend(&json);
            false
         },
         Hook::Unfriend => {
            if let Some(user) = id(&json, "id").or_else(|| id(&json, "user_id")) {
               state.typing.unfriend(user);
            }
            true
         },
         Hook::Typing => {
            let Some(user) = id(&json, "user_id") else {
               return false;
            };
            let options = Options::load();
            let place = match id(&json, "guild_id") {
               Some(_) if !options.servers => return false,
               None if !options.dms => return false,
               Some(guild) => {
                  state.guilds.get(&guild).cloned().unwrap_or_else(|| "a server".to_owned())
               },
               None => "a DM".to_owned(),
            };
            let name = json.get("member").and_then(|member| member_name(&member));
            state.typing.start(user, place, now(), name)
         },
         Hook::Message => payload.author().is_some_and(|author| state.typing.stop(author)),
         Hook::Tick => false,
      });
      if changed {
         STATE.with_borrow_mut(State::draw);
         if matches!(tag, Hook::Typing) {
            start_ticking();
         }
      }
   }

   async fn deferred(_tag: Hook, _id: u64) {
      loop {
         sleep(1000).await;
         let busy = STATE.with_borrow_mut(|state| {
            if state.typing.expire(now()) {
               state.draw();
            }
            state.typing.any()
         });
         if !busy {
            TICKING.set(false);
            return;
         }
      }
   }
}
