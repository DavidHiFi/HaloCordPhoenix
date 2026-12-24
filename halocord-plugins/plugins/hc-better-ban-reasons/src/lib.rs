//! Better Ban Reasons: your own reasons in the ban box, with delete windows.
//!
//! The TestCord plugin added saved reasons to Discord's ban modal, each one
//! also setting how much message history the ban deletes. Phoenix has no ban
//! modal for plugins, so this is `/betterban <person> [reason]`: pick one of
//! your reasons (yours first, then Discord's plain ones, then write your
//! own), confirm, and the ban goes out with its delete window.

mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::ui_handler::Event as UiEvent;
use sunbird::plugin::{
   commands::{
      Argument,
      Command,
      Value as CommandValue,
      Outcome,
      Parameter,
      ParameterKind,
      declare,
   },
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   types::Place,
   ui::{
      Align,
      Button,
      ButtonStyle,
      Choice,
      Component,
      Dialog,
      DialogSize,
      Input,
      InputStyle,
      Mounted,
      Node,
      Space,
      Stack,
      Text,
      TextStyle,
      UiError,
      choose,
      open_dialog,
      toast,
   },
};

const COMMAND: u32 = 10;
const FIELD: u32 = 20;
const BAN_BUTTON: u32 = 21;
const CANCEL_BUTTON: u32 = 22;
const ROOT: u32 = 23;
/// Index of the write-your-own entry after yours and Discord's defaults.
const OTHER: &str = "Other (write your own)";

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "reasons",
      title = "Your ban reasons",
      description = "One per line, as reason | seconds of their messages to delete. Blank seconds delete none. 3600 is an hour, 86400 a day, 604800 seven days",
      default = "",
      multiline
   )]
   reasons:            String,
   #[setting(
      key = "isTextInputDefault",
      title = "Write your own first",
      description = "Show a text box for the reason instead of the list, like picking Other in Discord's box",
      default = false
   )]
   text_input_default: bool,
   #[setting(
      key = "confirm",
      title = "Say when a ban is sent",
      description = "A short note after Discord accepts the ban",
      default = true
   )]
   confirm:            bool,
}

#[derive(Default)]
struct Pending {
   guild:  u64,
   user:   u64,
   typed:  String,
   dialog: Option<Mounted>,
}

thread_local! {
   static STATE: RefCell<Pending> = RefCell::new(Pending::default());
   static COMMAND_HANDLE: RefCell<Option<Command>> = const { RefCell::new(None) };
}

fn say(text: &str) {
   if Options::load().confirm {
      toast(text);
   }
}

/// Bans `user` in `guild` with the reason and delete window, and says how it went.
async fn ban(guild: u64, user: u64, reason: &str, delete_seconds: u64) {
   let sent = send(Write {
      method: WriteMethod::Put,
      path:   format!("/guilds/{guild}/bans/{user}"),
      body:   Some(logic::ban_body(reason, delete_seconds)),
   })
   .await;
   match sent {
      Ok(response) if (200..300).contains(&response.status) => {
         say(&format!("Better Ban Reasons: banned {user} from this server"));
      },
      Ok(response) => {
         let text: String = match response.status {
            403 => "Better Ban Reasons: Discord refused (you need the Ban Members permission here)".to_owned(),
            404 => "Better Ban Reasons: that person is not in this server".to_owned(),
            status => format!("Better Ban Reasons: Discord said {status}"),
         };
         toast(&text);
      },
      Err(err) => toast(&format!("Better Ban Reasons: the ban did not go out ({err:?})")),
   }
}

/// The confirm box: the reason and its delete window, then Ban or Cancel.
async fn confirm(guild: u64, user: u64, reason: String, delete_seconds: u64) {
   let picked = choose(
      Some("Ban this person?".to_owned()),
      Some(format!("{reason}\n{}", logic::window_words(delete_seconds))),
      vec![
         Choice { label: "Ban".to_owned(), icon: None, danger: true },
         Choice { label: "Cancel".to_owned(), icon: None, danger: false },
      ],
   )
   .await;
   if picked == Some(0) {
      ban(guild, user, &reason, delete_seconds).await;
   }
}

fn stack(gap: Space, align: Align) -> Stack {
   Stack { gap, align, wrap: false }
}

fn footer_button(tag: u32, label: &str, style: ButtonStyle) -> Result<Node, UiError> {
   Node::create(tag, &Component::Button(Button {
      label: label.to_owned(),
      icon: None,
      style,
      active: false,
      disabled: false,
   }))
}

