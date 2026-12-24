mod logic;

use std::{
   cell::{
      Cell as Flag,
      RefCell,
   },
   collections::HashMap,
};

use logic::{
   Guild,
   Row,
};
use sunbird::plugin::{
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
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
   log::{
      Level,
      write,
   },
   stores::{
      Cell,
      sql,
   },
   ui::{
      Action,
      Choice,
      MenuAction,
      MenuTarget,
      add_menu_action,
      choose,
      toast,
   },
};
use sunbird_sdk::Event;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "askFirst",
      title = "Ask before changing",
      description = "Show a yes or no box before pausing or resuming a server's invites",
      default = true
   )]
   ask_first:   bool,
   #[setting(
      key = "onlyOwned",
      title = "Only on servers I own",
      description = "Show the row only on servers you own. Turn off to also see it where you \
                     manage the server without owning it; Discord refuses it where you can't",
      default = true
   )]
   only_owned:  bool,
   #[setting(
      key = "showResume",
      title = "Offer resume",
      description = "On a paused server, show a row that lets invites in again",
      default = true
   )]
   show_resume: bool,
   #[setting(
      key = "showToasts",
      title = "Say when it's done",
      description = "Show a short note after invites are paused or resumed",
      default = true
   )]
   show_toasts: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Pause,
   Resume,
   Load,
   GuildCreate,
   GuildUpdate,
}

/// Keeps memory flat; a server dropped here is read from the cache again when its menu opens.
const MAX_GUILDS: usize = 1000;

#[derive(Default)]
struct State {
   guilds:  HashMap<u64, Guild>,
   rows:    Vec<Action>,
   hooks:   Vec<Subscription>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
   static BUSY: Flag<bool> = const { Flag::new(false) };
}

fn remember(id: u64, guild: Guild) {
   STATE.with_borrow_mut(|state| {
      if state.guilds.len() >= MAX_GUILDS && !state.guilds.contains_key(&id) {
         state.guilds.clear();
      }
      state.guilds.insert(id, guild);
   });
}

fn snowflake(value: &Value) -> Option<u64> {
   value.unsigned().or_else(|| value.text().as_deref().and_then(logic::snowflake))
}

/// Reads a server from Discord's JSON, which keeps its fields at the top or under `properties`.
fn parse_guild(json: &Value) -> Option<Guild> {
   let field = |name: &str| {
      json.get(name)
         .or_else(|| json.get("properties").and_then(|properties| properties.get(name)))
   };
   let features = field("features")?
      .items()
      .into_iter()
      .filter_map(|feature| feature.text())
      .collect();
   let owner = field("owner_id").as_ref().and_then(snowflake);
   Some(Guild { features, owner })
}

fn text(cell: Cell) -> Option<String> {
   match cell {
      Cell::Text(text) => Some(text),
      Cell::Blob(bytes) => String::from_utf8(bytes).ok(),
      Cell::Integer(number) => Some(number.to_string()),
      _ => None,
   }
}

/// Reads every server in the client's cache, or just `only`.
async fn load(only: Option<u64>) {
   let (query, args) = match only {
      Some(id) => ("SELECT k, CAST(v AS TEXT) FROM guilds WHERE k = ?", vec![logic::cache_key(id)]),
      None => ("SELECT k, CAST(v AS TEXT) FROM guilds", Vec::new()),
   };
   let rows = match sql(query.to_owned(), args).await {
      Ok(rows) => rows.rows,
      Err(err) => {
         write(Level::Warn, &format!("pause-invites-forever: cache read failed: {err}"));
         return;
      },
   };
   for row in rows {
      let mut cells = row.into_iter();
      let (Some(key), Some(json)) = (cells.next().and_then(text), cells.next().and_then(text)) else {
         continue;
      };
      let (Some(id), Some(guild)) =
         (logic::snowflake(&key), Value::parse(&json).as_ref().and_then(parse_guild))
      else {
         continue;
      };
      remember(id, guild);
   }
}

fn row_for(id: u64) -> Option<Option<Row>> {
   let options = Options::load();
   STATE.with_borrow(|state| {
      state
         .guilds
         .get(&id)
         .map(|guild| logic::row(guild, current_user(), options.only_owned, options.show_resume))
   })
}

async fn confirm(pause: bool) -> bool {
   if !Options::load().ask_first {
      return true;
   }
   let (title, yes, body) = if pause {
      (
         "Pause invites forever?",
         "Pause invites",
         "Nobody can join with an invite until you resume them. This changes the server for \
          everyone.",
      )
   } else {
      ("Resume invites?", "Resume invites", "People can join with invites again.")
   };
   let options = vec![
      Choice {
         label:  yes.to_owned(),
         icon:   None,
         danger: pause,
      },
      Choice {
         label:  "Cancel".to_owned(),
         icon:   None,
         danger: false,
      },
   ];
   choose(Some(title.to_owned()), Some(body.to_owned()), options).await == Some(0)
}

