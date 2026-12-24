mod logic;

use std::cell::{
   Cell,
   RefCell,
};

use logic::{
   Private,
   guild_body,
   pick_private,
   plural,
   private_body,
   retry_after_ms,
};
use sunbird::plugin::{
   commands::{
      Argument,
      Command,
      Outcome,
      declare,
   },
   discord::get,
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   host::{
      now,
      sleep,
   },
   json::Value,
   types::{
      Icon,
      Place,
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

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Menu,
   MuteServers,
   UnmuteServers,
   MutePrivate,
   UnmutePrivate,
}

#[derive(Clone, Copy, sunbird_sdk::Choice)]
enum Target {
   #[choice(value = "both", label = "DMs and group DMs")]
   Both,
   #[choice(value = "dms", label = "DMs only")]
   Dms,
   #[choice(value = "groups", label = "Group DMs only")]
   Groups,
}

#[derive(Clone, Copy, sunbird_sdk::Choice)]
enum Duration {
   #[choice(value = "900", label = "15 minutes")]
   Quarter,
   #[choice(value = "3600", label = "1 hour")]
   Hour,
   #[choice(value = "10800", label = "3 hours")]
   ThreeHours,
   #[choice(value = "28800", label = "8 hours")]
   EightHours,
   #[choice(value = "86400", label = "24 hours")]
   Day,
   #[choice(value = "-1", label = "Until I turn it off")]
   Forever,
}

impl Duration {
   const fn seconds(self) -> i64 {
      match self {
         Self::Quarter => 900,
         Self::Hour => 3600,
         Self::ThreeHours => 10_800,
         Self::EightHours => 28_800,
         Self::Day => 86_400,
         Self::Forever => -1,
      }
   }
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "confirm",
      title = "Ask first",
      description = "Ask before changing every server or chat at once",
      default = true
   )]
   confirm:  bool,
   #[setting(
      key = "privateTarget",
      title = "Private chats to change",
      description = "Which private chats the private chat rows mute or unmute",
      default = Target::Both
   )]
   target:   Target,
   #[setting(
      key = "privateDuration",
      title = "Private chat mute length",
      description = "How long muting private chats lasts",
      default = Duration::Forever
   )]
   duration: Duration,
   #[setting(
      key = "gap",
      title = "Gap between servers (ms)",
      description = "Wait between each server so Discord doesn't slow you down. 0 to 5000",
      default = 250.0
   )]
   gap:      f64,
   #[setting(
      key = "commands",
      title = "Slash commands",
      description = "Add /muteall, /unmuteall, /muteprivate and /unmuteprivate for phones and keyboards",
      default = true
   )]
   commands: bool,
}

#[derive(Default)]
struct Held {
   _menu:     Option<Action>,
   _commands: Vec<Command>,
}

thread_local! {
   static HELD: RefCell<Held> = RefCell::new(Held::default());
   static BUSY: Cell<bool> = const { Cell::new(false) };
}

const ROWS: [(&str, &str, bool); 4] = [
   ("Mute all servers", "BellSlash", true),
   ("Unmute all servers", "Bell", false),
   ("Mute private chats", "BellSlash", true),
   ("Unmute private chats", "Bell", false),
];

fn row(label: &str, icon: &str, danger: bool) -> Choice {
   Choice {
      label: label.to_owned(),
      icon: Some(Icon::Mana(icon.to_owned())),
      danger,
   }
}

fn plain(label: &str, danger: bool) -> Choice {
   Choice {
      label: label.to_owned(),
      icon: None,
      danger,
   }
}

async fn confirmed(title: &str, message: &str, yes: &str) -> bool {
   if !Options::load().confirm {
      return true;
   }
   choose(
      Some(title.to_owned()),
      Some(message.to_owned()),
      vec![plain(yes, true), plain("Cancel", false)],
   )
   .await
      == Some(0)
}

fn snowflake(value: &Value) -> Option<u64> {
   value.unsigned().or_else(|| value.text()?.parse().ok())
}

async fn read(path: &str) -> Result<Value, String> {
   let response = get(path.to_owned()).await.map_err(|err| format!("{err:?}"))?;
   if !(200..300).contains(&response.status) {
      return Err(format!("Discord returned HTTP {}", response.status));
   }
   Value::parse(&response.body).ok_or_else(|| "Discord's answer is not JSON".to_owned())
}

/// Every server you're in, a page of 200 at a time.
async fn guild_ids() -> Result<Vec<u64>, String> {
   let mut ids = Vec::new();
   let mut after = 0;
   loop {
      let page = read(&format!("/users/@me/guilds?limit=200&after={after}")).await?;
      let found = page
         .items()
         .iter()
         .filter_map(|guild| guild.get("id").as_ref().and_then(snowflake))
         .collect::<Vec<_>>();
      let full = found.len() == 200;
      ids.extend(&found);
      match found.iter().max() {
         Some(&last) if full => after = last,
         _ => return Ok(ids),
      }
   }
}

/// One PATCH, with one retry when Discord says to slow down.
async fn patch(path: String, body: String) -> Result<(), String> {
   for attempt in 0..2 {
      let request = Write {
         method: WriteMethod::Patch,
         path:   path.clone(),
         body:   Some(body.clone()),
      };
      let response = send(request).await.map_err(|err| format!("{err:?}"))?;
      match response.status {
         200..300 => return Ok(()),
         429 if attempt == 0 => sleep(retry_after_ms(&response.body)).await,
         status => return Err(format!("Discord returned HTTP {status}")),
      }
   }
   Err("Discord kept saying slow down".to_owned())
}

