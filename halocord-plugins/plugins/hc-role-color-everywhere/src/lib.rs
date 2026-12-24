//! Role Colour Everywhere: colour whole messages by the author's top role.
//!
//! Ported from Vencord's RoleColorEverywhere, the colour-whole-messages half
//! (its `colorChatMessages` and `messageSaturation` settings). The plugin
//! remembers each message's author colour from the member roles Discord sends
//! with it and the guild's role list in the client cache, then tints the
//! message text at the chosen strength. Recolouring names and mentions needs
//! a host hook Sunbird does not have yet (new:name-recolor), so those settings
//! are not offered here.

mod logic;

use std::{
   cell::RefCell,
   collections::{
      HashMap,
      VecDeque,
   },
};

use sunbird::plugin::{
   discord::{
      Interceptor,
      Method,
      Request,
      Route,
      observe,
   },
   entities::Body,
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   json::Value,
   stores::{
      Cell,
      sql,
   },
   ui::{
      Decorator,
      Rendered,
      decorate,
   },
};
use sunbird_sdk::Decoration;

/// Messages remembered, newest last.
const KEPT: usize = 5000;
/// Channel key suffix lookup: `guild:channel`, both padded to 20 digits.
const CHANNEL_GUILD: &str = "SELECT k FROM channels WHERE k LIKE ?1 LIMIT 1";
/// One guild's roles as JSON.
const GUILD_ROLES: &str = "SELECT json_extract(CAST(v AS TEXT), '$.roles') FROM guilds WHERE k = ?1";

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "colorChatMessages",
      title = "Colour whole messages",
      description = "Colour each message's text by its author's top role colour",
      default = false
   )]
   colour_messages: bool,
   #[setting(
      key = "messageSaturation",
      title = "Colour strength (%)",
      description = "How strong the message colour is, 0 to 100. 0 turns the colour off",
      default = 30.0
   )]
   saturation:      f64,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Loaded,
   Changed,
   Text,
}

