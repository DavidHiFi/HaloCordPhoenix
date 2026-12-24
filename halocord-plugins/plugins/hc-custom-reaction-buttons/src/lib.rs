mod logic;

use std::cell::RefCell;

use logic::Emoji;
use sunbird::plugin::{
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   entities::Message,
   host::sleep,
   ui::{
      Action,
      Choice,
      MessageAction,
      add_message_action,
      toast,
   },
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "buttons",
      title = "Reactions",
      description = "Emoji to offer, one per line. Server emoji as <:name:id>, which Copy on an emoji gives you",
      default = "👍\n❤️\n😂\n😮\n😢\n🔥",
      multiline
   )]
   buttons: String,
   #[setting(
      key = "label",
      title = "Menu row label",
      description = "The text of the row on a message's menu",
      default = "Quick React"
   )]
   label:   String,
   #[setting(
      key = "all",
      title = "Offer all at once",
      description = "Add a last row that puts every reaction on the message",
      default = false
   )]
   all:     bool,
}

#[derive(Default)]
struct State {
   row:    Option<Action>,
   emojis: Vec<Emoji>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

fn choice(label: String) -> Choice {
   Choice {
      label,
      icon: None,
      danger: false,
   }
}

fn sync(options: &Options) {
   STATE.with_borrow_mut(|state| state.row = None);
   let emojis = logic::emojis(&options.buttons);
   if emojis.is_empty() {
      STATE.with_borrow_mut(|state| state.emojis.clear());
      return;
   }
   let mut children: Vec<Choice> = emojis.iter().map(|emoji| choice(emoji.label.clone())).collect();
   if options.all && emojis.len() > 1 {
      children.push(choice("All of them".to_owned()));
   }
   let row = MessageAction {
      row: choice(options.label.clone()),
      priority: 0,
      conditional: false,
      children,
   };
   match add_message_action(0, &row) {
      Ok(action) => STATE.with_borrow_mut(|state| {
         state.row = Some(action);
         state.emojis = emojis;
      }),
      Err(err) => toast(&format!("Quick React: could not add the menu row ({})", err.name())),
   }
}

async fn react(channel: u64, message: u64, emoji: &Emoji) -> bool {
   let answer = send(Write {
      method: WriteMethod::Put,
      path:   format!("/channels/{channel}/messages/{message}/reactions/{}/@me", emoji.path),
      body:   None,
   })
   .await;
   matches!(answer, Ok(response) if response.status < 300)
}

struct CustomReactionButtons;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [discord_write],
   enabled: false,
   warning: "This adds reactions as you when you pick one.",
   description: "Adds a Quick React row to a message's menu with your own list of emoji, server emoji included",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for CustomReactionButtons {
   async fn init() -> Result<(), String> {
      sync(&Options::load());
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, settings: Options) {
      sync(&settings);
   }

   async fn message_action(_tag: u32, child: Option<u32>, message: &Message) {
      let (Some(channel), Some(id)) = (message.channel(), message.id()) else {
         return;
      };
      let emojis = STATE.with_borrow(|state| state.emojis.clone());
      let picked: Vec<Emoji> = match child.map(|at| at as usize) {
         Some(at) if at < emojis.len() => vec![emojis[at].clone()],
         Some(_) => emojis,
         None => emojis.into_iter().take(1).collect(),
      };
      let mut failed = 0;
      for (at, emoji) in picked.iter().enumerate() {
         if at > 0 {
            // Discord limits reactions to about four a second.
            sleep(300).await;
         }
         if !react(channel, id, emoji).await {
            failed += 1;
         }
      }
      if failed > 0 {
         toast(&format!("Quick React: {failed} could not be added"));
      }
   }
}
