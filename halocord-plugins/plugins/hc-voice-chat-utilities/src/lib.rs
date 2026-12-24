mod logic;
mod tracker;

use std::cell::RefCell;

use logic::Tool;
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
      sleep,
   },
   ui::{
      Action,
      Choice,
      MenuTarget,
      MessageAction,
      add_menu_action,
      choose,
      insert_composer,
      toast,
   },
};
use tracker::{
   EVENTS,
   Tracker,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "waitAfter",
      title = "Actions before a pause",
      description = "How many people to change before waiting, so Discord does not rate limit you \
                     (1 to 20)",
      default = 5.0
   )]
   wait_after:   f64,
   #[setting(
      key = "waitSeconds",
      title = "Pause length",
      description = "Seconds to wait between batches (1 to 10)",
      default = 2.0
   )]
   wait_seconds: f64,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Ready,
   Supplemental,
   Guild,
   GuildGone,
   Voice,
   Passive,
   ChannelNew,
   ChannelChanged,
   ChannelGone,
   Menu,
}

const READS: [Hook; 9] = [
   Hook::Ready,
   Hook::Supplemental,
   Hook::Guild,
   Hook::GuildGone,
   Hook::Voice,
   Hook::Passive,
   Hook::ChannelNew,
   Hook::ChannelChanged,
   Hook::ChannelGone,
];

#[derive(Default)]
struct State {
   tracker: Tracker,
   /// Set while a batch runs, so a second press cannot start another.
   busy:    bool,
   hooks:   Vec<Subscription>,
   row:     Option<Action>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

/// Patches each member with `body` in turn, pausing as the settings say.
async fn patch_all(guild: u64, users: Vec<u64>, body: &str) {
   let options = Options::load();
   let pause = logic::pause_ms(options.wait_seconds);
   let mut failed = 0;
   for (index, &user) in users.iter().enumerate() {
      let write = Write {
         method: WriteMethod::Patch,
         path:   format!("/guilds/{guild}/members/{user}"),
         body:   Some(body.to_owned()),
      };
      match send(write).await {
         Ok(response) if response.status < 300 => {},
         _ => failed += 1,
      }
      if logic::pause_after(index, users.len(), options.wait_after) {
         sleep(pause).await;
      }
   }
   if failed > 0 {
      toast(&format!(
         "Voice Tools: {failed} of {} changes failed",
         users.len()
      ));
   }
}

async fn run(tool: Tool, channel: u64) {
   let me = current_user();
   let (guild, users, siblings) = STATE.with_borrow(|state| {
      (
         state.tracker.rooms.get(&channel).map(|room| room.guild),
         state.tracker.seats.users(channel),
         state.tracker.siblings(channel),
      )
   });
   let Some(guild) = guild else {
      return;
   };
   match tool {
      Tool::Mention => {
         if let Some(text) = logic::mentions(&users, me)
            && let Err(err) = insert_composer(&text)
         {
            toast(&format!("Voice Tools: {}", err.name()));
         }
      },
      Tool::Patch(body) => {
         let others = users.into_iter().filter(|&user| Some(user) != me).collect();
         patch_all(guild, others, body).await;
      },
      Tool::Move => {
         if siblings.is_empty() {
            toast("Voice Tools: no other voice channel to move to");
            return;
         }
         let rows = siblings
            .iter()
            .map(|(_, name)| {
               Choice {
                  label:  name.clone(),
                  icon:   None,
                  danger: false,
               }
            })
            .collect();
         let Some(pick) = choose(Some("Move all".to_owned()), None, rows).await else {
            return;
         };
         let Some(&(target, _)) = siblings.get(pick as usize) else {
            return;
         };
         patch_all(guild, users, &logic::move_body(target)).await;
      },
   }
}

struct VoiceChatUtilities;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   tags: Hook,
   grants: [gateway, discord_write],
   enabled: false,
   description: "Adds Voice Tools to a voice channel's right-click menu: mention, mute, deafen, \
                 move or disconnect everyone in it at once",
   warning: "Changes other people's voice state on the server. Needs the Mute, Deafen and Move \
             Members permissions there",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for VoiceChatUtilities {
   async fn init() -> Result<(), String> {
      let mut hooks = Vec::with_capacity(EVENTS.len());
      for (hook, event) in READS.into_iter().zip(EVENTS) {
         let filter = Filter {
            channel: None,
            guild:   None,
            author:  None,
         };
         hooks.push(subscribe(hook.into(), event, filter).map_err(|err| err.name().to_owned())?);
      }
      let action = MessageAction {
         row:         Choice {
            label:  "Voice Tools".to_owned(),
            icon:   None,
            danger: false,
         },
         priority:    0,
         conditional: true,
         children:    logic::ROWS
            .iter()
            .map(|label| {
               Choice {
                  label:  (*label).to_owned(),
                  icon:   None,
                  danger: false,
               }
            })
            .collect(),
      };
      let row = add_menu_action(Hook::Menu.into(), MenuTarget::Channel, &action)
         .map_err(|err| format!("channel menu: {}", err.name()))?;
      STATE.with_borrow_mut(|state| {
         state.hooks = hooks;
         state.row = Some(row);
      });
      Ok(())
   }

   async fn gateway_event(tag: Hook, payload: &Payload) {
      let Some(index) = READS.iter().position(|&read| read == tag) else {
         return;
      };
      let json = payload.json();
      STATE.with_borrow_mut(|state| state.tracker.read(index, &json));
   }

   fn menu_action_visible(_tag: Hook, _target: MenuTarget, channel: u64) -> bool {
      STATE.with_borrow(|state| {
         state.tracker.rooms.contains_key(&channel)
            && !state.tracker.seats.users(channel).is_empty()
      })
   }

   async fn menu_action(_tag: Hook, child: Option<u32>, _target: MenuTarget, channel: u64) {
      let Some(tool) = child.and_then(logic::tool) else {
         return;
      };
      if STATE.with_borrow_mut(|state| std::mem::replace(&mut state.busy, true)) {
         toast("Voice Tools: still working on the last one");
         return;
      }
      run(tool, channel).await;
      STATE.with_borrow_mut(|state| state.busy = false);
   }
}
