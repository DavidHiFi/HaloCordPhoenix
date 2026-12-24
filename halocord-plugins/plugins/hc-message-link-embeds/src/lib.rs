mod logic;

use std::{
   cell::RefCell,
   collections::{
      HashMap,
      HashSet,
      VecDeque,
   },
};

use logic::{
   Link,
   Preview,
};
use sunbird::plugin::{
   discord::{
      Interceptor,
      Method,
      Request,
      Route,
      get,
      observe,
   },
   entities::Body,
   gateway::{
      Filter,
      GatewayError,
      Payload,
      Subscription,
      subscribe,
   },
   json::Value,
   log::{
      Level,
      write,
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
use sunbird_sdk::Decoration;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "fetch",
      title = "Load from Discord",
      description = "Ask Discord for a linked message that isn't in the client's cache. Off shows only cached ones",
      default = true
   )]
   fetch:        bool,
   #[setting(
      key = "most",
      title = "Most previews per message",
      description = "Show at most this many linked messages under one message",
      default = 3.0
   )]
   most:         f64,
   #[setting(
      key = "length",
      title = "Longest preview",
      description = "Cut a linked message's text after this many characters",
      default = 400.0
   )]
   length:       f64,
   #[setting(
      key = "showChannel",
      title = "Show the channel",
      description = "Name the channel the linked message is in",
      default = true
   )]
   show_channel: bool,
   #[setting(
      key = "showMissing",
      title = "Say when a link can't load",
      description = "Write a line when a linked message is gone or can't be seen",
      default = false
   )]
   show_missing: bool,
   #[setting(
      key = "allowOnly",
      title = "Only the listed ids",
      description = "On: show previews only for the servers, channels and people listed below. Off: never for them",
      default = false
   )]
   allow_only:   bool,
   #[setting(
      key = "idList",
      title = "Server, channel or user ids",
      description = "Separate with commas",
      default = ""
   )]
   id_list:      String,
}

/// Messages with links kept in memory, newest last.
const KEPT: usize = 3000;
const CACHED: &str =
   "SELECT CAST(v AS TEXT) FROM messages WHERE k = printf('%020d:%020d', ?1, ?2) LIMIT 1";

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {
   /// Messages loaded over the API.
   Loaded,
   /// A message sent or edited.
   Changed,
   /// A message deleted.
   Deleted,
   /// The preview under a message.
   Row,
}

/// A linked message as loaded: its preview and author, or None when it could not be loaded.
type Loaded = Option<(Preview, Option<u64>)>;

