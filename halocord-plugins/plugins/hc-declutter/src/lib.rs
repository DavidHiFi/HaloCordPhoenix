//! Declutter (Equicord's Declutter by Leon135, prism, Kyuuhachi and SomeAspy): less profile flair
//! and fewer shop rows.
//!
//! Profile flair is taken out of user and member data on this device as it arrives and as
//! messages, search, pins and profiles load: avatar decorations, nameplates, profile effects,
//! profile frames, clan tags and styled names, each with its own switch. The server boost bar
//! above the channel list is switched off in each server's data the same way. The Shop and Quests
//! rows, the Gift button, the Orbs wallet in the account popout and tooltips are hidden with the
//! client's own hide switch. Nothing is sent to Discord.
//!
//! Switches from the original this client gives no way to do yet:
//! - Library and Family Center rows above DMs: `tweaks.hide` knows only the DM list's `dm.nitro`,
//!   `dm.shop` and `dm.quests` rows, and the Library row has no view type of its own in this
//!   build (only `library_row::Download`); it needs a `dm.library` and a `dm.family` row id.
//! - Billing settings: the settings sidebar has no hide id per page, and hiding `BillingPage`
//!   would leave an empty page behind its sidebar entry.
//! - Unavailable emoji picker categories: the picker call only unlocks emoji; there is no
//!   picker-section filter.
//! - Menus next to Mute and Deafen, account popout badges, the invisible warning and always
//!   showing the username in the member list: none of them is a separate view type in this
//!   build, and `ui.decorate` has no member-row place.

mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::rewrite_handler;
use sunbird::plugin::{
   discord::{
      Interceptor,
      Method,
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
   json::{
      Kind,
      Value,
   },
   log::{
      Level,
      write,
   },
   rewrite::intercept,
   tweaks::{
      Held,
      hide,
   },
};
use sunbird_sdk::{
   Api,
   Event,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "removeAvatarDecoration",
      title = "Remove avatar decorations",
      description = "Remove avatar decorations.",
      default = false
   )]
   decoration:  bool,
   #[setting(
      key = "removeNameplate",
      title = "Remove nameplates",
      description = "Remove nameplates.",
      default = true
   )]
   nameplate:   bool,
   #[setting(
      key = "removeProfileEffect",
      title = "Remove profile effects",
      description = "Remove profile animation effects on open.",
      default = true
   )]
   effect:      bool,
   #[setting(
      key = "removeProfileFrame",
      title = "Remove profile frames",
      description = "Remove profile frames.",
      default = true
   )]
   frame:       bool,
   #[setting(
      key = "removeClanTag",
      title = "Remove clan tags",
      description = "Remove clan tags.",
      default = true
   )]
   clan:        bool,
   #[setting(
      key = "removeDisplayNameStyles",
      title = "Remove display name styles",
      description = "Remove animated/styled display names in the member list.",
      default = true
   )]
   name_styles: bool,
   #[setting(
      key = "keepOwn",
      title = "Keep mine",
      description = "Leave your own profile as it is.",
      default = false
   )]
   keep_own:    bool,
   #[setting(
      key = "removeShopAboveDms",
      title = "Remove the Shop row",
      description = "Remove shops above DMs list.",
      default = false
   )]
   shop:        bool,
   #[setting(
      key = "removeQuestsAboveDms",
      title = "Remove the Quests row",
      description = "Remove quests above DMs list.",
      default = false
   )]
   quests:      bool,
   #[setting(
      key = "removeServerBoostInfo",
      title = "Remove server boost info",
      description = "Remove server boost info above channel list.",
      default = true
   )]
   boost:       bool,
   #[setting(
      key = "removeGiftButton",
      title = "Remove the Gift button",
      description = "Remove gift button.",
      default = true
   )]
   gift:        bool,
   #[setting(
      key = "removeButtonTooltips",
      title = "Remove tooltips",
      description = "Remove button tooltips. In this client that is every tooltip.",
      default = false
   )]
   tooltips:    bool,
   #[setting(
      key = "removeAccountPopoutOrbs",
      title = "Remove Orbs from the account popout",
      description = "Remove orbs from the account popout.",
      default = false
   )]
   orbs:        bool,
}

impl Options {
   const fn switches(&self) -> logic::Switches {
      logic::Switches {
         decoration:  self.decoration,
         nameplate:   self.nameplate,
         effect:      self.effect,
         frame:       self.frame,
         clan:        self.clan,
         name_styles: self.name_styles,
         shop:        self.shop,
         quests:      self.quests,
         gift:        self.gift,
         orbs:        self.orbs,
         tooltips:    self.tooltips,
      }
   }
}

