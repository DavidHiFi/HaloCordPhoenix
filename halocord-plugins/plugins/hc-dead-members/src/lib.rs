mod logic;

use std::{
   cell::RefCell,
   collections::{
      HashMap,
      HashSet,
   },
};

use logic::Standing;
use sunbird::plugin::{
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::defer,
   log::{
      Level,
      write,
   },
   rewrite::{
      LocalOverride,
      rename_user,
   },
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

const RED: u32 = 0xFFED_4245;

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Style {
   #[choice(value = "strikethrough", label = "Strikethrough")]
   Strikethrough,
   #[choice(value = "badge", label = "Badge")]
   Badge,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(key = "indicatorStyle", title = "How to indicate dead members", description = "Cross the name out, or put a red cross beside it", default = Style::Strikethrough)]
   style: Style,
}

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {
   Header,
   MessageCreate,
   MemberAdd,
   MemberRemove,
}

#[derive(sunbird_sdk::FromJson)]
struct User {
   id:          Option<u64>,
   global_name: Option<String>,
   username:    Option<String>,
}

#[derive(sunbird_sdk::FromJson)]
struct Message {
   author:     Option<User>,
   channel_id: Option<u64>,
   guild_id:   Option<u64>,
   webhook_id: Option<u64>,
}

#[derive(sunbird_sdk::FromJson)]
struct MemberEvent {
   guild_id: Option<u64>,
   user:     Option<User>,
}

/// Who wrote a message, and where.
#[derive(Clone, Copy)]
struct Author {
   user:  u64,
   /// `None` for DMs and webhooks: nothing to mark.
   guild: Option<u64>,
}

#[derive(Default)]
struct State {
   authors: HashMap<u64, Author>,
   /// `(guild, user)` to whether they are still in it.
   members: HashMap<(u64, u64), bool>,
   /// Messages whose cache rows were asked for already.
   read:    HashSet<u64>,
   /// The name a person shows with no server nickname left.
   names:   HashMap<u64, String>,
   /// Crossed-out names on screen, by `(guild, user)`. `None` while one is being put up.
   struck:  HashMap<(u64, u64), Option<LocalOverride>>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
   static HEADER: RefCell<Option<Decorator>> = const { RefCell::new(None) };
   static SUBSCRIPTIONS: RefCell<Vec<Subscription>> = const { RefCell::new(Vec::new()) };
}

/// Keeps memory flat in long sessions; dropped entries are read again when shown.
const MAX_REMEMBERED: usize = 6000;

fn author_of(message: &Message, guild: Option<u64>) -> Option<Author> {
   let author = message.author.as_ref()?;
   Some(Author {
      user:  author.id?,
      guild: if message.webhook_id.is_some() { None } else { guild.or(message.guild_id) },
   })
}

/// Keeps the name of whoever wrote `message`.
fn remember_name(message: &Message) {
   let Some(author) = &message.author else { return };
   let name = author.global_name.as_ref().or(author.username.as_ref());
   if let (Some(id), Some(name)) = (author.id, name) {
      STATE.with_borrow_mut(|state| state.names.insert(id, name.clone()));
   }
}

/// Crosses out the name of someone who left, where the setting asks for it.
async fn strike(guild: u64, user: u64) {
   if Options::load().style != Style::Strikethrough {
      return;
   }
   let name = STATE.with_borrow_mut(|state| {
      if state.members.get(&(guild, user)) != Some(&false) || state.struck.contains_key(&(guild, user)) {
         return None;
      }
      let name = state.names.get(&user).map(|name| logic::struck(name))?;
      state.struck.insert((guild, user), None);
      Some(name)
   });
   let Some(name) = name else { return };
   let held = rename_user(user, Some(guild), name).await;
   STATE.with_borrow_mut(|state| match held {
      // Back in the server, or restyled, while the name was going up: let it drop.
      Ok(held) => {
         if state.members.get(&(guild, user)) == Some(&false)
            && let Some(slot) = state.struck.get_mut(&(guild, user))
         {
            *slot = Some(held);
         }
      },
      Err(err) => {
         state.struck.remove(&(guild, user));
         write(Level::Info, &format!("hc-dead-members: name: {err}"));
      },
   });
}

fn remember(id: u64, author: Author) {
   STATE.with_borrow_mut(|state| {
      if state.authors.len() >= MAX_REMEMBERED {
         state.authors.clear();
         state.members.clear();
         state.read.clear();
         state.names.clear();
      }
      state.authors.insert(id, author);
   });
}

async fn first_text(query: &str, key: String) -> Option<String> {
   let rows = sql(query.to_owned(), vec![key]).await.ok()?;
   match rows.rows.into_iter().next()?.into_iter().next()? {
      Cell::Text(text) => Some(text),
      Cell::Blob(bytes) => String::from_utf8(bytes).ok(),
      Cell::Integer(number) => Some(number.to_string()),
      _ => None,
   }
}

