mod logic;

use std::cell::RefCell;

use sunbird::plugin::{
   discord::get,
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   json::Value,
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

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "label",
      title = "Row label",
      description = "The row on a channel's right-click menu that deletes it",
      default = "Delete Channel Now"
   )]
   label:   String,
   #[setting(
      key = "confirm",
      title = "Ask first",
      description = "Ask before deleting. The original deletes on one click, so this starts off",
      default = false
   )]
   confirm: bool,
   #[setting(key = "toastDone", title = "Say when done", description = "A short note once the channel is gone", default = true)]
   done:    bool,
}

const ROW: u32 = 10;

#[derive(Default)]
struct State {
   row: Option<Action>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn place_row(options: &Options) {
   let row = MenuAction {
      row:         Choice { label: options.label.clone(), icon: None, danger: true },
      priority:    0,
      conditional: false,
      children:    Vec::new(),
   };
   let placed = match add_menu_action(ROW, MenuTarget::Channel, &row) {
      Ok(placed) => Some(placed),
      Err(err) => {
         toast(&format!("Fast Delete Channels: no channel menu row here ({})", err.name()));
         None
      },
   };
   STATE.with_borrow_mut(|state| state.row = placed);
}

/// The channel's name for the question, or nothing when Discord does not say.
async fn name_of(channel: u64) -> Option<String> {
   let response = get(format!("/channels/{channel}")).await.ok()?;
   if response.status != 200 {
      return None;
   }
   Value::parse(&response.body)?.get("name")?.text()
}

struct FastDeleteChannels;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [discord_read, discord_write],
   description: "Delete a channel or thread straight from its right-click menu, with no confirm box",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
   warning: "Deletes the channel for the whole server the moment you press the row, and it cannot be undone",
)]
impl Plugin for FastDeleteChannels {
   async fn init() -> Result<(), String> {
      place_row(&Options::load());
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, settings: Options) {
      STATE.with_borrow_mut(|state| state.row = None);
      place_row(&settings);
   }

   fn menu_action_visible(_tag: u32, target: MenuTarget, _id: u64) -> bool {
      target == MenuTarget::Channel
   }

   fn menu_children(_tag: u32, _target: MenuTarget, _id: u64) -> Vec<Choice> {
      Vec::new()
   }

   async fn menu_action(_tag: u32, _child: Option<u32>, target: MenuTarget, channel: u64) {
      if target != MenuTarget::Channel {
         return;
      }
      let options = Options::load();
      if options.confirm {
         let name = name_of(channel).await;
         let delete = Choice { label: "Delete".to_owned(), icon: None, danger: true };
         let keep = Choice { label: "Keep".to_owned(), icon: None, danger: false };
         let picked = choose(Some(options.label.clone()), Some(logic::question(name.as_deref())), vec![delete, keep]).await;
         if picked != Some(0) {
            return;
         }
      }
      match send(Write { method: WriteMethod::Delete, path: logic::route(channel), body: None }).await {
         Ok(response) if response.status < 300 => {
            if options.done {
               toast("Channel deleted");
            }
         },
         Ok(response) => toast(&format!("Could not delete the channel: {}", logic::refusal(response.status))),
         Err(err) => toast(&format!("Fast Delete Channels: {}", err.name())),
      }
   }
}
