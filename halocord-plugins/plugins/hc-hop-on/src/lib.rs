mod logic;

use std::cell::RefCell;

use logic::{
   Blocked,
   Seen,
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
      now,
   },
   json::Value,
   regex::{
      Pattern,
      PatternFlags,
   },
   ui::{
      current_place,
      open_url,
      toast,
   },
};
use sunbird_sdk::Event;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(key = "regex", title = "Regex", description = "Regex to trigger on, matched without caring about case", default = "hop on (?:fortnite|fn)")]
   regex:     String,
   #[setting(
      key = "url",
      title = "URL",
      description = "URL to open",
      default = "com.epicgames.launcher://apps/fn%3A4fe75bbc5a674f4f9b356b5c90567da5%3AFortnite?action=launch&silent=true"
   )]
   url:       String,
   #[setting(key = "skipMine", title = "Skip my messages", description = "Do not open the link for messages you send yourself", default = false)]
   skip_mine: bool,
   #[setting(key = "cooldown", title = "Cooldown", description = "Seconds to wait before opening the link again. 0 opens it every time", default = 0.0)]
   cooldown:  f64,
}

const MESSAGE: u32 = 1;
const READY: u32 = 2;
const RELATION: u32 = 3;
const UNRELATE: u32 = 4;

#[derive(Default)]
struct State {
   hooks:   Vec<Subscription>,
   pattern: Option<Pattern>,
   blocked: Blocked,
   last_ms: Option<u64>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn id(value: &Value) -> Option<u64> {
   value.text().and_then(|text| text.parse().ok()).or_else(|| value.unsigned())
}

fn person(entry: &Value) -> Option<u64> {
   entry
      .get("user_id")
      .as_ref()
      .and_then(id)
      .or_else(|| entry.get("id").as_ref().and_then(id))
      .or_else(|| entry.get("user").and_then(|user| id(&user.get("id")?)))
}

fn kind(entry: &Value) -> Option<u64> {
   entry.get("type").and_then(|kind| kind.unsigned())
}

fn compile(options: &Options) {
   let pattern = match Pattern::parse(&options.regex, PatternFlags::IGNORE_CASE) {
      Ok(pattern) => Some(pattern),
      Err(err) => {
         toast(&format!("Hop On: the regex does not work ({err})"));
         None
      },
   };
   STATE.with_borrow_mut(|state| state.pattern = pattern);
}

struct HopOn;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [gateway],
   description: "Opens a link of your choice when a message in the open channel matches a regex",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
   warning: "Opens the link, by default the Fortnite launcher, whenever someone in the open channel types the trigger",
)]
impl Plugin for HopOn {
   async fn init() -> Result<(), String> {
      let all = || Filter { channel: None, guild: None, author: None };
      let gateway = |err: sunbird::plugin::gateway::GatewayError| err.name().to_owned();
      let mut hooks = Vec::new();
      for (tag, event) in [
         (MESSAGE, Event::MessageCreate.name()),
         (READY, Event::Ready.name()),
         (RELATION, Event::RelationshipAdd.name()),
         (RELATION, Event::RelationshipUpdate.name()),
         (UNRELATE, Event::RelationshipRemove.name()),
      ] {
         hooks.push(subscribe(tag, event, all()).map_err(gateway)?);
      }
      STATE.with_borrow_mut(|state| state.hooks = hooks);
      compile(&Options::load());
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      if key == OptionsKey::Regex {
         compile(&settings);
      }
   }

   async fn gateway_event(tag: u32, payload: &Payload) {
      match tag {
         MESSAGE => {
            let (Some(channel), Some(text)) = (payload.channel(), payload.content()) else {
               return;
            };
            let author = payload.author();
            let options = Options::load();
            let seen = Seen {
               channel,
               open: current_place().channel,
               blocked: author.is_some_and(|author| STATE.with_borrow(|state| state.blocked.has(author))),
               mine: author.is_some() && author == current_user(),
            };
            let now_ms = now();
            let hit = STATE.with_borrow(|state| {
               logic::opens(seen, options.skip_mine, state.last_ms, now_ms, options.cooldown)
                  && state.pattern.as_ref().is_some_and(|pattern| !pattern.find(&text).is_empty())
            });
            if !hit {
               return;
            }
            STATE.with_borrow_mut(|state| state.last_ms = Some(now_ms));
            if let Err(err) = open_url(options.url.trim()) {
               toast(&format!("Hop On: could not open the link ({})", err.name()));
            }
         },
         READY => {
            let json = payload.json();
            let list = json.get("relationships").map(|list| list.items()).unwrap_or_default();
            STATE.with_borrow_mut(|state| {
               state.blocked.reset(list.iter().filter_map(|entry| Some((person(entry)?, kind(entry)?))));
            });
         },
         RELATION | UNRELATE => {
            let json = payload.json();
            if let Some(who) = person(&json) {
               let kind = if tag == UNRELATE { None } else { kind(&json) };
               STATE.with_borrow_mut(|state| state.blocked.set(who, kind));
            }
         },
         _ => {},
      }
   }
}
