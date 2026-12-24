//! Better Bios: when someone joined this server, on their menu.
//!
//! The TestCord plugin drew Discord's Member Since line inside the profile
//! popout. Phoenix profiles have no plugin slot on desktop, so this puts the
//! same line on the person's right-click menu instead, like Better Joined
//! Date: the server join date from Discord, and the account date from their
//! id, each with how long ago.

mod logic;

use std::cell::RefCell;

use logic::Clock;
use sunbird::plugin::{
   discord::get,
   host::{
      local_offset,
      now,
   },
   json::Value,
   ui::{
      Action,
      Choice,
      MenuAction,
      MenuTarget,
      add_menu_action,
      current_place,
      notify,
      toast,
   },
};

const ROW: u32 = 10;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "label",
      title = "Row label",
      description = "The row on a person's right-click menu",
      default = "Member since"
   )]
   label:          String,
   #[setting(
      key = "alsoAccountCreated",
      title = "Also show account date",
      description = "Add when their account was made under the join date",
      default = true
   )]
   also_account:   bool,
   #[setting(
      key = "hours24",
      title = "24-hour clock",
      description = "Write the time as 16:05 instead of 4:05 pm",
      default = false
   )]
   hours24:        bool,
   #[setting(
      key = "seconds",
      title = "Show seconds",
      description = "Add the seconds to the time",
      default = true
   )]
   seconds:        bool,
   #[setting(
      key = "weekday",
      title = "Show the weekday",
      description = "Start the date with the day of the week",
      default = false
   )]
   weekday:        bool,
}

thread_local! {
   static ROW_HANDLE: RefCell<Option<Action>> = const { RefCell::new(None) };
}

fn clock(options: &Options) -> Clock {
   Clock { hours24: options.hours24, seconds: options.seconds, weekday: options.weekday }
}

/// When `user` joined `guild`, from Discord's member record.
async fn joined_at(guild: u64, user: u64) -> Option<u64> {
   let response = get(format!("/guilds/{guild}/members/{user}")).await.ok()?;
   if response.status != 200 {
      return None;
   }
   let json = Value::parse(&response.body)?;
   json.get("joined_at")
      .and_then(|stamp| stamp.text())
      .and_then(|stamp| logic::parse_stamp(&stamp))
}

struct BetterBios;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [discord_read],
   description: "Shows when someone joined this server from their right-click menu",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for BetterBios {
   async fn init() -> Result<(), String> {
      let options = Options::load();
      let row = MenuAction {
         row:         Choice { label: options.label.clone(), icon: None, danger: false },
         priority:    0,
         conditional: false,
         children:    Vec::new(),
      };
      let placed = match add_menu_action(ROW, MenuTarget::User, &row) {
         Ok(placed) => Some(placed),
         Err(err) => {
            toast(&format!("Better Bios: no person menu row here ({})", err.name()));
            None
         },
      };
      ROW_HANDLE.set(placed);
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      if matches!(key, OptionsKey::Label) {
         let row = MenuAction {
            row:         Choice { label: options.label.clone(), icon: None, danger: false },
            priority:    0,
            conditional: false,
            children:    Vec::new(),
         };
         if let Ok(placed) = add_menu_action(ROW, MenuTarget::User, &row) {
            ROW_HANDLE.set(Some(placed));
         }
      }
   }

   async fn menu_action(_tag: u32, _child: Option<u32>, _target: MenuTarget, id: u64) {
      let options = Options::load();
      let guild = current_place().guild;
      let joined = match guild {
         Some(guild) => joined_at(guild, id).await,
         None => None,
      };
      let text = logic::lines(
         &options.label,
         joined.or_else(|| guild.is_none().then(|| logic::created(id))),
         id,
         now(),
         i64::from(local_offset(now()).unwrap_or(0)),
         clock(&options),
         options.also_account,
      );
      if text.is_empty() {
         toast("Better Bios: could not read a join date here");
         return;
      }
      notify("Better Bios", Some(&text), false);
   }
}
