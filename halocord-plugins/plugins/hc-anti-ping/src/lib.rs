//! AntiPing: hides ping badges, sounds and popups on servers.
//!
//! It rewrites each incoming server message before Discord handles it,
//! taking out the @everyone flag, mentions of you and mentions of your roles
//! as the settings say. Friends, whitelisted servers and people, and a snooze
//! you can set with /antiping-snooze let pings through.

mod logic;

use std::{
   cell::RefCell,
   collections::HashMap,
};

use exports::sunbird::plugin::rewrite_handler;
use sunbird::plugin::{
   commands::{
      Argument,
      Command,
      Outcome,
      Parameter,
      ParameterKind,
      Value as CommandValue,
      declare,
   },
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   host::{
      current_user,
      now,
   },
   json::Value,
   log::{
      Level,
      write,
   },
   rewrite::{
      intercept,
      set_raw_json,
   },
   storage,
   stores::{
      Cell,
      sql,
   },
   types::Place,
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

const SNOOZE_KEY: &str = "snoozeUntil";
const GUILD_EXTRA: &str = "guildWhitelist";
const USER_EXTRA: &str = "userWhitelist";
#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Ready,
   RelationshipAdd,
   RelationshipRemove,
   MemberUpdate,
   MessageCreate,
   MessageUpdate,
   MenuUser,
   MenuGuild,
   Snooze,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "suppressEveryone",
      title = "Hide @everyone and @here",
      description = "Take the everyone flag out of server messages",
      default = true
   )]
   everyone:         bool,
   #[setting(
      key = "suppressRoles",
      title = "Hide role pings",
      description = "Take mentions of roles you have out of server messages",
      default = true
   )]
   roles:            bool,
   #[setting(
      key = "suppressDirect",
      title = "Hide direct mentions",
      description = "Take mentions of you out of server messages",
      default = true
   )]
   direct:           bool,
   #[setting(
      key = "friendsBypass",
      title = "Friends always come through",
      description = "Pings from friends stay, whatever the settings above say",
      default = true
   )]
   friends:          bool,
   #[setting(
      key = "guildWhitelist",
      title = "Servers where pings stay",
      description = "Server ids where pings stay visible, split with commas. Right-click a server toggles it too",
      default = "",
      multiline
   )]
   guild_white:      String,
   #[setting(
      key = "userWhitelist",
      title = "People whose pings stay",
      description = "User ids whose pings always come through, split with commas. Right-click a person toggles them too",
      default = "",
      multiline
   )]
   user_white:       String,
}