async fn change(id: u64, pause: bool) -> Result<(), String> {
   // Read the server fresh, so the feature list sent is Discord's current one.
   load(Some(id)).await;
   let Some(guild) = STATE.with_borrow(|state| state.guilds.get(&id).cloned()) else {
      return Err("this server is not in Discord's cache yet".to_owned());
   };
   if guild.paused() == pause {
      return Err(if pause { "invites are already paused" } else { "invites are not paused" }.to_owned());
   }
   let features = logic::with_pause(&guild.features, pause);
   let request = Write {
      method: WriteMethod::Patch,
      path:   format!("/guilds/{id}"),
      body:   Some(logic::features_body(&features)),
   };
   match send(request).await {
      Ok(response) if (200..300).contains(&response.status) => {
         remember(id, Guild {
            features,
            owner: guild.owner,
         });
         Ok(())
      },
      Ok(response) if response.status == 403 => Err("you need Manage Server there".to_owned()),
      Ok(response) => Err(format!("Discord answered {}", response.status)),
      Err(err) => Err(format!("{err:?}")),
   }
}

fn menu_row(label: &str, danger: bool) -> MenuAction {
   MenuAction {
      row:         Choice {
         label: label.to_owned(),
         icon: None,
         danger,
      },
      priority:    0,
      conditional: true,
      children:    Vec::new(),
   }
}

struct PauseInvitesForever;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   tags: Hook,
   grants: [gateway, discord_write],
   enabled: false,
   warning: "Changes your server's settings for everyone when you use it",
   description: "Adds Pause Invites Forever to a server's menu, which stops all invites with no end date, as Discord used to allow",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for PauseInvitesForever {
   async fn init() -> Result<(), String> {
      let all = Filter {
         channel: None,
         guild:   None,
         author:  None,
      };
      let mut hooks = vec![subscribe(Hook::GuildCreate.into(), Event::GuildCreate.name(), all)
         .map_err(|err| format!("{err:?}"))?];
      // Not in the SDK's list; a build without it still learns changes from GUILD_CREATE.
      if let Ok(hook) = subscribe(Hook::GuildUpdate.into(), "GUILD_UPDATE", all) {
         hooks.push(hook);
      }
      let rows = vec![
         add_menu_action(Hook::Pause.into(), MenuTarget::Guild, &menu_row(
            "Pause invites forever",
            true,
         ))
         .map_err(|err| format!("{err:?}"))?,
         add_menu_action(Hook::Resume.into(), MenuTarget::Guild, &menu_row(
            "Resume invites",
            false,
         ))
         .map_err(|err| format!("{err:?}"))?,
      ];
      STATE.with_borrow_mut(|state| {
         state.hooks = hooks;
         state.rows = rows;
      });
      defer(Hook::Load.into(), 0);
      Ok(())
   }

   async fn deferred(_tag: Hook, id: u64) {
      load((id != 0).then_some(id)).await;
   }

   async fn gateway_event(_tag: Hook, payload: &Payload) {
      let json = payload.json();
      let id = payload.guild().or_else(|| json.get("id").as_ref().and_then(snowflake));
      if let (Some(id), Some(guild)) = (id, parse_guild(&json)) {
         remember(id, guild);
      }
   }

   fn menu_action_visible(tag: Hook, target: MenuTarget, id: u64) -> bool {
      if target != MenuTarget::Guild {
         return false;
      }
      match row_for(id) {
         Some(row) => row == Some(if tag == Hook::Pause { Row::Pause } else { Row::Resume }),
         None => {
            // Not read yet: read it now, so the next time the menu opens it knows.
            if tag == Hook::Pause {
               defer(Hook::Load.into(), id);
            }
            false
         },
      }
   }

   async fn menu_action(tag: Hook, _child: Option<u32>, _target: MenuTarget, id: u64) {
      let pause = tag == Hook::Pause;
      if BUSY.get() || !confirm(pause).await {
         return;
      }
      BUSY.set(true);
      let result = change(id, pause).await;
      BUSY.set(false);
      match result {
         Ok(()) if Options::load().show_toasts => {
            toast(if pause { "Invites paused with no end date" } else { "Invites resumed" });
         },
         Ok(()) => {},
         Err(reason) => {
            write(Level::Warn, &format!("pause-invites-forever: {reason}"));
            toast(&format!("Couldn't change invites: {reason}"));
         },
      }
   }
}
