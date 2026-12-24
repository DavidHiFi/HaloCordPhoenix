//! Client Side Block: hides blocked people's messages on your screen only.
//!
//! The TestCord plugin hid blocked users everywhere it could patch Discord's
//! web page: their messages, the member list, empty role headings, voice
//! channels holding them, and the reply bar over a hidden message. Phoenix
//! plugins can hide a person's messages and typing with the rewrite hook,
//! which is the part this port does, for your blocked list and your own list
//! from the settings or a person's menu. The sidebar, member list and reply
//! bar parts need host hooks Sunbird does not have yet; their settings stay
//! below so saved values carry over, and say so.

mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::rewrite_handler;
use sunbird::plugin::{
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::current_user,
   json::Value,
   log::{
      Level,
      write,
   },
   rewrite::{
      LocalOverride,
      hide_user,
      intercept,
   },
   storage,
   ui::{
      Action,
      Choice,
      MenuAction,
      MenuTarget,
      add_menu_action,
      toast,
   },
};
use sunbird_sdk::Event;

const MANUAL_KEY: &str = "usersToBlock";

/// Discord's relationship type for a block.
const BLOCKED: u64 = 2;

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum ReplyDisplay {
   #[choice(value = "displayText", label = "Text saying a hidden message was replied to")]
   DisplayText,
   #[choice(value = "hideReply", label = "Literally nothing")]
   HideReply,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "hideVc",
      title = "Hide voice channels with blocked people",
      description = "HaloCord keeps this setting for migration. Hiding sidebar entries is currently unavailable",
      default = false
   )]
   hide_vc:              bool,
   #[setting(
      key = "usersToBlock",
      title = "People to hide",
      description = "User ids, split with commas. Right-click a person toggles them too",
      default = "",
      multiline
   )]
   users_to_block:       String,
   #[setting(
      key = "hideBlockedUsers",
      title = "Hide blocked people too",
      description = "Also hide the people you blocked on Discord, not only your own list above",
      default = true
   )]
   hide_blocked:         bool,
   #[setting(
      key = "hideBlockedMessages",
      title = "Hide their messages fully",
      description = "Their messages and typing are hidden on your screen only, like the old NoBlockedMessages plugin",
      default = true
   )]
   hide_messages:        bool,
   #[setting(
      key = "hideEmptyRoles",
      title = "Hide role headings with nobody visible",
      description = "HaloCord keeps this setting for migration. Hiding member list entries is currently unavailable",
      default = true
   )]
   hide_empty_roles:     bool,
   #[setting(
      key = "blockedReplyDisplay",
      title = "When someone replies to a hidden message",
      description = "HaloCord keeps this setting for migration. Hiding reply bars is currently unavailable",
      default = ReplyDisplay::DisplayText
   )]
   reply_display:        ReplyDisplay,
   #[setting(
      key = "guildBlackList",
      title = "Servers turned off",
      description = "Server ids where hiding is off. With a whitelist below, hiding a person's messages only works outside these servers",
      default = "",
      multiline
   )]
   guild_black:          String,
   #[setting(
      key = "guildWhiteList",
      title = "Servers turned on",
      description = "Server ids where hiding is on. Leave empty for everywhere except the servers above",
      default = "",
      multiline
   )]
   guild_white:          String,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Ready,
   RelationshipAdd,
   RelationshipRemove,
   MessageCreate,
   MessageUpdate,
   MenuRow,
}

