mod logic;

use std::{
   cell::RefCell,
   collections::HashSet,
};

use exports::sunbird::plugin::rewrite_handler;
use sunbird::plugin::{
   gateway::{
      Filter,
      Payload,
      Subscription,
   },
   rewrite::intercept,
};
use sunbird_sdk::Event;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "mutedUserIds",
      title = "People to silence",
      description = "User ids, separated by commas. Their @mentions stop pinging you and stop adding to server badges. Their messages still show",
      default = ""
   )]
   muted_user_ids: String,
   #[setting(
      key = "everyone",
      title = "Silence @everyone too",
      description = "Also drop @everyone and @here pings from these people",
      default = true
   )]
   everyone:       bool,
   #[setting(
      key = "roles",
      title = "Silence role pings too",
      description = "Also drop role pings from these people",
      default = true
   )]
   roles:          bool,
}

struct State {
   muted: HashSet<u64>,
   _subs: Vec<Subscription>,
}

thread_local! {
   static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

struct SilenceUsers;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [rewrite],
   description: "Stops chosen people's @mentions from pinging you. Their messages and DMs still show",
   version: "0.1.0",
   author: "HaloCord (from Equicord's SilenceUsers by dka)",
   enabled: false,
)]
impl Plugin for SilenceUsers {
   async fn init() -> Result<(), String> {
      let all = Filter {
         channel: None,
         guild:   None,
         author:  None,
      };
      let subs = vec![
         intercept(0, Event::MessageCreate.name(), all).map_err(|err| err.name().to_owned())?,
         intercept(0, Event::MessageUpdate.name(), all).map_err(|err| err.name().to_owned())?,
      ];
      STATE.set(Some(State {
         muted: logic::ids(&Options::load().muted_user_ids),
         _subs: subs,
      }));
      Ok(())
   }

   fn rewrite(_tag: u32, payload: &Payload) -> rewrite_handler::Verdict {
      let silenced = STATE.with_borrow(|state| {
         let (Some(state), Some(author)) = (state, payload.author()) else {
            return false;
         };
         state.muted.contains(&author)
      });
      if silenced {
         let options = Options::load();
         let json = payload.json();
         json.set("mentions", "[]");
         if options.everyone {
            json.set("mention_everyone", "false");
         }
         if options.roles {
            json.set("mention_roles", "[]");
         }
      }
      rewrite_handler::Verdict::Keep
   }

   async fn setting_changed(_key: OptionsKey, options: Options) {
      STATE.with_borrow_mut(|state| {
         if let Some(state) = state {
            state.muted = logic::ids(&options.muted_user_ids);
         }
      });
   }
}
