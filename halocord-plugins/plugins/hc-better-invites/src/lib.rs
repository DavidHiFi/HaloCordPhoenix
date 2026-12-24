mod logic;

use std::{
   cell::RefCell,
   collections::{
      HashMap,
      HashSet,
   },
};

use logic::{
   Invite,
   Shown,
};
use sunbird::plugin::{
   discord::get,
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   entities::Message,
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
   json::Value,
   stores::{
      Cell,
      sql,
   },
   ui::{
      Action,
      Choice,
      Decorator,
      MessageAction,
      Piece,
      Rendered,
      add_message_action,
      decorate,
      toast,
   },
};
use sunbird_sdk::{
   Decoration,
   Event,
};

#[derive(Clone, Copy, sunbird_sdk::Choice)]
enum TimeStyle {
   #[choice(value = "R", label = "How long from now")]
   Relative,
   #[choice(value = "f", label = "Date and time")]
   Short,
   #[choice(value = "F", label = "Day, date and time")]
   Long,
}

impl TimeStyle {
   const fn letter(self) -> char {
      match self {
         Self::Relative => 'R',
         Self::Short => 'f',
         Self::Long => 'F',
      }
   }
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "showInviter",
      title = "Show who sent it",
      description = "Name the person who made the invite, as a mention you can open",
      default = true
   )]
   inviter: bool,
   #[setting(
      key = "showExpiry",
      title = "Show when it runs out",
      description = "Say when the invite expires, or that it never does",
      default = true
   )]
   expiry:  bool,
   #[setting(key = "timeStyle", title = "Expiry style", description = "How the expiry time is written", default = TimeStyle::Relative)]
   style:   TimeStyle,
   #[setting(
      key = "lurk",
      title = "Preview servers before joining",
      description = "A message menu row on invites to discoverable servers that opens the server as a guest. This joins the server as a lurker on your account, so it starts off",
      default = false
   )]
   lurk:    bool,
}

const LINE: u32 = 1;
const CREATE: u32 = 2;
const UPDATE: u32 = 3;
const LURK: u32 = 4;
/// Keeps memory flat in long sessions; dropped entries are read again when shown.
const MOST_MESSAGES: usize = 4000;
const MOST_INVITES: usize = 512;

#[derive(Default)]
struct State {
   line:     Option<Decorator>,
   lurk:     Option<Action>,
   _events:  Vec<Subscription>,
   /// The invite codes in each message seen.
   messages: HashMap<u64, Vec<String>>,
   /// What each invite says, or none when Discord would not say.
   invites:  HashMap<String, Option<Invite>>,
   /// Messages and codes already asked about.
   asked:    HashSet<u64>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn remember(id: u64, content: &str) {
   STATE.with_borrow_mut(|state| {
      if state.messages.len() >= MOST_MESSAGES {
         state.messages.clear();
         state.asked.clear();
      }
      state.messages.insert(id, logic::codes(content));
   });
}

fn redraw(id: Option<u64>) {
   STATE.with_borrow(|state| {
      if let Some(line) = &state.line {
         line.invalidate(id);
      }
   });
}

fn place_lurk(options: &Options) {
   let lurk = options
      .lurk
      .then(|| {
         add_message_action(LURK, &MessageAction {
            row:         Choice { label: "Preview Server".to_owned(), icon: None, danger: false },
            priority:    0,
            conditional: true,
            children:    Vec::new(),
         })
         .ok()
      })
      .flatten();
   STATE.with_borrow_mut(|state| state.lurk = lurk);
}

async fn first_text(query: &str, key: String) -> Option<String> {
   let rows = sql(query.to_owned(), vec![key]).await.ok()?;
   match rows.rows.into_iter().next()?.into_iter().next()? {
      Cell::Text(text) => Some(text),
      Cell::Blob(bytes) => String::from_utf8(bytes).ok(),
      _ => None,
   }
}

/// What `code` says, asked of Discord once and kept.
async fn invite(code: &str) -> Option<Invite> {
   if let Some(known) = STATE.with_borrow(|state| state.invites.get(code).cloned()) {
      return known;
   }
   let path = format!("/invites/{code}?with_counts=true&with_expiration=true");
   let read = match get(path).await {
      Ok(response) if response.status == 200 => Value::parse(&response.body),
      _ => None,
   };
   let found = read.map(|json| {
      let guild = json.get("guild");
      let id = |value: Option<Value>| value.and_then(|value| value.text()).and_then(|text| text.parse().ok());
      Invite {
         code:         code.to_owned(),
         guild:        id(guild.as_ref().and_then(|guild| guild.get("id"))),
         guild_name:   guild.as_ref().and_then(|guild| guild.get("name")).and_then(|name| name.text()),
         inviter:      id(json.get("inviter").and_then(|inviter| inviter.get("id"))),
         expires:      json.get("expires_at").and_then(|at| at.text()).and_then(|at| logic::unix(&at)),
         discoverable: guild
            .as_ref()
            .and_then(|guild| guild.get("features"))
            .map(|features| features.items())
            .unwrap_or_default()
            .iter()
            .any(|feature| feature.text().as_deref() == Some("DISCOVERABLE")),
      }
   });
   STATE.with_borrow_mut(|state| {
      if state.invites.len() >= MOST_INVITES {
         state.invites.clear();
      }
      state.invites.insert(code.to_owned(), found.clone());
   });
   found
}

/// The codes in message `id`, read from the client's cache when it was not seen arrive.
async fn codes(id: u64) -> Vec<String> {
   if let Some(codes) = STATE.with_borrow(|state| state.messages.get(&id).cloned()) {
      return codes;
   }
   let query = "SELECT json_extract(CAST(v AS TEXT), '$.content') FROM messages WHERE k LIKE ? LIMIT 1";
   let content = first_text(query, format!("%:{id:020}")).await.unwrap_or_default();
   remember(id, &content);
   logic::codes(&content)
}

struct BetterInvites;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [gateway, discord_write],
   description: "Shows who sent an invite and when it expires under the message, and can preview servers before joining",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
   warning: "Previewing a server joins it as a guest (lurker) on your account until you leave or join for real",
)]
impl Plugin for BetterInvites {
   async fn init() -> Result<(), String> {
      let all = Filter { channel: None, guild: None, author: None };
      let events = vec![
         subscribe(CREATE, Event::MessageCreate.name(), all).map_err(|err| format!("{err:?}"))?,
         subscribe(UPDATE, Event::MessageUpdate.name(), all).map_err(|err| format!("{err:?}"))?,
      ];
      let line = decorate(LINE, Decoration::MessageContentMarkup.name(), 0).map_err(|err| err.name().to_owned())?;
      STATE.with_borrow_mut(|state| {
         state._events = events;
         state.line = Some(line);
      });
      place_lurk(&Options::load());
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      if matches!(key, OptionsKey::Lurk) {
         place_lurk(&settings);
      }
      redraw(None);
   }