#[derive(Default)]
struct State {
   blocked:   Vec<u64>,
   overrides: Vec<(u64, LocalOverride)>,
   hooks:     Vec<Subscription>,
   row:       Option<Action>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn id(json: &Value, key: &str) -> Option<u64> {
   let value = json.get(key)?;
   value.text().and_then(|text| text.parse().ok()).or_else(|| value.unsigned())
}

fn stored_manual() -> Vec<u64> {
   storage::get(MANUAL_KEY).map_or_else(Vec::new, |text| logic::parse_ids(&text))
}

fn manual_list(options: &Options) -> Vec<u64> {
   logic::merged(&logic::parse_ids(&options.users_to_block), &stored_manual())
}

fn guild_lists(options: &Options) -> (Vec<u64>, Vec<u64>) {
   (
      logic::parse_ids(&options.guild_black),
      logic::parse_ids(&options.guild_white),
   )
}

/// The people whose messages hide everywhere: your list, plus blocked people
/// when that setting is on. Guild lists are checked per message instead.
fn everywhere(options: &Options, blocked: &[u64]) -> Vec<u64> {
   let manual = manual_list(options);
   if options.hide_blocked {
      logic::merged(blocked, &manual)
   } else {
      manual
   }
}

/// Rebuilds the hide handles: everyone to hide loses their messages and
/// typing until the handle drops. With guild lists set, handles would hide
/// in every server, so the rewrite below drops messages per server instead.
async fn refresh() {
   let options = Options::load();
   let (black, white) = guild_lists(&options);
   STATE.with_borrow_mut(|state| state.overrides.clear());
   if !options.hide_messages || (!black.is_empty() || !white.is_empty()) {
      return;
   }
   let people = STATE.with_borrow(|state| everywhere(&options, &state.blocked));
   let me = current_user();
   for person in people {
      if Some(person) == me {
         continue;
      }
      match hide_user(person).await {
         Ok(kept) => STATE.with_borrow_mut(|state| state.overrides.push((person, kept))),
         Err(err) => write(Level::Warn, &format!("Client Side Block: could not hide {person} ({err})")),
      }
   }
}

struct ClientSideBlock;

#[sunbird_sdk::plugin(
   settings: Options,
   tags: Hook,
   grants: [rewrite, gateway],
   description: "Hides messages from blocked people and your own list, on your screen only",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for ClientSideBlock {
   async fn init() -> Result<(), String> {
      let all = || Filter {
         channel: None,
         guild:   None,
         author:  None,
      };
      let gateway = |err: sunbird::plugin::gateway::GatewayError| err.name().to_owned();
      let mut hooks = Vec::new();
      for (tag, event) in [
         (Hook::Ready, Event::Ready.name()),
         (Hook::RelationshipAdd, Event::RelationshipAdd.name()),
         (Hook::RelationshipRemove, Event::RelationshipRemove.name()),
      ] {
         hooks.push(subscribe(tag.into(), event, all()).map_err(gateway)?);
      }
      for (tag, event) in [
         (Hook::MessageCreate, Event::MessageCreate.name()),
         (Hook::MessageUpdate, Event::MessageUpdate.name()),
      ] {
         hooks.push(intercept(tag.into(), event, all()).map_err(gateway)?);
      }
      let row = MenuAction {
         row:         Choice { label: "Hide this person here".to_owned(), icon: None, danger: false },
         priority:    0,
         conditional: true,
         children:    Vec::new(),
      };
      let placed = match add_menu_action(Hook::MenuRow.into(), MenuTarget::User, &row) {
         Ok(placed) => Some(placed),
         Err(err) => {
            write(Level::Warn, &format!("Client Side Block: no person menu row here ({})", err.name()));
            None
         },
      };
      STATE.with_borrow_mut(|state| {
         state.hooks = hooks;
         state.row = placed;
      });
      // The sidebar and member list settings below wait on fork hooks; say
      // so once in the log instead of pretending they do something.
      let options = Options::load();
      if options.hide_vc || options.hide_empty_roles {
         write(
            Level::Info,
            "Client Side Block: hiding voice channels and empty role headings wait on fork hooks HaloCord does not have yet",
         );
      }
      let _ = options.reply_display;
      Ok(())
   }

   async fn setting_changed(
      key: OptionsKey,
      _settings: Options,
   ) {
      if matches!(
         key,
         OptionsKey::HideBlocked
            | OptionsKey::HideMessages
            | OptionsKey::UsersToBlock
            | OptionsKey::GuildBlack
            | OptionsKey::GuildWhite
      ) {
         refresh().await;
      }
   }

   async fn gateway_event(tag: Hook, payload: &Payload) {
      let json = payload.json();
      match tag {
         Hook::Ready => {
            let blocked: Vec<u64> = json
               .get("relationships")
               .map(|list| list.items())
               .unwrap_or_default()
               .iter()
               .filter(|each| each.get("type").and_then(|kind| kind.unsigned()) == Some(BLOCKED))
               .filter_map(|each| {
                  id(each, "user_id").or_else(|| {
                     each.get("user")
                        .and_then(|user| id(&user, "id"))
                  })
               })
               .collect();
            STATE.with_borrow_mut(|state| state.blocked = blocked);
            refresh().await;
         },
         Hook::RelationshipAdd => {
            if json.get("type").and_then(|kind| kind.unsigned()) == Some(BLOCKED)
               && let Some(user) = id(&json, "user_id").or_else(|| json.get("user").and_then(|user| id(&user, "id")))
            {
               STATE.with_borrow_mut(|state| {
                  if !state.blocked.contains(&user) {
                     state.blocked.push(user);
                  }
               });
               refresh().await;
            }
         },
         Hook::RelationshipRemove => {
            if let Some(user) = id(&json, "id").or_else(|| id(&json, "user_id")) {
               STATE.with_borrow_mut(|state| {
                  state.blocked.retain(|blocked| *blocked != user);
               });
               refresh().await;
            }
         },
         Hook::MessageCreate | Hook::MessageUpdate | Hook::MenuRow => {},
      }
   }

   fn rewrite(_tag: Hook, payload: &Payload) -> rewrite_handler::Verdict {
      let options = Options::load();
      if !options.hide_messages {
         return rewrite_handler::Verdict::Keep;
      }
      let (black, white) = guild_lists(&options);
      // Without guild lists the hide handles do this work, typing included.
      if black.is_empty() && white.is_empty() {
         return rewrite_handler::Verdict::Keep;
      }
      let json = payload.json();
      let (Some(author), guild) = (
         json.get("author").and_then(|author| id(&author, "id")),
         id(&json, "guild_id"),
      ) else {
         return rewrite_handler::Verdict::Keep;
      };
      if Some(author) == current_user() || !logic::guild_applies(guild, &black, &white) {
         return rewrite_handler::Verdict::Keep;
      }
      let blocked = STATE.with_borrow(|state| state.blocked.clone());
      if logic::should_hide(author, &blocked, &manual_list(&options), options.hide_blocked) {
         rewrite_handler::Verdict::Drop
      } else {
         rewrite_handler::Verdict::Keep
      }
   }

   fn menu_action_visible(_tag: Hook, _target: MenuTarget, id: u64) -> bool {
      current_user().is_some_and(|me| me != id)
   }

   fn menu_children(_tag: Hook, _target: MenuTarget, id: u64) -> Vec<Choice> {
      let on = manual_list(&Options::load()).contains(&id);
      vec![Choice {
         label: if on {
            "Stop hiding this person here".to_owned()
         } else {
            "Hide this person here".to_owned()
         },
         icon:  None,
         danger: false,
      }]
   }

   async fn menu_action(_tag: Hook, _child: Option<u32>, _target: MenuTarget, id: u64) {
      let current = stored_manual();
      let (next, added) = if manual_list(&Options::load()).contains(&id) {
         (current.iter().copied().filter(|each| *each != id).collect::<Vec<u64>>(), false)
      } else {
         logic::toggled(&current, id)
      };
      let _ = storage::set(
         MANUAL_KEY,
         &format!(
            "[{}]",
            next.iter().map(u64::to_string).collect::<Vec<_>>().join(",")
         ),
      );
      refresh().await;
      toast(if added {
         "Client Side Block: hiding this person here"
      } else {
         "Client Side Block: no longer hiding this person here"
      });
   }
}