/// The write-your-own box, with its Ban and Cancel buttons in the footer.
fn ask_custom(guild: u64, user: u64) {
   let built = (|| {
      let root = Node::create(ROOT, &Component::Column(stack(Space::Sm, Align::Stretch)))?;
      root.insert(
         &Node::create(ROOT, &Component::Text(Text {
            value: "Write the reason sent with the ban. No messages are deleted with a written reason.".to_owned(),
            style: TextStyle::Muted,
            color: None,
         }))?,
         None,
      );
      root.insert(
         &Node::create(FIELD, &Component::Input(Input {
            initial:     String::new(),
            placeholder: "Reason".to_owned(),
            style:       InputStyle::Plain,
            multiline:   false,
         }))?,
         None,
      );
      let footer = Node::create(ROOT, &Component::Row(stack(Space::Sm, Align::End)))?;
      footer.insert(&footer_button(CANCEL_BUTTON, "Cancel", ButtonStyle::Secondary)?, None);
      footer.insert(&footer_button(BAN_BUTTON, "Ban", ButtonStyle::Danger)?, None);
      open_dialog(
         &Dialog {
            title:    "Ban reason".to_owned(),
            subtitle: None,
            size:     DialogSize::Small,
         },
         &root,
         Some(&footer),
      )
   })();
   match built {
      Ok(dialog) => STATE.with_borrow_mut(|state| {
         state.guild = guild;
         state.user = user;
         state.typed.clear();
         state.dialog = Some(dialog);
      }),
      Err(err) => toast(&format!("Better Ban Reasons: could not open the box ({})", err.name())),
   }
}

/// Picks a reason: yours first, then Discord's plain ones, then write your own.
async fn pick_reason(guild: u64, user: u64) {
   let options = Options::load();
   if options.text_input_default {
      ask_custom(guild, user);
      return;
   }
   let saved = logic::parse_reasons(&options.reasons);
   let mut labels: Vec<String> = saved.iter().map(|reason| reason.text.clone()).collect();
   labels.extend(logic::DEFAULT_REASONS.iter().map(|reason| (*reason).to_owned()));
   labels.push(OTHER.to_owned());
   let choices: Vec<Choice> = labels
      .iter()
      .map(|label| Choice { label: label.clone(), icon: None, danger: false })
      .collect();
   let Some(picked) = choose(Some("Ban reason".to_owned()), None, choices).await else {
      return;
   };
   let picked = picked as usize;
   if picked < saved.len() {
      let reason = &saved[picked];
      confirm(guild, user, reason.text.clone(), reason.delete_seconds).await;
   } else if labels.get(picked).is_some_and(|label| label == OTHER) {
      ask_custom(guild, user);
   } else if let Some(label) = labels.get(picked) {
      confirm(guild, user, label.clone(), 0).await;
   }
}

struct BetterBanReasons;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [discord_write],
   description: "Bans with /betterban using your saved reasons and delete windows",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
   warning: "Bans the person from the server on your account when you confirm",
)]
impl Plugin for BetterBanReasons {
   async fn init() -> Result<(), String> {
      let command = declare(COMMAND, "betterban", "Ban a person with one of your saved reasons", None, &[
         Parameter {
            name:        "user".to_owned(),
            description: "Who to ban".to_owned(),
            kind:        ParameterKind::User,
            required:    true,
         },
         Parameter {
            name:        "reason".to_owned(),
            description: "Write the reason yourself instead of picking one".to_owned(),
            kind:        ParameterKind::Text,
            required:    false,
         },
      ])
      .map_err(|err| format!("Better Ban Reasons: no /betterban command ({err:?})"))?;
      COMMAND_HANDLE.set(Some(command));
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, _settings: Options) {}

   async fn ui_event(tag: u32, event: UiEvent, _place: Place) {
      match (tag, event) {
         (FIELD, UiEvent::Input(text)) => STATE.with_borrow_mut(|state| state.typed = text),
         (FIELD, UiEvent::Submit(text)) => {
            STATE.with_borrow_mut(|state| state.typed = text);
            finish_typed(false).await;
         },
         (BAN_BUTTON, UiEvent::Press) => finish_typed(true).await,
         (CANCEL_BUTTON, UiEvent::Press) => {
            STATE.with_borrow_mut(|state| state.dialog = None);
         },
         _ => {},
      }
   }

   async fn command_with(_tag: u32, arguments: Vec<Argument>, place: Place) -> Outcome {
      let (mut user, mut reason) = (None, String::new());
      for argument in arguments {
         match (argument.name.as_str(), argument.value) {
            ("user", CommandValue::User(id)) => user = Some(id),
            ("reason", CommandValue::Text(text)) => reason = text,
            _ => {},
         }
      }
      let Some(user) = user else {
         return Outcome::Reply("Pick who to ban".to_owned());
      };
      let Some(guild) = place.guild else {
         return Outcome::Reply("Use /betterban inside a server".to_owned());
      };
      if !reason.trim().is_empty() {
         confirm(guild, user, reason.trim().to_owned(), 0).await;
      } else {
         pick_reason(guild, user).await;
      }
      Outcome::None
   }
}

/// Bans with the typed reason from the custom box. `confirmed` is the Ban
/// button itself; a submit (Enter) still goes through the confirm box.
async fn finish_typed(from_button: bool) {
   let (guild, user, typed) = STATE.with_borrow(|state| (state.guild, state.user, state.typed.clone()));
   let reason = typed.trim().to_owned();
   if reason.is_empty() {
      toast("Better Ban Reasons: write a reason first");
      return;
   }
   STATE.with_borrow_mut(|state| state.dialog = None);
   if from_button {
      ban(guild, user, &reason, 0).await;
   } else {
      confirm(guild, user, reason, 0).await;
   }
}
