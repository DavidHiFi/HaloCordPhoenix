mod logic;

use std::{
   cell::RefCell,
   collections::{
      HashMap,
      HashSet,
   },
};

use logic::Seen;
use sunbird::plugin::{
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::{
      defer,
      now,
      sleep,
   },
   json::Value,
   storage,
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
   #[setting(
      key = "showInServers",
      title = "Show in server member lists",
      description = "Also show it in server member lists, not only in your DM list",
      default = false
   )]
   servers: bool,
   #[setting(
      key = "persistAcrossRestarts",
      title = "Remember across restarts",
      description = "Keep the times so they stay right after Discord restarts",
      default = true
   )]
   keep:    bool,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Ready,
   Supplemental,
   Presence,
   Channel,
   Draw,
   Tick,
}

const SEEN: &str = "seen";
const MUTED: u32 = 0xFF94_9BA4;
const MINUTE: u32 = 60_000;
/// Times older than this are dropped and not shown, as in the original.
const MAX_AGE: u64 = 7 * 86_400_000;
/// Saves at most this often, so a burst of status changes is one write.
const SAVE_EVERY: u64 = 30_000;
/// The longest list kept; the oldest times go first past it.
const MAX_KEPT: usize = 20_000;

#[derive(Default)]
struct State {
   seen:      HashMap<u64, Seen>,
   dms:       HashSet<u64>,
   dirty:     bool,
   saved_at:  u64,
   hooks:     Vec<Subscription>,
   decorator: Option<Decorator>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn id(json: &Value, key: &str) -> Option<u64> {
   let value = json.get(key)?;
   value.text().and_then(|text| text.parse().ok()).or_else(|| value.unsigned())
}

fn save(state: &mut State, force: bool) {
   if !state.dirty || !Options::load().keep {
      return;
   }
   let at = now();
   if !force && at.saturating_sub(state.saved_at) < SAVE_EVERY {
      return;
   }
   if state.seen.len() > MAX_KEPT {
      let mut times: Vec<u64> = state.seen.values().filter_map(|seen| seen.last_offline).collect();
      times.sort_unstable();
      if let Some(cut) = times.get(times.len().saturating_sub(MAX_KEPT)) {
         let cut = *cut;
         state.seen.retain(|_, seen| seen.last_offline.is_none_or(|at| at >= cut));
      }
   }
   let _ = storage::set(SEEN, &logic::encode(&state.seen));
   state.saved_at = at;
   state.dirty = false;
}

fn status(state: &mut State, user: u64, status: &str) {
   if logic::update(&mut state.seen, user, status, now()) {
      state.dirty = true;
      // Statuses come for everyone in every server; only a name that shows a time redraws.
      if (state.dms.contains(&user) || Options::load().servers)
         && let Some(decorator) = &state.decorator
      {
         decorator.invalidate(Some(user));
      }
   }
}

fn seed(state: &mut State, list: Option<Value>) {
   for presence in list.map(|list| list.items()).unwrap_or_default() {
      let user = id(&presence, "user_id").or_else(|| presence.get("user").and_then(|user| id(&user, "id")));
      if let (Some(user), Some(text)) = (user, presence.get("status").and_then(|status| status.text())) {
         status(state, user, &text);
      }
   }
}

/// DM partners, from a private channel's recipient list.
fn dm(state: &mut State, channel: &Value) {
   if let Some(ids) = channel.get("recipient_ids") {
      state.dms.extend(ids.items().iter().filter_map(|id| id.text()?.parse::<u64>().ok()));
   }
   if let Some(people) = channel.get("recipients") {
      state.dms.extend(people.items().iter().filter_map(|user| id(user, "id")));
   }
}

struct LastOnline;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway],
   description: "Shows how long ago someone went offline, after their name in your DM list",
   version: "0.1.2",
   author: "DavidHiFi",
   tags: Hook,
)]
impl Plugin for LastOnline {
   async fn init() -> Result<(), String> {
      let options = Options::load();
      let mut seen = if options.keep {
         storage::get(SEEN).map(|json| logic::decode(&json)).unwrap_or_default()
      } else {
         HashMap::new()
      };
      logic::prune(&mut seen, now(), MAX_AGE);
      let all = || Filter {
         channel: None,
         guild:   None,
         author:  None,
      };
      let gateway = |err: sunbird::plugin::gateway::GatewayError| err.name().to_owned();
      let mut hooks = Vec::new();
      for (hook, event) in [
         (Hook::Ready, Event::Ready.name()),
         (Hook::Supplemental, Event::ReadySupplemental.name()),
         (Hook::Presence, "PRESENCE_UPDATE"),
         (Hook::Channel, Event::ChannelCreate.name()),
      ] {
         hooks.push(subscribe(hook.into(), event, all()).map_err(gateway)?);
      }
      let decorator = decorate(Hook::Draw.into(), Decoration::MemberName.name(), 0)
         .map_err(|err| format!("member-name: {}", err.name()))?;
      STATE.with_borrow_mut(|state| {
         state.seen = seen;
         state.hooks = hooks;
         state.decorator = Some(decorator);
      });
      // The times count up, so they redraw once a minute.
      defer(Hook::Tick.into(), 0);
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      STATE.with_borrow_mut(|state| {
         if matches!(key, OptionsKey::Keep) {
            if settings.keep {
               state.dirty = true;
               save(state, true);
            } else {
               storage::delete(SEEN);
            }
         }
         if let Some(decorator) = &state.decorator {
            decorator.invalidate(None);
         }
      });
   }

   async fn deferred(tag: Hook, _id: u64) {
      if tag != Hook::Tick {
         return;
      }
      sleep(MINUTE).await;
      STATE.with_borrow_mut(|state| {
         if logic::prune(&mut state.seen, now(), MAX_AGE) {
            state.dirty = true;
         }
         save(state, false);
         if let Some(decorator) = &state.decorator {
            decorator.invalidate(None);
         }
      });
      defer(Hook::Tick.into(), 0);
   }

   async fn gateway_event(tag: Hook, payload: &Payload) {
      let json = payload.json();
      STATE.with_borrow_mut(|state| {
         match tag {
            Hook::Ready => {
               state.dms.clear();
               for channel in json.get("private_channels").map(|list| list.items()).unwrap_or_default() {
                  dm(state, &channel);
               }
               seed(state, json.get("presences"));
            },
            Hook::Supplemental => {
               let merged = json.get("merged_presences");
               seed(state, merged.as_ref().and_then(|merged| merged.get("friends")));
               for list in merged.and_then(|merged| merged.get("guilds")).map(|list| list.items()).unwrap_or_default() {
                  seed(state, Some(list));
               }
            },
            Hook::Presence => {
               let Some(user) = json.get("user").and_then(|user| id(&user, "id")) else {
                  return;
               };
               let text = json.get("status").and_then(|status| status.text()).unwrap_or_else(|| "offline".to_owned());
               status(state, user, &text);
            },
            Hook::Channel => dm(state, &json),
            Hook::Draw | Hook::Tick => {},
         }
         save(state, false);
      });
   }

   fn render(_tag: Hook, user: u64) -> Option<Rendered> {
      let options = Options::load();
      let at = STATE.with_borrow(|state| {
         if !options.servers && !state.dms.contains(&user) {
            return None;
         }
         state.seen.get(&user)?.last_offline
      })?;
      let diff = now().saturating_sub(at);
      if diff > MAX_AGE {
         return None;
      }
      Some(Rendered {
         pieces: vec![Piece {
            text:  logic::ago(diff),
            color: Some(MUTED),
            icons: Vec::new(),
         }],
         tint:   None,
      })
   }
}
