//! Better Forwards: sends a refused forward again as text, stays in the
//! channel after forwarding, forwards into the channel you are in, and
//! forwards only the parts you pick.

mod logic;
mod picker;

use std::cell::RefCell;

use exports::sunbird::plugin::{
   discord_write_handler::RequestVerdict,
   ui_handler::Event as UiEvent,
};
use hcs_logic::json::string;
use logic::{
   Parts,
   Source,
};
use sunbird::plugin::{
   discord::{
      Interceptor,
      Method,
      Request,
      Route,
      observe,
   },
   discord_write::{
      Write,
      WriteMethod,
      intercept_requests,
      send,
   },
   entities::{
      Body,
      Message,
   },
   host::{
      defer,
      now,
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
   tweaks::{
      Held,
      take,
   },
   ui::{
      Action,
      Choice,
      MessageAction,
      Place,
      add_message_action,
      toast,
   },
};
use sunbird_sdk::{
   Api,
   Tweak,
};

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Preface {
   #[choice(value = ">", label = ">")]
   Quote,
   #[choice(value = "-#", label = "-#")]
   Small,
}

impl Preface {
   const fn mark(self) -> &'static str {
      match self {
         Self::Quote => ">",
         Self::Small => "-#",
      }
   }
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "resendOnFail",
      title = "Resend On Fail",
      description = "This will attempt to resend a forwarded message if the forward fails. Could \
                     cause unintentional pings or text spam.",
      default = true
   )]
   resend_on_fail:       bool,
   #[setting(
      key = "forwardPreface",
      title = "Forward Preface",
      description = "What should the forwarded message be prefaced with",
      default = Preface::Quote
   )]
   forward_preface:      Preface,
   #[setting(
      key = "dontFollowForwards",
      title = "Don't Follow Forwards",
      description = "After forwarding a single message, don't jump to it.",
      default = false
   )]
   dont_follow_forwards: bool,
   #[setting(
      key = "selfForward",
      title = "Self Forward",
      description = "Add Forward Here to the message menu, to forward into the channel you are in.",
      default = false
   )]
   self_forward:         bool,
}

const TAG_SEND: u32 = 0;
const TAG_SENT: u32 = 1;
const TAG_RESEND: u32 = 2;
const TAG_HERE: u32 = 3;
const TAG_PARTS: u32 = 4;

/// A forward on its way to Discord.
struct Pending {
   to:      u64,
   channel: u64,
   message: u64,
   parts:   Option<Parts>,
   at:      u64,
   failed:  bool,
}

/// How long an answer to a forward may take.
const WAIT_MS: u64 = 60_000;

thread_local! {
   static HOOKS: RefCell<Vec<Interceptor>> = const { RefCell::new(Vec::new()) };
   static ROWS: RefCell<Vec<Action>> = const { RefCell::new(Vec::new()) };
   static STAY: RefCell<Option<Held>> = const { RefCell::new(None) };
   static PENDING: RefCell<Vec<Pending>> = const { RefCell::new(Vec::new()) };
}

fn id_of(value: &Value) -> Option<u64> {
   value.unsigned().or_else(|| value.text()?.parse().ok())
}

/// The channel and message a forward points at.
fn forwarded(json: &Value) -> Option<(u64, u64)> {
   let reference = json.get("message_reference")?;
   if reference.get("type")?.unsigned()? != 1 {
      return None;
   }
   Some((id_of(&reference.get("channel_id")?)?, id_of(&reference.get("message_id")?)?))
}

fn rows() -> Result<(), String> {
   let row = |tag: u32, label: &str| {
      let action = MessageAction {
         row:         Choice { label: label.to_owned(), icon: None, danger: false },
         priority:    0,
         conditional: true,
         children:    Vec::new(),
      };
      add_message_action(tag, &action).map_err(|err| format!("{label}: {}", err.name()))
   };
   ROWS.set(vec![row(TAG_HERE, "Forward Here")?, row(TAG_PARTS, "Choose What to Forward")?]);
   Ok(())
}

fn stay(on: bool) {
   if !on {
      STAY.set(None);
      return;
   }
   if STAY.with_borrow(Option::is_some) {
      return;
   }
   match take(Tweak::StayAfterForward.name()) {
      Ok(held) => STAY.set(Some(held)),
      Err(err) => write(Level::Warn, &format!("hc-better-forwards: stay after forward: {}", err.name())),
   }
}

