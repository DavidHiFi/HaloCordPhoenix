mod logic;

use std::cell::RefCell;

use logic::{
   Room,
   Rooms,
};
use sunbird::plugin::{
   commands::{
      Argument,
      Command,
      Outcome,
      Parameter,
      ParameterKind,
      Suggestion,
      declare,
   },
   gateway::{
      Filter,
      GatewayError,
      Payload,
      Subscription,
      subscribe,
   },
   json::{
      Kind,
      Value,
   },
   types::Place,
   ui::toast,
};
use sunbird_sdk::Event;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "command",
      title = "Command name",
      description = "The name you type after the slash",
      default = "vcsearch"
   )]
   name:  String,
   #[setting(
      key = "maxShown",
      title = "Channels shown",
      description = "How many channels the list shows before it says how many more",
      default = 10.0
   )]
   most:  f64,
   #[setting(
      key = "showEmpty",
      title = "Show empty channels",
      description = "List channels with nobody in them too, after the busy ones",
      default = true
   )]
   empty: bool,
}

/// Voice and stage channel types.
const VOICE: u64 = 2;
const STAGE: u64 = 13;

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Search,
   Ready,
   Supplemental,
   Guild,
   GuildGone,
   Voice,
   Passive,
   Channel,
   ChannelGone,
}

#[derive(Default)]
struct State {
   rooms:   Rooms,
   hooks:   Vec<Subscription>,
   command: Option<Command>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

fn id(json: &Value, key: &str) -> Option<u64> {
   json.get(key)?.unsigned()
}

fn text(json: &Value, key: &str) -> Option<String> {
   json.get(key)?.text().filter(|text| !text.is_empty())
}

fn items(json: &Value, key: &str) -> Vec<Value> {
   json.get(key)
      .filter(|list| list.kind() == Kind::Array)
      .map(|list| list.items())
      .unwrap_or_default()
}

impl State {
   fn channel(&mut self, channel: &Value, guild: Option<u64>) {
      let Some(channel_id) = id(channel, "id") else {
         return;
      };
      let kind = id(channel, "type");
      let guild = id(channel, "guild_id").or(guild);
      let room = match (kind, guild) {
         (Some(kind @ (VOICE | STAGE)), Some(guild)) => Some(Room {
            guild,
            name: text(channel, "name").unwrap_or_default(),
            stage: kind == STAGE,
         }),
         _ => None,
      };
      self.rooms.put(channel_id, room);
   }

   fn seat(&mut self, state: &Value, guild: Option<u64>) {
      if let (Some(guild), Some(user)) = (id(state, "guild_id").or(guild), id(state, "user_id")) {
         self.rooms.sit(guild, user, id(state, "channel_id"));
      }
   }

   fn guild(&mut self, guild: &Value) {
      let Some(guild_id) = id(guild, "id") else {
         return;
      };
      let name = guild
         .get("properties")
         .and_then(|inner| text(&inner, "name"))
         .or_else(|| text(guild, "name"));
      if let Some(name) = name {
         self.rooms.name_guild(guild_id, name);
      }
      for channel in items(guild, "channels") {
         self.channel(&channel, Some(guild_id));
      }
      if guild.get("voice_states").is_some() {
         self.rooms.clear_seats(guild_id);
         for state in items(guild, "voice_states") {
            self.seat(&state, Some(guild_id));
         }
      }
   }

   fn guilds(&mut self, json: &Value) {
      for guild in items(json, "guilds") {
         self.guild(&guild);
      }
   }