async fn servers(muted: bool) -> String {
   let (verb, past) = if muted { ("Mute", "Muted") } else { ("Unmute", "Unmuted") };
   let ids = match guild_ids().await {
      Ok(ids) => ids,
      Err(err) => return format!("Couldn't list your servers: {err}"),
   };
   if ids.is_empty() {
      return "You're not in any servers".to_owned();
   }
   let message = format!(
      "{verb} {}? This changes each server's notification settings.",
      plural(ids.len(), "server")
   );
   if !confirmed(&format!("{verb} all servers?"), &message, verb).await {
      return "Nothing changed".to_owned();
   }
   let doing = if muted { "Muting" } else { "Unmuting" };
   toast(&format!("{doing} {}...", plural(ids.len(), "server")));
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped to 0..=5000")]
   let gap = Options::load().gap.clamp(0.0, 5000.0) as u32;
   let body = guild_body(muted);
   let mut done = 0;
   let mut last_error = None;
   for (index, id) in ids.iter().enumerate() {
      if index > 0 && gap > 0 {
         sleep(gap).await;
      }
      match patch(format!("/users/@me/guilds/{id}/settings"), body.clone()).await {
         Ok(()) => done += 1,
         Err(err) => last_error = Some(err),
      }
   }
   let tail = last_error.map(|err| format!(" Last error: {err}")).unwrap_or_default();
   format!("{past} {done} of {}.{tail}", plural(ids.len(), "server"))
}

async fn private(muted: bool) -> String {
   let options = Options::load();
   let target = match options.target {
      Target::Both => Private::Both,
      Target::Dms => Private::Dms,
      Target::Groups => Private::Groups,
   };
   let (verb, past) = if muted { ("Mute", "Muted") } else { ("Unmute", "Unmuted") };
   let channels = match read("/users/@me/channels").await {
      Ok(list) => list,
      Err(err) => return format!("Couldn't list your private chats: {err}"),
   };
   let pairs = channels
      .items()
      .iter()
      .filter_map(|channel| {
         let id = channel.get("id").as_ref().and_then(snowflake)?;
         let kind = channel.get("type")?.unsigned()?;
         Some((id, kind))
      })
      .collect::<Vec<_>>();
   let ids = pick_private(&pairs, target);
   if ids.is_empty() {
      return "No matching open private chats".to_owned();
   }
   let message = format!(
      "{verb} {}? Server settings stay as they are.",
      plural(ids.len(), "open private chat")
   );
   if !confirmed(&format!("{verb} private chats?"), &message, verb).await {
      return "Nothing changed".to_owned();
   }
   let body = private_body(&ids, muted, options.duration.seconds(), now());
   match patch("/users/@me/guilds/@me/settings".to_owned(), body).await {
      Ok(()) => format!("{past} {}", plural(ids.len(), "private chat")),
      Err(err) => format!("Couldn't {} private chats: {err}", verb.to_lowercase()),
   }
}

/// Runs one of the four jobs, one at a time.
async fn run(job: usize) -> String {
   if BUSY.replace(true) {
      return "Already working on it".to_owned();
   }
   let text = match job {
      0 => servers(true).await,
      1 => servers(false).await,
      2 => private(true).await,
      _ => private(false).await,
   };
   BUSY.set(false);
   text
}

fn declare_commands() -> Vec<Command> {
   [
      (Hook::MuteServers, "muteall", "Mutes every server you're in"),
      (Hook::UnmuteServers, "unmuteall", "Unmutes every server you're in"),
      (Hook::MutePrivate, "muteprivate", "Mutes your open private chats"),
      (Hook::UnmutePrivate, "unmuteprivate", "Unmutes your open private chats"),
   ]
   .into_iter()
   .filter_map(|(hook, name, about)| declare(hook.into(), name, about, None, &[]).ok())
   .collect()
}

struct MuteUnmuteServers;

#[sunbird_sdk::plugin(
   tags: Hook,
   settings: Options,
   grants: [discord_read, discord_write],
   description: "Mute or unmute every server, or your private chats, at once from a server's right-click menu or a slash command",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for MuteUnmuteServers {
   async fn init() -> Result<(), String> {
      let menu = MenuAction {
         row:         row("Mute or unmute all", "BellSlash", false),
         priority:    0,
         conditional: false,
         children:    ROWS.iter().map(|&(label, icon, danger)| row(label, icon, danger)).collect(),
      };
      let action = add_menu_action(Hook::Menu.into(), MenuTarget::Guild, &menu).ok();
      let commands = if Options::load().commands {
         declare_commands()
      } else {
         Vec::new()
      };
      HELD.set(Held {
         _menu:     action,
         _commands: commands,
      });
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      if matches!(key, OptionsKey::Commands) {
         let commands = if options.commands {
            declare_commands()
         } else {
            Vec::new()
         };
         HELD.with_borrow_mut(|held| held._commands = commands);
      }
   }

   fn menu_action_visible(_tag: Hook, target: MenuTarget, _id: u64) -> bool {
      target == MenuTarget::Guild
   }

   async fn menu_action(_tag: Hook, child: Option<u32>, _target: MenuTarget, _id: u64) {
      let Some(job) = child.and_then(|child| usize::try_from(child).ok()) else {
         return;
      };
      if job < ROWS.len() {
         toast(&run(job).await);
      }
   }

   async fn command_with(tag: Hook, _arguments: Vec<Argument>, _place: Place) -> Outcome {
      let job = match tag {
         Hook::MuteServers => 0,
         Hook::UnmuteServers => 1,
         Hook::MutePrivate => 2,
         Hook::UnmutePrivate => 3,
         Hook::Menu => return Outcome::None,
      };
      Outcome::Reply(run(job).await)
   }
}