/// Events that carry users, members or servers.
const EVENTS: [&str; 19] = [
   Event::Ready.name(),
   Event::ReadySupplemental.name(),
   "INITIAL_GUILD",
   Event::GuildCreate.name(),
   "GUILD_UPDATE",
   Event::MessageCreate.name(),
   Event::MessageUpdate.name(),
   "GUILD_MEMBER_ADD",
   Event::GuildMemberUpdate.name(),
   "GUILD_MEMBERS_CHUNK",
   "GUILD_MEMBER_LIST_UPDATE",
   Event::PresenceUpdate.name(),
   "PRESENCES_REPLACE",
   "THREAD_MEMBERS_UPDATE",
   Event::UserUpdate.name(),
   Event::ChannelCreate.name(),
   Event::RelationshipAdd.name(),
   Event::RelationshipUpdate.name(),
   Event::VoiceStateUpdate.name(),
];

/// The server field behind the boost bar above the channel list.
const BOOST_BAR: &str = "premium_progress_bar_enabled";

#[derive(Default)]
struct State {
   hooks:    Vec<Subscription>,
   watchers: Vec<Interceptor>,
   held:     Vec<(&'static str, Held)>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

/// Turns the boost bar off in a server object, at its top or under `properties`.
fn boost_off(server: &Value) {
   if server.get(BOOST_BAR).and_then(|on| on.boolean()) == Some(true) {
      server.set(BOOST_BAR, "false");
   }
   if let Some(properties) = server.get("properties").filter(|value| value.kind() == Kind::Object)
      && properties.get(BOOST_BAR).and_then(|on| on.boolean()) == Some(true)
      && properties.set(BOOST_BAR, "false")
   {
      server.set("properties", &properties.to_text());
   }
}

/// Takes the switched-on flair out of everything in `json`.
fn strip(json: &Value, options: &Options) {
   let keys = logic::keys(options.switches());
   if !keys.is_empty() {
      let keep = if options.keep_own { current_user() } else { None };
      json.remove_deep(&keys, keep);
   }
   if options.boost {
      boost_off(json);
   }
}

/// Holds the hides the switches want and lets go of the rest.
fn sync(options: &Options) {
   let wanted = logic::views(options.switches());
   STATE.with_borrow_mut(|state| {
      state.held.retain(|(id, _)| wanted.contains(id));
      for id in wanted {
         if state.held.iter().any(|(known, _)| *known == id) {
            continue;
         }
         match hide(id) {
            Ok(handle) => state.held.push((id, handle)),
            Err(err) => write(Level::Info, &format!("hc-declutter: {id}: {}", err.name())),
         }
      }
   });
}

struct Declutter;

#[sunbird_sdk::plugin(
   enabled: false,
   platform: "desktop",
   settings: Options,
   grants: [rewrite, discord_write],
   description: "Cleans up Discord by removing non-essential UI elements like profile effects, shop tabs, boosts, and more.",
   version: "0.1.0",
   author: "HaloCord (from Equicord's Declutter by Leon135, prism, Kyuuhachi and SomeAspy)",
)]
impl Plugin for Declutter {
   async fn init() -> Result<(), String> {
      let all = Filter { channel: None, guild: None, author: None };
      let hooks = EVENTS
         .into_iter()
         .filter_map(|name| {
            intercept(0, name, all)
               .inspect_err(|err| write(Level::Info, &format!("hc-declutter: {name}: {err:?}")))
               .ok()
         })
         .collect();
      let route = |endpoint: Api| Route { method: Some(Method::Get), endpoint: endpoint.into() };
      let watchers = [Api::Profile, Api::Messages, Api::Message, Api::Search, Api::Pins]
         .into_iter()
         .map(|endpoint| intercept_responses(0, &route(endpoint)))
         .collect();
      STATE.with_borrow_mut(|state| {
         state.hooks = hooks;
         state.watchers = watchers;
      });
      sync(&Options::load());
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, options: Options) {
      sync(&options);
   }

   fn rewrite(_tag: u32, payload: &Payload) -> rewrite_handler::Verdict {
      strip(&payload.json(), &Options::load());
      rewrite_handler::Verdict::Keep
   }

   async fn discord_rewrite_response(_tag: u32, _request: Request, status: u16, body: &Body) -> Option<Response> {
      if (200..300).contains(&status)
         && let Some(json) = body.json()
      {
         strip(&json, &Options::load());
      }
      None
   }
}