/// The message as the client keeps it, or the one inside it when it is a
/// forward itself.
async fn source(channel: u64, message: u64) -> Option<Source> {
   let query = "SELECT CAST(v AS TEXT) FROM messages WHERE k = ?";
   let key = format!("{channel:020}:{message:020}");
   let rows = sql(query.to_owned(), vec![key]).await.ok()?;
   let Cell::Text(text) = rows.rows.into_iter().next()?.into_iter().next()? else {
      return None;
   };
   let json = Value::parse(&text)?;
   let inner = json
      .get("message_snapshots")
      .and_then(|list| list.items().into_iter().next()?.get("message"));
   let json = inner.unwrap_or(json);
   let attachments = json.get("attachments").map(|list| list.items()).unwrap_or_default();
   Some(Source {
      channel,
      content: json.get("content").and_then(|content| content.text()).unwrap_or_default(),
      attachments: attachments
         .iter()
         .filter_map(|file| Some((id_of(&file.get("id")?)?, file.get("url")?.text()?)))
         .collect(),
   })
}

async fn post(channel: u64, body: String) -> bool {
   let request = Write {
      method: WriteMethod::Post,
      path:   format!("/channels/{channel}/messages"),
      body:   Some(body),
   };
   matches!(send(request).await, Ok(reply) if (200..300).contains(&reply.status))
}

async fn resend(pending: Pending) {
   let Some(source) = source(pending.channel, pending.message).await else {
      write(Level::Warn, "hc-better-forwards: the forwarded message is not in the client's cache");
      toast("Couldn't resend that forward.");
      return;
   };
   let preface = Options::load().forward_preface.mark();
   for (text, nonce) in logic::fallback(&source, preface, pending.parts.as_ref()).iter().zip(now()..) {
      let body = format!("{{\"content\":{},\"nonce\":\"{nonce}\"}}", string(text));
      if !post(pending.to, body).await {
         toast("Couldn't resend that forward.");
         return;
      }
   }
}

struct BetterForwards;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway, discord_read, discord_write],
   description: "Sends a refused forward again as text, and lets you stay in the channel, forward here or pick the parts",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for BetterForwards {
   async fn init() -> Result<(), String> {
      let route = Route { method: Some(Method::Post), endpoint: Api::Messages.into() };
      HOOKS.set(vec![intercept_requests(TAG_SEND, &route), observe(TAG_SENT, &route)]);
      stay(Options::load().dont_follow_forwards);
      rows()
   }

   async fn setting_changed(_key: OptionsKey, options: Options) {
      stay(options.dont_follow_forwards);
   }

   fn discord_request(_tag: u32, request: Request, body: &Body) -> RequestVerdict {
      let found = body.json().and_then(|json| forwarded(&json));
      let (Some(to), Some((channel, message))) = (request.channel, found) else {
         return RequestVerdict::Keep;
      };
      let at = now();
      let parts = picker::chosen(message, at);
      let limited = parts.as_ref().and_then(|parts| logic::limited(&body.text()?, parts));
      PENDING.with_borrow_mut(|pending| {
         pending.retain(|each| at.saturating_sub(each.at) < WAIT_MS);
         pending.push(Pending { to, channel, message, parts, at, failed: false });
      });
      limited.map_or(RequestVerdict::Keep, RequestVerdict::Replace)
   }

   async fn discord_response(_tag: u32, request: Request, status: u16, body: &Body) {
      let Some(to) = request.channel else {
         return;
      };
      if PENDING.with_borrow(|pending| pending.iter().all(|each| each.to != to)) {
         return;
      }
      if (200..300).contains(&status) {
         let Some((_, message)) = body.json().and_then(|json| forwarded(&json)) else {
            return;
         };
         PENDING.with_borrow_mut(|pending| pending.retain(|each| each.to != to || each.message != message));
         return;
      }
      let on = Options::load().resend_on_fail;
      // Discord asks again by itself after a rate limit.
      if status == 429 {
         return;
      }
      PENDING.with_borrow_mut(|pending| {
         if let Some(at) = pending.iter().position(|each| each.to == to && !each.failed) {
            if on {
               pending[at].failed = true;
            } else {
               pending.remove(at);
            }
         }
      });
      if on {
         defer(TAG_RESEND, to);
      }
   }

   async fn deferred(_tag: u32, to: u64) {
      let failed = PENDING.with_borrow_mut(|pending| {
         let at = pending.iter().position(|each| each.to == to && each.failed)?;
         Some(pending.remove(at))
      });
      if let Some(failed) = failed {
         resend(failed).await;
      }
   }

   fn action_visible(tag: u32, message: &Message) -> bool {
      match tag {
         TAG_HERE => Options::load().self_forward,
         TAG_PARTS => picker::has_parts(message),
         _ => false,
      }
   }

   async fn message_action(tag: u32, _child: Option<u32>, message: &Message) {
      if tag == TAG_PARTS {
         picker::open(message);
         return;
      }
      let (Some(channel), Some(id)) = (message.channel(), message.id()) else {
         return;
      };
      if !post(channel, logic::forward(message.guild(), channel, id, now())).await {
         toast("Couldn't forward that message.");
      }
   }

   async fn ui_event(tag: u32, event: UiEvent, _place: Place) {
      picker::event(tag, &event);
   }
}
