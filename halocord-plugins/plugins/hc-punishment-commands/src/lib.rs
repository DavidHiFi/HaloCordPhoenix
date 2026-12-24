mod logic;

use std::cell::RefCell;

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
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   host::current_user,
   types::Place,
   ui::{
      Action,
      Choice,
      MenuAction,
      MenuTarget,
      add_menu_action,
      current_place,
      toast,
   },
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(key = "command", title = "Bot command", description = "The command prefix your moderation bot listens for", default = "+Cg")]
   command:   String,
   #[setting(
      key = "durations",
      title = "Mute lengths",
      description = "The lengths the right-click menu offers, comma separated",
      default = "10m,1h,6h,12h,1d,7d"
   )]
   durations: String,
   #[setting(key = "reason", title = "Reason", description = "Reason added to commands sent from the menu. Leave it empty for none", default = "")]
   reason:    String,
   #[setting(
      key = "guildIds",
      title = "Only in these servers",
      description = "Server ids, comma separated. Leave it empty to offer the menu everywhere",
      default = ""
   )]
   guilds:    String,
   #[setting(
      key = "channelId",
      title = "Send to channel",
      description = "Channel id to send the commands to. Leave it empty to use the channel you are in",
      default = ""
   )]
   channel:   String,
   #[setting(key = "menu", title = "Right-click menu", description = "Show Punish in the menu on people", default = true)]
   menu:      bool,
   #[setting(key = "slash", title = "Slash command", description = "Add /punish, which takes a person, a length and a reason", default = true)]
   slash:     bool,
   #[setting(key = "confirm", title = "Confirm", description = "Show a toast when a command was sent", default = true)]
   confirm:   bool,
}

const MENU: u32 = 1;
const COMMAND: u32 = 2;

#[derive(Default)]
struct State {
   _menu:    Option<Action>,
   _command: Option<Command>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn apply(options: &Options) -> Result<(), String> {
   let menu = if options.menu {
      let row = MenuAction {
         row:         Choice { label: "Punish".to_owned(), icon: None, danger: true },
         priority:    0,
         conditional: true,
         children:    Vec::new(),
      };
      Some(add_menu_action(MENU, MenuTarget::User, &row).map_err(|err| format!("menu: {err:?}"))?)
   } else {
      None
   };
   let command = if options.slash {
      let parameter = |name: &str, description: &str, kind, required| Parameter {
         name: name.to_owned(),
         description: description.to_owned(),
         kind,
         required,
      };
      Some(
         declare(COMMAND, "punish", "Sends your moderation bot's punish command for a person", None, &[
            parameter("user", "Who to punish", ParameterKind::User, true),
            parameter("duration", "How long, like 10m or 1d", ParameterKind::Text, false),
            parameter("reason", "Why", ParameterKind::Text, false),
         ])
         .map_err(|err| format!("/punish: {err:?}"))?,
      )
   } else {
      None
   };
   STATE.set(State { _menu: menu, _command: command });
   Ok(())
}

/// Where commands go: the set channel, else the one in view.
fn destination(options: &Options) -> Option<u64> {
   logic::ids(&options.channel).first().copied().or_else(|| current_place().channel)
}

async fn punish(user: u64, duration: &str, reason: &str) {
   let options = Options::load();
   let Some(channel) = destination(&options) else {
      toast("Open a channel first, or set one in the settings");
      return;
   };
   let content = logic::line(&options.command, user, duration, reason);
   let write = Write {
      method: WriteMethod::Post,
      path:   format!("/channels/{channel}/messages"),
      body:   Some(format!("{{\"content\":{}}}", logic::json_string(&content))),
   };
   match send(write).await {
      Ok(response) if (200..300).contains(&response.status) => {
         if options.confirm {
            toast(&format!("Sent: {content}"));
         }
      },
      Ok(response) => toast(&format!("Could not send the command (Discord said {})", response.status)),
      Err(err) => toast(&format!("Could not send the command: {err:?}")),
   }
}

struct PunishmentCommands;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [discord_write],
   description: "Sends your moderation bot's punish command from the menu on a person or from /punish",
   version: "0.1.0",
   author: "HaloCord (from TestCord's PunishmentCommands by x2b)",
   enabled: false,
)]
impl Plugin for PunishmentCommands {
   async fn init() -> Result<(), String> {
      apply(&Options::load())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      if matches!(key, OptionsKey::Menu | OptionsKey::Slash) {
         STATE.set(State::default());
         if let Err(err) = apply(&options) {
            toast(&format!("Punishment Commands: {err}"));
         }
      }
   }

   fn menu_action_visible(_tag: u32, _target: MenuTarget, id: u64) -> bool {
      if current_user() == Some(id) {
         return false;
      }
      let only = logic::ids(&Options::load().guilds);
      only.is_empty() || current_place().guild.is_some_and(|guild| only.contains(&guild))
   }

   fn menu_children(_tag: u32, _target: MenuTarget, _id: u64) -> Vec<Choice> {
      logic::listed(&Options::load().durations)
         .into_iter()
         .map(|duration| Choice { label: format!("Mute for {duration}"), icon: None, danger: true })
         .collect()
   }

   async fn menu_action(_tag: u32, child: Option<u32>, _target: MenuTarget, id: u64) {
      let options = Options::load();
      let durations = logic::listed(&options.durations);
      let Some(duration) = child.and_then(|child| durations.get(child as usize)) else {
         toast("Pick a length from the submenu, or use /punish");
         return;
      };
      punish(id, duration, &options.reason).await;
   }

   async fn command_with(_tag: u32, arguments: Vec<Argument>, _place: Place) -> Outcome {
      let (mut user, mut duration, mut reason) = (None, String::new(), String::new());
      for argument in arguments {
         match (argument.name.as_str(), argument.value) {
            ("user", CommandValue::User(id)) => user = Some(id),
            ("duration", CommandValue::Text(text)) => duration = text,
            ("reason", CommandValue::Text(text)) => reason = text,
            _ => {},
         }
      }
      match user {
         Some(user) => {
            punish(user, &duration, &reason).await;
            Outcome::None
         },
         None => Outcome::Reply("Pick who to punish".to_owned()),
      }
   }
}