#[derive(Default)]
struct State {
   friends:  Vec<u64>,
   my_roles: HashMap<u64, Vec<u64>>,
   hooks:    Vec<Subscription>,
   rows:     Vec<Action>,
   _command: Option<Command>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn id(json: &Value, key: &str) -> Option<u64> {
   let value = json.get(key)?;
   value.text().and_then(|text| text.parse().ok()).or_else(|| value.unsigned())
}

fn ids(list: Option<Value>) -> Vec<u64> {
   list.map(|list| list.items())
      .unwrap_or_default()
      .iter()
      .filter_map(|each| each.text().and_then(|text| text.parse().ok()).or_else(|| each.unsigned()))
      .collect()
}

fn stored_ids(key: &str) -> Vec<u64> {
   // Stored as a JSON array of ids; a plain comma list parses the same way.
   storage::get(key).map_or_else(Vec::new, |text| {
      logic::parse_ids(text.trim().trim_start_matches('[').trim_end_matches(']'))
   })
}

fn guild_list(options: &Options) -> Vec<u64> {
   logic::merged(&logic::parse_ids(&options.guild_white), &stored_ids(GUILD_EXTRA))
}

fn user_list(options: &Options) -> Vec<u64> {
   logic::merged(&logic::parse_ids(&options.user_white), &stored_ids(USER_EXTRA))
}

fn snoozing() -> bool {
   storage::get(SNOOZE_KEY)
      .and_then(|text| text.trim().parse::<u64>().ok())
      .is_some_and(|until| now() < until)
}

fn place_rows(state: &mut State) {
   for (tag, target, label) in [
      (Hook::MenuUser, MenuTarget::User, "Always allow their pings"),
      (Hook::MenuGuild, MenuTarget::Guild, "Allow pings on this server"),
   ] {
      let row = MenuAction {
         row:         Choice { label: label.to_owned(), icon: None, danger: false },
         priority:    0,
         conditional: true,
         children:    Vec::new(),
      };
      match add_menu_action(tag.into(), target, &row) {
         Ok(placed) => state.rows.push(placed),
         Err(err) => write(Level::Warn, &format!("AntiPing: no menu row ({})", err.name())),
      }
   }
}

/// Your roles in every server, from the client's own store, learned at READY.
async fn seed_roles(me: u64) {
   let pattern = format!("%:{me:020}");
   let Ok(rows) = sql(
      "SELECT k, CAST(v AS TEXT) FROM members WHERE k LIKE ? LIMIT 1000".to_owned(),
      vec![pattern],
   )
   .await else {
      return;
   };
   let mut roles: HashMap<u64, Vec<u64>> = HashMap::new();
   for row in rows.rows {
      let mut cells = row.into_iter();
      let (Some(Cell::Text(key)), Some(Cell::Text(text))) = (cells.next(), cells.next()) else {
         continue;
      };
      let Some(guild) = key.split(':').next().and_then(|guild| guild.parse::<u64>().ok()) else {
         continue;
      };
      if let Some(member) = Value::parse(&text) {
         roles.insert(guild, ids(member.get("roles")));
      }
   }
   STATE.with_borrow_mut(|state| state.my_roles.extend(roles));
}

struct AntiPing;

#[sunbird_sdk::plugin(
   settings: Options,
   tags: Hook,
   grants: [rewrite, gateway],
   description: "Hides server ping badges and sounds, with whitelists and a snooze",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for AntiPing {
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
         (Hook::MemberUpdate, Event::GuildMemberUpdate.name()),
      ] {
         hooks.push(subscribe(tag.into(), event, all()).map_err(gateway)?);
      }
      for (tag, event) in [
         (Hook::MessageCreate, Event::MessageCreate.name()),
         (Hook::MessageUpdate, Event::MessageUpdate.name()),
      ] {
         hooks.push(intercept(tag.into(), event, all()).map_err(gateway)?);
      }
      STATE.with_borrow_mut(|state| {
         state.hooks = hooks;
         place_rows(state);
      });
      let command = declare(Hook::Snooze.into(), "antiping-snooze", "Snooze AntiPing pings for a number of seconds (0 ends it)", None, &[
         Parameter {
            name:        "seconds".to_owned(),
            description: "Seconds to hide pings for".to_owned(),
            kind:        ParameterKind::Text,
            required:    false,
         },
      ]);
      match command {
         Ok(command) => STATE.with_borrow_mut(|state| state._command = Some(command)),
         Err(err) => write(Level::Warn, &format!("AntiPing: no snooze command ({err:?})")),
      }
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, _settings: Options) {}

   async fn gateway_event(tag: Hook, payload: &Payload) {
      let json = payload.json();
      match tag {
         Hook::Ready => {
            let friends: Vec<u64> = json
               .get("relationships")
               .map(|list| list.items())
               .unwrap_or_default()
               .iter()
               .filter(|each| each.get("type").and_then(|kind| kind.unsigned()) == Some(1))
               .filter_map(|each| {
                  id(each, "user_id").or_else(|| {
                     each.get("user")
                        .and_then(|user| id(&user, "id"))
                  })
               })
               .collect();
            STATE.with_borrow_mut(|state| state.friends = friends);
            if let Some(me) = current_user() {
               seed_roles(me).await;
            }
         },
         Hook::RelationshipAdd => {
            if json.get("type").and_then(|kind| kind.unsigned()) == Some(1)
               && let Some(user) = id(&json, "user_id").or_else(|| {
                  json.get("user")
                     .and_then(|user| id(&user, "id"))
               })
            {
               STATE.with_borrow_mut(|state| {
                  if !state.friends.contains(&user) {
                     state.friends.push(user);
                  }
               });
            }
         },
         Hook::RelationshipRemove => {
            if let Some(user) = id(&json, "user_id").or_else(|| {
               json.get("user")
                  .and_then(|user| id(&user, "id"))
            }) {
               STATE.with_borrow_mut(|state| {
                  state.friends.retain(|friend| *friend != user);
               });
            }
         },
         Hook::MemberUpdate => {
            let me = current_user();
            let author = json.get("user").and_then(|user| id(&user, "id"));
            if author.is_some() && author == me
               && let (Some(guild), roles) = (id(&json, "guild_id"), ids(json.get("roles")))
            {
               STATE.with_borrow_mut(|state| {
                  state.my_roles.insert(guild, roles);
               });
            }
         },
         Hook::MessageCreate | Hook::MessageUpdate | Hook::MenuUser | Hook::MenuGuild | Hook::Snooze => {},
      }
   }

   fn rewrite(_tag: Hook, payload: &Payload) -> rewrite_handler::Verdict {
      let options = Options::load();
      let Some(me) = current_user() else {
         return rewrite_handler::Verdict::Keep;
      };
      let json = payload.json();
      let (Some(guild), Some(author)) = (
         id(&json, "guild_id"),
         json.get("author").and_then(|author| id(&author, "id")),
      ) else {
         return rewrite_handler::Verdict::Keep;
      };
      if author == me {
         return rewrite_handler::Verdict::Keep;
      }
      let friend = options.friends && STATE.with_borrow(|state| state.friends.contains(&author));
      if logic::bypassed(
         guild_list(&options).contains(&guild),
         user_list(&options).contains(&author),
         friend,
         snoozing(),
      ) {
         return rewrite_handler::Verdict::Keep;
      }
      let mut changed = false;
      if options.everyone && json.get("mention_everyone").and_then(|value| value.boolean()) == Some(true) {
         changed |= json.set("mention_everyone", "false");
      }
      if options.direct
         && let Some(mentions) = json.get("mentions")
      {
         let people: Vec<u64> = mentions
            .items()
            .iter()
            .filter_map(|person| id(person, "id"))
            .collect();
         let kept = logic::direct_after(&people, me, true);
         if kept.len() != people.len() {
            let texts: Vec<String> = mentions
               .items()
               .into_iter()
               .filter(|person| id(person, "id").is_some_and(|person_id| person_id != me))
               .map(|person| person.to_text())
               .collect();
            changed |= json.set("mentions", &format!("[{}]", texts.join(",")));
         }
      }
      if options.roles
         && let Some(roles) = json.get("mention_roles")
      {
         let named: Vec<u64> = roles
            .items()
            .iter()
            .filter_map(|role| role.text().and_then(|text| text.parse().ok()).or_else(|| role.unsigned()))
            .collect();
         let mine = STATE.with_borrow(|state| state.my_roles.get(&guild).cloned().unwrap_or_default());
         let kept = logic::roles_after(&named, &mine, true);
         if kept.len() != named.len() {
            let body: Vec<String> = kept.iter().map(|role| format!("\"{role}\"")).collect();
            changed |= json.set("mention_roles", &format!("[{}]", body.join(",")));
         }
      }
      if changed
         && let Err(err) = set_raw_json(payload, &json.to_text())
      {
         write(Level::Warn, &format!("AntiPing: rewriting a message ({err:?})"));
      }
      rewrite_handler::Verdict::Keep
   }

   fn menu_action_visible(tag: Hook, _target: MenuTarget, id: u64) -> bool {
      match tag {
         Hook::MenuUser => current_user().is_some_and(|me| me != id),
         Hook::MenuGuild => true,
         _ => false,
      }
   }

   fn menu_children(tag: Hook, _target: MenuTarget, id: u64) -> Vec<Choice> {
      let options = Options::load();
      let (listed, on, off) = match tag {
         Hook::MenuUser => (
            user_list(&options).contains(&id),
            "Their pings always come through",
            "Pings from them are hidden again",
         ),
         Hook::MenuGuild => (
            guild_list(&options).contains(&id),
            "Pings on this server come through",
            "Pings on this server are hidden again",
         ),
         _ => return Vec::new(),
      };
      vec![Choice {
         label: if listed { off.to_owned() } else { on.to_owned() },
         icon:  None,
         danger: false,
      }]
   }

   async fn menu_action(tag: Hook, _child: Option<u32>, _target: MenuTarget, id: u64) {
      let options = Options::load();
      let (extra, current) = match tag {
         Hook::MenuUser => (USER_EXTRA, stored_ids(USER_EXTRA)),
         Hook::MenuGuild => (GUILD_EXTRA, stored_ids(GUILD_EXTRA)),
         _ => return,
      };
      // A setting can already list it; the stored list only needs the change
      // when the merged view flips, which toggling the stored list does.
      let merged_now = if tag == Hook::MenuUser {
         user_list(&options).contains(&id)
      } else {
         guild_list(&options).contains(&id)
      };
      let (next, added) = if merged_now {
         (current.iter().copied().filter(|each| *each != id).collect::<Vec<u64>>(), false)
      } else {
         logic::toggled(&current, id)
      };
      let _ = storage::set(extra, &format!("[{}]", logic::format_ids(&next)));
      let done = if tag == Hook::MenuUser {
         if added { "Pings from them will come through" } else { "Their pings are hidden again" }
      } else if added {
         "Pings on this server will come through"
      } else {
         "Pings on this server are hidden again"
      };
      toast(&format!("AntiPing: {done}"));
   }

   async fn command_with(_tag: Hook, arguments: Vec<Argument>, _place: Place) -> Outcome {
      let mut seconds: u64 = 0;
      for argument in arguments {
         if argument.name == "seconds"
            && let CommandValue::Text(text) = argument.value
         {
            seconds = text.trim().parse().unwrap_or(0);
         }
      }
      let until = if seconds == 0 { 0 } else { now() + seconds.saturating_mul(1000) };
      let _ = storage::set(SNOOZE_KEY, &until.to_string());
      let text: String = if seconds == 0 {
         "AntiPing: snooze ended".to_owned()
      } else {
         format!("AntiPing: pings hidden for {seconds} seconds")
      };
      toast(&text);
      Outcome::None
   }
}