/// Reads the message, its channel's server, and the author's member row from the cache.
/// Member keys are `guild:user`, both zero-padded to 20 digits.
async fn read_cache(id: u64) {
   if !STATE.with_borrow(|state| state.authors.contains_key(&id)) {
      let query = "SELECT CAST(v AS TEXT) FROM messages WHERE k LIKE ? LIMIT 1";
      let Some(message) = first_text(query, format!("%:{id:020}")).await.and_then(|text| Message::parse(&text))
      else {
         return;
      };
      let mut guild = message.guild_id;
      if guild.is_none()
         && let Some(channel) = message.channel_id
      {
         let query = "SELECT json_extract(CAST(v AS TEXT), '$.guild_id') FROM channels WHERE k LIKE ? LIMIT 1";
         guild = first_text(query, format!("%:{channel:020}"))
            .await
            .and_then(|text| text.trim_matches('"').parse().ok());
      }
      let Some(author) = author_of(&message, guild) else {
         return;
      };
      remember(id, author);
      remember_name(&message);
   }
   let Some(Author {
      user,
      guild: Some(guild),
      ..
   }) = STATE.with_borrow(|state| state.authors.get(&id).copied())
   else {
      return;
   };
   if STATE.with_borrow(|state| state.members.contains_key(&(guild, user))) {
      strike(guild, user).await;
      return;
   }
   // Only judge servers the client knows; a missing server row says nothing about the person.
   let known = first_text("SELECT k FROM guilds WHERE k = ? LIMIT 1", format!("{guild:020}"))
      .await
      .is_some();
   if !known {
      return;
   }
   let member = first_text("SELECT k FROM members WHERE k = ? LIMIT 1", format!("{guild:020}:{user:020}"))
      .await
      .is_some();
   STATE.with_borrow_mut(|state| state.members.insert((guild, user), member));
   if !member {
      strike(guild, user).await;
   }
}

fn standing(state: &State, author: Author) -> Standing {
   let Some(guild) = author.guild else {
      return Standing::Stays;
   };
   match state.members.get(&(guild, author.user)) {
      Some(true) => Standing::Stays,
      Some(false) => Standing::Left,
      None => Standing::Unknown,
   }
}

fn redraw(id: Option<u64>) {
   HEADER.with_borrow(|header| {
      if let Some(header) = header {
         header.invalidate(id);
      }
   });
}

struct DeadMembers;

#[sunbird_sdk::plugin(
   settings: Options,
   tags: Hook,
   grants: [gateway, rewrite],
   description: "Shows when the sender of a message has left the guild",
   version: "0.1.2",
   author: "DavidHiFi",
)]
impl Plugin for DeadMembers {
   async fn init() -> Result<(), String> {
      let all = Filter {
         channel: None,
         guild:   None,
         author:  None,
      };
      SUBSCRIPTIONS.set(vec![
         subscribe(Hook::MessageCreate.into(), Event::MessageCreate.name(), all)?,
         subscribe(Hook::MemberAdd.into(), "GUILD_MEMBER_ADD", all)?,
         subscribe(Hook::MemberRemove.into(), "GUILD_MEMBER_REMOVE", all)?,
      ]);
      let header = decorate(Hook::Header.into(), Decoration::MessageHeader.name(), 0)
         .map_err(|err| err.name().to_owned())?;
      HEADER.set(Some(header));
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, options: Options) {
      let gone: Vec<(u64, u64)> = STATE.with_borrow_mut(|state| {
         state.struck.clear();
         state.members.iter().filter(|(_, stays)| !**stays).map(|(key, _)| *key).collect()
      });
      redraw(None);
      if options.style == Style::Strikethrough {
         for (guild, user) in gone {
            strike(guild, user).await;
         }
      }
   }

   async fn gateway_event(tag: Hook, payload: &Payload) {
      let json = payload.json();
      match tag {
         Hook::MessageCreate => {
            let (Some(id), Some(message)) = (payload.id(), Message::from_json(json)) else {
               return;
            };
            if let Some(author) = author_of(&message, None) {
               remember(id, author);
               remember_name(&message);
               // Someone sending in a server is in it.
               if let Some(guild) = author.guild {
                  STATE.with_borrow_mut(|state| state.members.insert((guild, author.user), true));
               }
            }
         },
         Hook::MemberAdd | Hook::MemberRemove => {
            let Some(event) = MemberEvent::from_json(json) else {
               return;
            };
            let (Some(guild), Some(user)) = (event.guild_id, event.user.and_then(|user| user.id)) else {
               return;
            };
            let stays = matches!(tag, Hook::MemberAdd);
            STATE.with_borrow_mut(|state| {
               state.members.insert((guild, user), stays);
               if stays {
                  state.struck.remove(&(guild, user));
               }
            });
            if !stays {
               strike(guild, user).await;
            }
            redraw(None);
         },
         Hook::Header => {},
      }
   }

   fn render(_tag: Hook, id: u64) -> Option<Rendered> {
      let now = STATE.with_borrow_mut(|state| {
         let now = state
            .authors
            .get(&id)
            .copied()
            .map_or(Standing::Unknown, |author| standing(state, author));
         if now == Standing::Unknown && state.read.insert(id) {
            defer(Hook::Header.into(), id);
         }
         now
      });
      if Options::load().style != Style::Badge {
         return None;
      }
      let text = logic::mark(now)?;
      Some(Rendered {
         pieces: vec![Piece {
            text,
            color: Some(RED),
            icons: Vec::new(),
         }],
         tint:   None,
      })
   }

   async fn deferred(_tag: Hook, id: u64) {
      read_cache(id).await;
      redraw(Some(id));
   }
}