   async fn gateway_event(tag: u32, payload: &Payload) {
      let (Some(id), Some(content)) = (payload.id(), payload.content()) else {
         return;
      };
      if tag == CREATE || tag == UPDATE {
         remember(id, &content);
      }
   }

   fn render(_tag: u32, id: u64) -> Option<Rendered> {
      let options = Options::load();
      if !options.inviter && !options.expiry {
         return None;
      }
      let lines = STATE.with_borrow_mut(|state| {
         let Some(codes) = state.messages.get(&id) else {
            if state.asked.insert(id) {
               defer(LINE, id);
            }
            return None;
         };
         let mut lines = Vec::new();
         for code in codes {
            match state.invites.get(code) {
               Some(Some(invite)) => lines.push(invite.clone()),
               Some(None) => {},
               None => {
                  if state.asked.insert(id) {
                     defer(LINE, id);
                  }
               },
            }
         }
         Some(lines)
      })?;
      let shown = Shown { inviter: options.inviter, expiry: options.expiry, style: options.style.letter() };
      let me = current_user();
      let text: Vec<String> = lines.iter().filter_map(|invite| logic::line(invite, me, shown)).collect();
      (!text.is_empty()).then(|| {
         Rendered {
            pieces: vec![Piece { text: text.join("\n"), color: None, icons: Vec::new() }],
            tint:   None,
         }
      })
   }

   async fn deferred(_tag: u32, id: u64) {
      for code in codes(id).await {
         invite(&code).await;
      }
      STATE.with_borrow_mut(|state| state.asked.remove(&id));
      redraw(Some(id));
   }

   fn action_visible(_tag: u32, message: &Message) -> bool {
      let codes = message.content().map(|content| logic::codes(&content)).unwrap_or_default();
      STATE.with_borrow(|state| {
         codes
            .iter()
            .any(|code| state.invites.get(code).is_some_and(|invite| invite.as_ref().is_some_and(|invite| invite.discoverable)))
      })
   }

   async fn message_action(_tag: u32, _child: Option<u32>, message: &Message) {
      let codes = message.content().map(|content| logic::codes(&content)).unwrap_or_default();
      for code in codes {
         let Some(found) = invite(&code).await else {
            continue;
         };
         let (Some(guild), true) = (found.guild, found.discoverable) else {
            continue;
         };
         let write = Write {
            method: WriteMethod::Put,
            path:   format!("/guilds/{guild}/members/@me?lurker=true"),
            body:   Some("{}".to_owned()),
         };
         match send(write).await {
            Ok(response) if response.status < 300 => {
               let name = found.guild_name.unwrap_or_else(|| "the server".to_owned());
               toast(&format!("Previewing {name}. It is in your server list until you leave"));
            },
            Ok(response) => toast(&format!("This server cannot be previewed ({})", response.status)),
            Err(err) => toast(&format!("Could not preview: {}", err.name())),
         }
         return;
      }
      toast("No discoverable server in this message");
   }
}
