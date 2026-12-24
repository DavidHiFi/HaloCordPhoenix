//! NSFW Gate Bypass (TestCord's NSFWGateBypass): the signed-in account reads as a verified adult
//! and nothing is age gated, on this device only.
//!
//! The original masked fields on the user store, made the channel `isNSFW` check answer false
//! and resolved every invite as age verified. Phoenix has no stores to patch, so this rewrites the
//! same fields where they arrive: the user in `READY` and `USER_UPDATE`, the `nsfw` mark on every
//! channel and server in `READY`, `GUILD_CREATE` and channel events, and invite lookups. The
//! original's stage speaker check has no counterpart here (see docs/handoff).

mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::rewrite_handler::Verdict;
use sunbird::plugin::{
   discord::{
      Endpoint,
      Interceptor,
      Method,
      Pattern,
      Request,
      Response,
      Route,
   },
   discord_write::intercept_responses,
   entities::Body,
   gateway::{
      Filter,
      Payload,
      Subscription,
   },
   host::current_user,
   json::Value,
   log::{
      Level,
      write,
   },
   rewrite::intercept,
};
use sunbird_sdk::Event;

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Ready,
   User,
   Guild,
   Channel,
   Invite,
}

#[derive(Default)]
struct State {
   hooks:   Vec<Subscription>,
   invites: Option<Interceptor>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

fn mask_user(user: &Value) {
   for (key, json) in logic::USER_FIELDS {
      user.set(key, json);
   }
   if let Some(flags) = user.get("flags").and_then(|flags| flags.unsigned()) {
      user.set("flags", &logic::masked_flags(flags).to_string());
   }
}

fn open_channel(channel: &Value) {
   if channel.get("nsfw").and_then(|nsfw| nsfw.boolean()) == Some(true) {
      channel.set("nsfw", "false");
   }
}

fn open_marks(holder: &Value) {
   if holder.get("nsfw").is_some() {
      holder.set("nsfw", "false");
   }
   if holder.get("nsfw_level").is_some() {
      holder.set("nsfw_level", "0");
   }
}

/// A server's own mark and its channels', in both the flat and the `properties` shapes.
fn open_guild(guild: &Value) {
   open_marks(guild);
   if let Some(properties) = guild.get("properties") {
      open_marks(&properties);
   }
   for channel in guild.get("channels").map(|channels| channels.items()).unwrap_or_default() {
      open_channel(&channel);
   }
}

struct NsfwGateBypass;

#[sunbird_sdk::plugin(
   platform: "desktop",
   grants: [rewrite, discord_write],
   enabled: false,
   tags: Hook,
   description: "Treats your account as a verified adult and drops the age gate on channels, servers and invites",
   version: "0.1.0",
   author: "HaloCord (from TestCord's NSFWGateBypass by dxrx99 and omaw)",
)]
impl Plugin for NsfwGateBypass {
   async fn init() -> Result<(), String> {
      let all = Filter { channel: None, guild: None, author: None };
      let mut hooks = Vec::new();
      for (hook, event) in [
         (Hook::Ready, Event::Ready.name()),
         (Hook::User, Event::UserUpdate.name()),
         (Hook::Guild, Event::GuildCreate.name()),
         (Hook::Channel, Event::ChannelCreate.name()),
         (Hook::Channel, Event::ChannelUpdate.name()),
      ] {
         match intercept(hook.into(), event, all) {
            Ok(subscription) => hooks.push(subscription),
            Err(err) => write(Level::Warn, &format!("nsfw-gate-bypass: cannot rewrite {event}: {}", err.name())),
         }
      }
      let invites = intercept_responses(Hook::Invite.into(), &Route {
         method:   Some(Method::Get),
         endpoint: Endpoint::Path(Pattern {
            prefix: "/invites/".to_owned(),
            suffix: None,
         }),
      });
      STATE.with_borrow_mut(|state| {
         state.hooks = hooks;
         state.invites = Some(invites);
      });
      Ok(())
   }

   fn rewrite(tag: Hook, payload: &Payload) -> Verdict {
      let json = payload.json();
      match tag {
         Hook::Ready => {
            if let Some(user) = json.get("user") {
               mask_user(&user);
            }
            for guild in json.get("guilds").map(|guilds| guilds.items()).unwrap_or_default() {
               open_guild(&guild);
            }
         },
         Hook::User => {
            let id = json.get("id").and_then(|id| id.text());
            if logic::is_me(id.as_deref(), current_user()) {
               mask_user(&json);
            }
         },
         Hook::Guild => open_guild(&json),
         Hook::Channel => open_channel(&json),
         Hook::Invite => {},
      }
      Verdict::Keep
   }

   async fn discord_rewrite_response(_tag: Hook, _request: Request, status: u16, body: &Body) -> Option<Response> {
      if !(200..300).contains(&status) {
         return None;
      }
      let invite = body.json()?;
      invite.set("is_minimum_age_verified", "true");
      if let Some(guild) = invite.get("guild") {
         open_guild(&guild);
      }
      None
   }
}
