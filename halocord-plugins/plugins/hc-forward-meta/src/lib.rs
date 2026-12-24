mod logic;

use std::{
   cell::RefCell,
   collections::{
      HashMap,
      HashSet,
   },
};

use logic::{
   Forward,
   Shown,
};
use sunbird::plugin::{
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::defer,
   stores::{
      Cell,
      sql,
   },
   ui::{
      Decorator,
      Piece,
      Rendered,
      decorate,
   },
};
use sunbird_sdk::{
   Decoration,
   Event,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(key = "showGuild", title = "Show server", description = "Show the server the message came from", default = true)]
   guild:   bool,
   #[setting(key = "showChannel", title = "Show channel", description = "Show the channel the message came from", default = true)]
   channel: bool,
   #[setting(
      key = "showTime",
      title = "Show time",
      description = "Always show when the message was sent, even if Discord hides it",
      default = true
   )]
   time:    bool,
}

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {
   Line,
   MessageCreate,
   MessageUpdate,
}

#[derive(sunbird_sdk::FromJson)]
struct Reference {
   #[json(rename = "type")]
   kind:       Option<u64>,
   message_id: Option<u64>,
   channel_id: Option<u64>,
   guild_id:   Option<u64>,
}

#[derive(sunbird_sdk::FromJson)]
struct Message {
   message_reference: Option<Reference>,
}

/// Discord's reference type for a forward.
const FORWARD: u64 = 1;

impl Message {
   fn forward(&self) -> Option<Forward> {
      let reference = self.message_reference.as_ref()?;
      if reference.kind != Some(FORWARD) {
         return None;
      }
      Some(Forward {
         guild:   reference.guild_id,
         channel: reference.channel_id?,
         message: reference.message_id?,
      })
   }
}

#[derive(Default)]
struct State {
   /// Each message seen, and where it was forwarded from (`None` for a normal message).
   forwards: HashMap<u64, Option<Forward>>,
   /// Server names read from the cache.
   guilds:   HashMap<u64, String>,
   /// Messages whose cache rows were asked for already.
   read:     HashSet<u64>,
   /// Servers whose names were asked for already.
   asked:    HashSet<u64>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
   static LINE: RefCell<Option<Decorator>> = const { RefCell::new(None) };
   static SUBSCRIPTIONS: RefCell<Vec<Subscription>> = const { RefCell::new(Vec::new()) };
}

/// Keeps memory flat in long sessions; dropped entries are read again when shown.
const MAX_REMEMBERED: usize = 4000;

fn remember(id: u64, forward: Option<Forward>) {
   STATE.with_borrow_mut(|state| {
      if state.forwards.len() >= MAX_REMEMBERED {
         state.forwards.clear();
         state.read.clear();
      }
      state.forwards.insert(id, forward);
   });
}

async fn first_text(query: &str, key: String) -> Option<String> {
   let rows = sql(query.to_owned(), vec![key]).await.ok()?;
   match rows.rows.into_iter().next()?.into_iter().next()? {
      Cell::Text(text) => Some(text),
      Cell::Blob(bytes) => String::from_utf8(bytes).ok(),
      _ => None,
   }
}

/// Reads message `id` from the client's cache, then the source server's name.
async fn read_cache(id: u64) {
   if !STATE.with_borrow(|state| state.forwards.contains_key(&id)) {
      let query = "SELECT CAST(v AS TEXT) FROM messages WHERE k LIKE ? LIMIT 1";
      let Some(text) = first_text(query, format!("%:{id:020}")).await else {
         return;
      };
      remember(id, Message::parse(&text).and_then(|message| message.forward()));
   }
   let Some(guild) = STATE.with_borrow(|state| {
      let guild = state.forwards.get(&id).copied().flatten()?.guild?;
      (!state.guilds.contains_key(&guild)).then_some(guild)
   }) else {
      return;
   };
   let query = "SELECT COALESCE(json_extract(CAST(v AS TEXT), '$.name'), \
                json_extract(CAST(v AS TEXT), '$.properties.name')) FROM guilds WHERE k = ? LIMIT 1";
   if let Some(name) = first_text(query, format!("{guild:020}")).await {
      STATE.with_borrow_mut(|state| state.guilds.insert(guild, name));
   }
}

fn redraw(id: Option<u64>) {
   LINE.with_borrow(|line| {
      if let Some(line) = line {
         line.invalidate(id);
      }
   });
}

struct ForwardMeta;

#[sunbird_sdk::plugin(
   settings: Options,
   tags: Hook,
   grants: [gateway],
   description: "Add the origin server, channel and time to forwarded messages",
   version: "0.1.1",
   author: "DavidHiFi",
)]
impl Plugin for ForwardMeta {
   async fn init() -> Result<(), String> {
      let all = Filter {
         channel: None,
         guild:   None,
         author:  None,
      };
      SUBSCRIPTIONS.set(vec![
         subscribe(Hook::MessageCreate.into(), Event::MessageCreate.name(), all)?,
         subscribe(Hook::MessageUpdate.into(), Event::MessageUpdate.name(), all)?,
      ]);
      let line = decorate(Hook::Line.into(), Decoration::MessageContentMarkup.name(), 0)
         .map_err(|err| err.name().to_owned())?;
      LINE.set(Some(line));
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, _settings: Options) {
      redraw(None);
   }

   async fn gateway_event(tag: Hook, payload: &Payload) {
      if matches!(tag, Hook::Line) {
         return;
      }
      let (Some(id), Some(message)) = (payload.id(), Message::from_json(payload.json())) else {
         return;
      };
      // An edit without a reference says nothing about forwarding; keep what we know.
      if matches!(tag, Hook::MessageUpdate) && message.message_reference.is_none() {
         return;
      }
      remember(id, message.forward());
   }

   fn render(_tag: Hook, id: u64) -> Option<Rendered> {
      let (forward, name) = STATE.with_borrow_mut(|state| {
         let Some(known) = state.forwards.get(&id).copied() else {
            if state.read.insert(id) {
               defer(Hook::Line.into(), id);
            }
            return (None, None);
         };
         let name = known.and_then(|forward| state.guilds.get(&forward.guild?).cloned());
         if let Some(forward) = known
            && let Some(guild) = forward.guild
            && name.is_none()
            && state.asked.insert(guild)
         {
            defer(Hook::Line.into(), id);
         }
         (known, name)
      });
      let forward = forward?;
      let options = Options::load();
      let shown = Shown {
         guild:   options.guild,
         channel: options.channel,
         time:    options.time,
      };
      let text = logic::line(forward, name.as_deref(), &shown)?;
      Some(Rendered {
         pieces: vec![Piece {
            text,
            color: None,
            icons: Vec::new(),
         }],
         tint:   None,
      })
   }

   async fn deferred(_tag: Hook, id: u64) {
      read_cache(id).await;
      if STATE.with_borrow(|state| state.forwards.get(&id).copied().flatten().is_some()) {
         redraw(Some(id));
      }
   }
}