#[derive(Default)]
struct State {
   /// The links in each message that has some.
   hosts:    HashMap<u64, Vec<Link>>,
   order:    VecDeque<u64>,
   /// Linked messages by id.
   previews: HashMap<u64, Loaded>,
   pending:  HashSet<u64>,
   row:      Option<Decorator>,
   hooks:    Vec<Interceptor>,
   subs:     Vec<Subscription>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
fn whole(value: f64, low: f64, high: f64, fallback: usize) -> usize {
   if value.is_finite() { value.clamp(low, high) as usize } else { fallback }
}

fn redraw(id: Option<u64>) {
   STATE.with_borrow(|state| {
      if let Some(row) = &state.row {
         row.invalidate(id);
      }
   });
}

fn preview(json: &Value) -> Option<(Preview, Option<u64>)> {
   let author = json.get("author");
   let name = author
      .as_ref()
      .and_then(|author| {
         author
            .get("global_name")
            .and_then(|name| name.text())
            .or_else(|| author.get("username").and_then(|name| name.text()))
      })
      .unwrap_or_else(|| "Someone".to_owned());
   let id = author.and_then(|author| author.get("id")).and_then(|id| id.unsigned());
   let count = |key: &str| json.get(key).map_or(0, |list| list.items().len());
   Some((
      Preview {
         author:      name,
         content:     json.get("content").and_then(|text| text.text()).unwrap_or_default(),
         attachments: count("attachments"),
         embeds:      count("embeds"),
      },
      id,
   ))
}

/// The linked message from the client's cache, or from Discord when the settings allow.
async fn load(link: Link) -> Loaded {
   let args = vec![link.channel.to_string(), link.message.to_string()];
   if let Ok(found) = sql(CACHED.to_owned(), args).await
      && let Some(row) = found.rows.first()
   {
      let text = match row.first() {
         Some(Cell::Text(text)) => Some(text.clone()),
         Some(Cell::Blob(bytes)) => String::from_utf8(bytes.clone()).ok(),
         _ => None,
      };
      if let Some(json) = text.and_then(|text| Value::parse(&text)) {
         return preview(&json);
      }
   }
   if !Options::load().fetch {
      return None;
   }
   let path = format!("/channels/{}/messages?around={}&limit=1", link.channel, link.message);
   let response = match get(path).await {
      Ok(response) => response,
      Err(err) => {
         write(Level::Debug, &format!("could not load a linked message: {err:?}"));
         return None;
      },
   };
   if !(200..300).contains(&response.status) {
      return None;
   }
   let list = Value::parse(&response.body)?;
   let found = list
      .items()
      .into_iter()
      .find(|item| item.get("id").and_then(|id| id.unsigned()) == Some(link.message))?;
   preview(&found)
}

/// Notes the links in message `id` and loads the linked messages not seen yet.
async fn seen(id: u64, text: &str) {
   let options = Options::load();
   let links = logic::links(text, whole(options.most, 1.0, 10.0, 3));
   let wanted: Vec<Link> = STATE.with_borrow_mut(|state| {
      if links.is_empty() {
         if state.hosts.remove(&id).is_some() {
            state.order.retain(|kept| *kept != id);
         }
         return Vec::new();
      }
      if state.hosts.insert(id, links.clone()).is_none() {
         state.order.push_back(id);
         while state.order.len() > KEPT {
            if let Some(old) = state.order.pop_front() {
               state.hosts.remove(&old);
            }
         }
      }
      links
         .into_iter()
         .filter(|link| {
            !state.previews.contains_key(&link.message) && state.pending.insert(link.message)
         })
         .collect()
   });
   redraw(Some(id));
   for link in wanted {
      let loaded = load(link).await;
      STATE.with_borrow_mut(|state| {
         state.pending.remove(&link.message);
         if state.previews.len() >= KEPT {
            state.previews.clear();
         }
         state.previews.insert(link.message, loaded);
      });
      redraw(Some(id));
   }
}

fn forget(id: u64) {
   STATE.with_borrow_mut(|state| {
      if state.hosts.remove(&id).is_some() {
         state.order.retain(|kept| *kept != id);
      }
      state.previews.remove(&id);
   });
   redraw(Some(id));
}

struct MessageLinkEmbeds;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   tags: Hook,
   grants: [gateway, discord_read],
   description: "Shows a preview of the message a Discord message link points to, under the message with the link",
   version: "0.1.1",
   author: "DavidHiFi",
)]
impl Plugin for MessageLinkEmbeds {
   async fn init() -> Result<(), String> {
      let get = |endpoint: sunbird_sdk::Api| Route {
         method:   Some(Method::Get),
         endpoint: endpoint.into(),
      };
      let hooks = vec![
         observe(Hook::Loaded.into(), &get(sunbird_sdk::Api::Messages)),
         observe(Hook::Loaded.into(), &get(sunbird_sdk::Api::Search)),
      ];
      let all = || Filter {
         channel: None,
         guild:   None,
         author:  None,
      };
      let gateway = |err: GatewayError| err.name().to_owned();
      let subs = vec![
         subscribe(Hook::Changed.into(), "MESSAGE_CREATE", all()).map_err(gateway)?,
         subscribe(Hook::Changed.into(), "MESSAGE_UPDATE", all()).map_err(gateway)?,
         subscribe(Hook::Deleted.into(), "MESSAGE_DELETE", all()).map_err(gateway)?,
      ];
      let row = match decorate(Hook::Row.into(), Decoration::MessageContentMarkup.name(), 0) {
         Ok(row) => row,
         Err(_) => decorate(Hook::Row.into(), Decoration::MessageContent.name(), 0)
            .map_err(|err| err.name().to_owned())?,
      };
      STATE.with_borrow_mut(|state| {
         state.hooks = hooks;
         state.subs = subs;
         state.row = Some(row);
      });
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, _settings: Options) {
      if matches!(key, OptionsKey::Fetch) {
         STATE.with_borrow_mut(|state| state.previews.retain(|_, loaded| loaded.is_some()));
      }
      redraw(None);
   }

   async fn discord_response(_tag: Hook, _request: Request, status: u16, body: &Body) {
      if !(200..300).contains(&status) {
         return;
      }
      let found: Vec<(u64, String)> = body
         .messages()
         .iter()
         .filter_map(|message| Some((message.id()?, message.content()?)))
         .filter(|(_, text)| text.contains("/channels/"))
         .collect();
      for (id, text) in found {
         seen(id, &text).await;
      }
   }

   async fn gateway_event(tag: Hook, payload: &Payload) {
      let json = payload.json();
      let Some(id) = json.get("id").and_then(|id| id.unsigned()) else { return };
      match tag {
         Hook::Changed => {
            if let Some(text) = json.get("content").and_then(|text| text.text()) {
               seen(id, &text).await;
            }
         },
         Hook::Deleted => forget(id),
         _ => {},
      }
   }

   fn render(_tag: Hook, id: u64) -> Option<Rendered> {
      let options = Options::load();
      let ids = logic::ids(&options.id_list);
      let length = whole(options.length, 20.0, 4000.0, 400);
      let text = STATE.with_borrow(|state| {
         let links = state.hosts.get(&id)?;
         let parts: Vec<String> = links
            .iter()
            .filter_map(|link| match state.previews.get(&link.message)? {
               Some((preview, author)) => logic::allowed(&ids, options.allow_only, link, *author)
                  .then(|| logic::markup(link, preview, length, options.show_channel)),
               None => options.show_missing.then(|| logic::missing(link)),
            })
            .collect();
         (!parts.is_empty()).then(|| parts.join("\n"))
      })?;
      Some(Rendered {
         pieces: vec![Piece {
            text,
            color: None,
            icons: Vec::new(),
         }],
         tint:   None,
      })
   }
}