#[derive(Default)]
struct State {
   /// Message id to its author's top role colour (0xRRGGBB).
   colours:   HashMap<u64, u32>,
   order:     VecDeque<u64>,
   channels:  HashMap<u64, Option<u64>>,
   roles:     HashMap<u64, Vec<(u64, u32, u64)>>,
   decorator: Option<Decorator>,
   hooks:     Vec<Interceptor>,
   subs:      Vec<Subscription>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

fn cell_text(cell: Option<&Cell>) -> Option<String> {
   match cell {
      Some(Cell::Text(text)) => Some(text.clone()),
      Some(Cell::Blob(bytes)) => String::from_utf8(bytes.clone()).ok(),
      Some(Cell::Integer(n)) => Some(n.to_string()),
      _ => None,
   }
}

fn first_text(rows: &[Vec<Cell>]) -> Option<String> {
   rows.first().and_then(|row| cell_text(row.first()))
}

/// The guild a channel belongs to, from the client cache. Cached either way.
async fn guild_of(channel: u64) -> Option<u64> {
   if let Some(guild) = STATE.with_borrow(|state| state.channels.get(&channel).copied()) {
      return guild;
   }
   let like = format!("%:{}", logic::padded(channel));
   let found = sql(CHANNEL_GUILD.to_owned(), vec![like]).await.ok();
   let guild = found
      .as_ref()
      .and_then(|rows| first_text(&rows.rows))
      .and_then(|key| key.split(':').next()?.trim_start_matches('0').parse::<u64>().ok())
      .filter(|guild| *guild != 0);
   STATE.with_borrow_mut(|state| {
      state.channels.insert(channel, guild);
   });
   guild
}

/// A guild's roles as (id, colour, position), from the client cache.
async fn roles_of(guild: u64) -> Vec<(u64, u32, u64)> {
   if let Some(roles) = STATE.with_borrow(|state| state.roles.get(&guild).cloned()) {
      return roles;
   }
   let mut roles = Vec::new();
   if let Ok(found) = sql(GUILD_ROLES.to_owned(), vec![logic::padded(guild)]).await
      && let Some(text) = first_text(&found.rows)
      && let Some(list) = Value::parse(&text)
   {
      for role in list.items() {
         let Some(id) = role.get("id").and_then(|id| id.unsigned()) else {
            continue;
         };
         let colour = role
            .get("colors")
            .and_then(|colors| colors.get("primary_color").and_then(|c| c.unsigned()))
            .or_else(|| role.get("color").and_then(|c| c.unsigned()))
            .unwrap_or(0);
         let colour32 = (colour & 0xFFFF_FFFF) as u32;
         let position = role
            .get("position")
            .and_then(|p| p.unsigned())
            .unwrap_or(0);
         roles.push((id, colour32, position));
      }
   }
   STATE.with_borrow_mut(|state| {
      state.roles.insert(guild, roles.clone());
   });
   roles
}

/// Remembers `json`'s author colour under its message id.
async fn record(json: &Value) {
   let Some(id) = json.get("id").and_then(|id| id.unsigned()) else {
      return;
   };
   let Some(member) = json.get("member") else { return };
   let held: Vec<u64> = member
      .get("roles")
      .map(|roles| {
         roles
            .items()
            .iter()
            .filter_map(|role| role.unsigned())
            .collect()
      })
      .unwrap_or_default();
   if held.is_empty() {
      return;
   }
   let guild = match json.get("guild_id").and_then(|guild| guild.unsigned()) {
      Some(guild) => Some(guild),
      None => match json.get("channel_id").and_then(|channel| channel.unsigned()) {
         Some(channel) => guild_of(channel).await,
         None => None,
      },
   };
   let Some(guild) = guild else { return };
   let roles = roles_of(guild).await;
   let Some(colour) = logic::top_colour(&held, &roles) else {
      return;
   };
   let changed = STATE.with_borrow_mut(|state| {
      if state.colours.get(&id) == Some(&colour) {
         return false;
      }
      if state.colours.insert(id, colour).is_none() {
         state.order.push_back(id);
         while state.order.len() > KEPT {
            if let Some(oldest) = state.order.pop_front() {
               state.colours.remove(&oldest);
            }
         }
      }
      true
   });
   if changed {
      redraw(Some(id));
   }
}

fn redraw(id: Option<u64>) {
   STATE.with_borrow(|state| {
      if let Some(decorator) = &state.decorator {
         decorator.invalidate(id);
      }
   });
}

struct RoleColourEverywhere;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   tags: Hook,
   grants: [gateway, discord_read],
   description: "Colour whole messages by the author's top role colour, at the strength you pick",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for RoleColourEverywhere {
   async fn init() -> Result<(), String> {
      let get = |endpoint: sunbird_sdk::Api| Route {
         method:   Some(Method::Get),
         endpoint: endpoint.into(),
      };
      let hooks = vec![
         observe(Hook::Loaded.into(), &get(sunbird_sdk::Api::Messages)),
         observe(Hook::Loaded.into(), &get(sunbird_sdk::Api::Message)),
      ];
      let all = Filter {
         channel: None,
         guild:   None,
         author:  None,
      };
      let subs = vec![
         subscribe(Hook::Changed.into(), "MESSAGE_CREATE", all).map_err(|err| format!("{err:?}"))?,
         subscribe(Hook::Changed.into(), "MESSAGE_UPDATE", all).map_err(|err| format!("{err:?}"))?,
      ];
      let decorator = decorate(Hook::Text.into(), Decoration::MessageText.name(), 0)
         .map_err(|err| err.name().to_owned())?;
      STATE.with_borrow_mut(|state| {
         state.hooks = hooks;
         state.subs = subs;
         state.decorator = Some(decorator);
      });
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, _options: Options) {
      redraw(None);
   }

   async fn discord_response(_tag: Hook, _request: Request, status: u16, body: &Body) {
      if !(200..300).contains(&status) {
         return;
      }
      for message in body.messages() {
         record(&message.json()).await;
      }
   }

   async fn gateway_event(tag: Hook, payload: &Payload) {
      if tag == Hook::Changed {
         record(&payload.json()).await;
      }
   }

   fn render(_tag: Hook, id: u64) -> Option<Rendered> {
      let options = Options::load();
      if !options.colour_messages {
         return None;
      }
      let strength = logic::alpha(options.saturation);
      if strength == 0 {
         return None;
      }
      let rgb = STATE.with_borrow(|state| state.colours.get(&id).copied())?;
      Some(Rendered {
         pieces: Vec::new(),
         tint:   Some(logic::argb(rgb, strength)),
      })
   }
}