   fn passive(&mut self, json: &Value) {
      let guild = id(json, "guild_id");
      for state in items(json, "updated_voice_states") {
         self.seat(&state, guild);
      }
      if let Some(guild) = guild {
         for user in items(json, "removed_voice_states") {
            if let Some(user) = user.unsigned() {
               self.rooms.sit(guild, user, None);
            }
         }
      }
      for channel in items(json, "updated_channels") {
         self.channel(&channel, guild);
      }
   }
}

fn place_command(name: &str) {
   STATE.with_borrow_mut(|state| state.command = None);
   let name: String = name
      .trim()
      .trim_start_matches('/')
      .chars()
      .filter(|letter| letter.is_ascii_alphanumeric() || matches!(letter, '-' | '_'))
      .collect::<String>()
      .to_ascii_lowercase();
   let name = if name.is_empty() { "vcsearch".to_owned() } else { name };
   let about = "Finds voice channels across your servers by name, only shown to you";
   let parameter = Parameter {
      name:        "name".to_owned(),
      description: "Words from the channel or server name. Leave it out for the busiest".to_owned(),
      kind:        ParameterKind::Text,
      required:    false,
   };
   let command = match declare(Hook::Search.into(), &name, about, None, &[parameter]) {
      Ok(command) => command,
      Err(err) => {
         toast(&format!("Voice Channel Search: /{name} is unavailable ({err:?})"));
         return;
      },
   };
   // Phones have no suggestion list and simply run the search with what was typed.
   let _ = command.suggest("name");
   STATE.with_borrow_mut(|state| state.command = Some(command));
}

struct VoiceChannelSearch;

#[sunbird_sdk::plugin(
   settings: Options,
   tags: Hook,
   grants: [gateway],
   description: "Adds /vcsearch, which finds voice channels across your servers, busiest first",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for VoiceChannelSearch {
   async fn init() -> Result<(), String> {
      let all = || Filter { channel: None, guild: None, author: None };
      let gateway = |err: GatewayError| err.name().to_owned();
      let mut hooks = Vec::new();
      for (hook, event) in [
         (Hook::Ready, Event::Ready.name()),
         (Hook::Supplemental, Event::ReadySupplemental.name()),
         (Hook::Guild, Event::GuildCreate.name()),
         (Hook::GuildGone, Event::GuildDelete.name()),
         (Hook::Voice, Event::VoiceStateUpdate.name()),
         (Hook::Passive, Event::PassiveUpdateV2.name()),
         (Hook::Channel, Event::ChannelCreate.name()),
         (Hook::Channel, Event::ChannelUpdate.name()),
         (Hook::ChannelGone, Event::ChannelDelete.name()),
      ] {
         hooks.push(subscribe(hook.into(), event, all()).map_err(gateway)?);
      }
      STATE.with_borrow_mut(|state| state.hooks = hooks);
      place_command(&Options::load().name);
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      if matches!(key, OptionsKey::Name) {
         place_command(&options.name);
      }
   }

   async fn gateway_event(tag: Hook, payload: &Payload) {
      let json = payload.json();
      STATE.with_borrow_mut(|state| match tag {
         Hook::Ready => {
            state.rooms.clear();
            state.guilds(&json);
         },
         Hook::Supplemental => state.guilds(&json),
         Hook::Guild => state.guild(&json),
         Hook::GuildGone => {
            if let Some(guild) = id(&json, "id") {
               state.rooms.forget_guild(guild);
            }
         },
         Hook::Voice => state.seat(&json, None),
         Hook::Passive => state.passive(&json),
         Hook::Channel => state.channel(&json, None),
         Hook::ChannelGone => {
            if let Some(channel) = id(&json, "id") {
               state.rooms.put(channel, None);
            }
         },
         Hook::Search => {},
      });
   }

   async fn command(_tag: Hook, args: String, _place: Place) -> Outcome {
      let options = Options::load();
      #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
      let most = options.most.clamp(1.0, 50.0) as usize;
      let text = STATE.with_borrow(|state| {
         let hits = state.rooms.search(&args, options.empty);
         logic::report(&args, &hits, most)
      });
      Outcome::Reply(text)
   }

   async fn suggestions(
      _tag: Hook,
      _parameter: String,
      typed: String,
      _arguments: Vec<Argument>,
      _place: Place,
   ) -> Vec<Suggestion> {
      let empty = Options::load().empty;
      STATE.with_borrow(|state| {
         state
            .rooms
            .search(&typed, empty)
            .iter()
            .take(25)
            .map(|hit| Suggestion {
               label: logic::suggestion(hit),
               value: format!("{} {}", hit.name, hit.server).trim().to_owned(),
            })
            .collect()
      })
   }
}
