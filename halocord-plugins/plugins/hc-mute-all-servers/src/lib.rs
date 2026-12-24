mod logic;

use std::cell::{
   Cell as Flag,
   RefCell,
};

use logic::{
   Level as Loudness,
   Mute,
   Private,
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
      command,
      send,
   },
   host::{
      now,
      sleep,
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
   types::Place,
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

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Notify {
   #[choice(value = "nothing", label = "Nothing")]
   Nothing,
   #[choice(value = "mentions", label = "Only mentions")]
   Mentions,
   #[choice(value = "all", label = "All messages")]
   All,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   MuteAndRead,
   More,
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
      key = "askFirst",
      title = "Ask first",
      description = "Show a yes or no box before changing every server or private chat",
      default = true
   )]
   ask_first:          bool,
   #[setting(
      key = "markRead",
      title = "Mark everything read",
      description = "Clear the unread marks on every server as well",
      default = true
   )]
   mark_read:          bool,
   #[setting(
      key = "includeDms",
      title = "Mark direct messages read",
      description = "Clear unread direct messages too, where Discord says which message was last",
      default = true
   )]
   include_dms:        bool,
   #[setting(
      key = "suppressEveryone",
      title = "Hide @everyone and @here",
      description = "Stop @everyone and @here pinging you on every server",
      default = true
   )]
   suppress_everyone:  bool,
   #[setting(
      key = "suppressRoles",
      title = "Hide role mentions",
      description = "Stop role mentions pinging you on every server",
      default = true
   )]
   suppress_roles:     bool,
   #[setting(
      key = "notifications",
      title = "Still notify me for",
      description = "What a muted server may still notify you about",
      default = Notify::Nothing
   )]
   notifications:      Notify,
   #[setting(
      key = "mobilePush",
      title = "Phone notifications",
      description = "Keep phone push notifications on for muted servers",
      default = false
   )]
   mobile_push:        bool,
   #[setting(
      key = "delayMs",
      title = "Pause between servers (ms)",
      description = "Time between each server's change, so Discord doesn't slow you down. \
                     Never less than 250",
      default = 500.0
   )]
   delay_ms:           f64,
   #[setting(
      key = "skipGuildIds",
      title = "Servers to leave alone",
      description = "Server ids to skip, split by commas",
      default = ""
   )]
   skip_guild_ids:     String,
   #[setting(
      key = "showToasts",
      title = "Show progress notes",
      description = "Say when it starts and how many servers it changed",
      default = true
   )]
   show_toasts:        bool,
   #[setting(
      key = "privateTarget",
      title = "Private chats to change",
      description = "Which private chats the private chat rows mute or unmute",
      default = Target::Both
   )]
   target:             Target,
   #[setting(
      key = "privateDuration",
      title = "Private chat mute length",
      description = "How long muting private chats lasts",
      default = Duration::Forever
   )]
   duration:           Duration,
   #[setting(
      key = "commands",
      title = "Slash commands",
      description = "Add /muteall, /unmuteall, /muteprivate and /unmuteprivate",
      default = true
   )]
   commands:           bool,
}

thread_local! {
   static ROWS: RefCell<Vec<Action>> = const { RefCell::new(Vec::new()) };
   static COMMANDS: RefCell<Vec<Command>> = const { RefCell::new(Vec::new()) };
   static BUSY: Flag<bool> = const { Flag::new(false) };
}

const MIN_DELAY_MS: u32 = 250;
const TRIES: u32 = 3;

fn say(text: &str) {
   if Options::load().show_toasts {
      toast(text);
   }
}

fn id_of(value: &Value) -> Option<u64> {
   value.unsigned().or_else(|| value.text().as_deref().and_then(logic::snowflake))
}

/// Every server the account is in: the client's own list, else its cache.
async fn guild_ids() -> Vec<u64> {
   if let Ok(raw) = command("list_guilds".to_owned(), "{}".to_owned()).await
      && let Some(list) = Value::parse(&raw)
   {
      let ids: Vec<u64> = list
         .items()
         .iter()
         .filter_map(|guild| {
            guild.get("id").or_else(|| guild.get("guild_id")).as_ref().and_then(id_of)
         })
         .collect();
      if !ids.is_empty() {
         return ids;
      }
   }
   match sql("SELECT k FROM guilds".to_owned(), Vec::new()).await {
      Ok(rows) => rows
         .rows
         .into_iter()
         .filter_map(|row| match row.into_iter().next() {
            Some(Cell::Text(key)) => logic::snowflake(&key),
            Some(Cell::Integer(key)) => u64::try_from(key).ok(),
            _ => None,
         })
         .collect(),
      Err(err) => {
         write(Level::Warn, &format!("mute-all-servers: cache read failed: {err}"));
         Vec::new()
      },
   }
}

/// Sends one change, waiting and trying again when Discord asks it to slow down.
async fn send_paced(method: WriteMethod, path: String, body: String) -> bool {
   for _ in 0..TRIES {
      let request = Write {
         method,
         path: path.clone(),
         body: Some(body.clone()),
      };
      match send(request).await {
         Ok(response) if (200..300).contains(&response.status) => return true,
         Ok(response) if response.status == 429 => {
            let after = Value::parse(&response.body)
               .and_then(|body| body.get("retry_after"))
               .and_then(|value| value.number());
            sleep(logic::backoff_ms(after, 1000)).await;
         },
         Ok(response) => {
            write(Level::Warn, &format!("mute-all-servers: {path} answered {}", response.status));
            return false;
         },
         Err(err) => {
            write(Level::Warn, &format!("mute-all-servers: {path} failed: {}", err.name()));
            return false;
         },
      }
   }
   false
}

/// Marks unread direct messages read. Returns true when some had to be left unread.
async fn read_dms() -> bool {
   let Ok(raw) = command("list_unread_channels".to_owned(), "{}".to_owned()).await else {
      return true;
   };
   let Some(list) = Value::parse(&raw) else {
      return true;
   };
   let mut known = Vec::new();
   let mut unknown = 0_usize;
   for entry in list.items() {
      if entry.get("guild_id").and_then(|id| id.text()).is_some_and(|id| !id.is_empty()) {
         continue;
      }
      let channel = entry.get("channel_id").or_else(|| entry.get("id")).as_ref().and_then(id_of);
      let message = entry.get("last_message_id").as_ref().and_then(id_of);
      match (channel, message) {
         (Some(channel), Some(message)) => known.push((channel, message)),
         _ => unknown += 1,
      }
   }
   // Discord takes at most 100 per bulk read.
   for chunk in known.chunks(100) {
      if !send_paced(WriteMethod::Post, "/read-states/ack-bulk".to_owned(), logic::ack_bulk_body(chunk))
         .await
      {
         unknown += chunk.len();
      }
   }
   unknown > 0
}

/// Asks before a change, unless the user turned that off.
async fn confirm(title: &str, message: &str, yes: &str) -> bool {
   if !Options::load().ask_first {
      return true;
   }
   let row = |label: &str, danger| Choice {
      label: label.to_owned(),
      icon: None,
      danger,
   };
   choose(Some(title.to_owned()), Some(message.to_owned()), vec![row(yes, true), row("Cancel", false)])
      .await
      == Some(0)
}

/// Sends `body` to each server's settings, one at a time. Returns how many changed and failed.
async fn change_servers(guilds: &[u64], body: &str, options: &Options) -> (usize, usize) {
   let delay = logic::whole(options.delay_ms, MIN_DELAY_MS, 60_000);
   let (mut done, mut failed) = (0, 0);
   for (index, guild) in guilds.iter().enumerate() {
      if index > 0 {
         sleep(delay).await;
      }
      let path = format!("/users/@me/guilds/{guild}/settings");
      if send_paced(WriteMethod::Patch, path, body.to_owned()).await {
         done += 1;
      } else {
         failed += 1;
      }
   }
   (done, failed)
}

async fn mute_servers() -> String {
   if !confirm(
      "Mute all servers?",
      "Every server you are in gets muted with no end date. Unmute all servers puts them back to \
       Discord's defaults, not to what each one had before.",
      "Mute everything",
   )
   .await
   {
      return "Nothing changed".to_owned();
   }
   let options = Options::load();
   say("Muting all servers and clearing notifications...");
   let skip = logic::id_list(&options.skip_guild_ids);
   let guilds = logic::targets(&guild_ids().await, &skip);
   let mut dms_skipped = false;
   if options.mark_read && !guilds.is_empty() {
      // The client's own read path, the same one Read All uses.
      if let Err(err) = command("ack_guilds".to_owned(), logic::ack_body(&guilds)).await {
         write(Level::Warn, &format!("mute-all-servers: marking read failed: {err}"));
      }
   }
   if options.mark_read && options.include_dms {
      dms_skipped = read_dms().await;
   }
   let mute = Mute {
      suppress_everyone: options.suppress_everyone,
      suppress_roles:    options.suppress_roles,
      level:             match options.notifications {
         Notify::Nothing => Loudness::Nothing,
         Notify::Mentions => Loudness::Mentions,
         Notify::All => Loudness::All,
      },
      mobile_push:       options.mobile_push,
   };
   let body = logic::settings_body(mute);
   let (muted, failed) = change_servers(&guilds, &body, &options).await;
   logic::summary(muted, failed, options.mark_read, dms_skipped)
}

async fn unmute_servers() -> String {
   if !confirm(
      "Unmute all servers?",
      "Every server goes back to Discord's defaults: all messages, @everyone, role mentions and \
       phone notifications on.",
      "Unmute everything",
   )
   .await
   {
      return "Nothing changed".to_owned();
   }
   let options = Options::load();
   say("Unmuting all servers...");
   let skip = logic::id_list(&options.skip_guild_ids);
   let guilds = logic::targets(&guild_ids().await, &skip);
   let (done, failed) = change_servers(&guilds, logic::UNMUTE_BODY, &options).await;
   logic::unmute_summary(done, failed)
}

/// Every open private chat as its id and channel type.
async fn private_chats() -> Option<Vec<(u64, u64)>> {
   let response = get("/users/@me/channels".to_owned()).await.ok()?;
   if !(200..300).contains(&response.status) {
      write(Level::Warn, &format!("mute-all-servers: private chats answered {}", response.status));
      return None;
   }
   let list = Value::parse(&response.body)?;
   Some(
      list
         .items()
         .iter()
         .filter_map(|chat| Some((id_of(&chat.get("id")?)?, chat.get("type")?.unsigned()?)))
         .collect(),
   )
}

async fn private(muted: bool) -> String {
   let options = Options::load();
   let target = match options.target {
      Target::Both => Private::Both,
      Target::Dms => Private::Dms,
      Target::Groups => Private::Groups,
   };
   let (verb, past) = if muted { ("Mute", "Muted") } else { ("Unmute", "Unmuted") };
   let Some(chats) = private_chats().await else {
      return "Couldn't list your private chats".to_owned();
   };
   let ids = logic::pick_private(&chats, target);
   if ids.is_empty() {
      return "No matching open private chats".to_owned();
   }
   let count = logic::counted(ids.len(), "private chat");
   let message = format!("{verb} {count}? Server settings stay as they are.");
   if !confirm(&format!("{verb} private chats?"), &message, verb).await {
      return "Nothing changed".to_owned();
   }
   let body = logic::private_body(&ids, muted, options.duration.seconds(), now());
   if send_paced(WriteMethod::Patch, "/users/@me/guilds/@me/settings".to_owned(), body).await {
      format!("{past} {count}")
   } else {
      format!("Couldn't {} your private chats", verb.to_lowercase())
   }
}

/// Runs one job at a time and returns the note to show.
async fn run(job: Hook) -> Option<String> {
   if BUSY.replace(true) {
      return Some("Already working on it".to_owned());
   }
   let note = match job {
      Hook::MuteAndRead | Hook::MuteServers => Some(mute_servers().await),
      Hook::UnmuteServers => Some(unmute_servers().await),
      Hook::MutePrivate => Some(private(true).await),
      Hook::UnmutePrivate => Some(private(false).await),
      Hook::More => None,
   };
   BUSY.set(false);
   note
}

const MORE: [(&str, Hook); 3] = [
   ("Unmute all servers", Hook::UnmuteServers),
   ("Mute private chats", Hook::MutePrivate),
   ("Unmute private chats", Hook::UnmutePrivate),
];

fn declare_commands(on: bool) {
   let commands = if on {
      [
         (Hook::MuteServers, "muteall", "Mutes every server you're in"),
         (Hook::UnmuteServers, "unmuteall", "Unmutes every server you're in"),
         (Hook::MutePrivate, "muteprivate", "Mutes your open private chats"),
         (Hook::UnmutePrivate, "unmuteprivate", "Unmutes your open private chats"),
      ]
      .into_iter()
      .filter_map(|(hook, name, about)| declare(hook.into(), name, about, None, &[]).ok())
      .collect()
   } else {
      Vec::new()
   };
   COMMANDS.set(commands);
}

struct MuteAllServers;

#[sunbird_sdk::plugin(
   platform: "desktop",
   tags: Hook,
   settings: Options,
   grants: [gateway, discord_read, discord_write],
   enabled: false,
   warning: "Changes the notification settings of every server you are in when you use it",
   description: "Adds Mute All Servers & Mark As Read to a server's menu: mutes every server with no end date and clears their unread marks. Unmutes them again, and mutes or unmutes your private chats, from the same menu or a slash command",
   version: "0.2.0",
   author: "DavidHiFi",
)]
impl Plugin for MuteAllServers {
   async fn init() -> Result<(), String> {
      let row = |label: &str, danger| Choice {
         label: label.to_owned(),
         icon: None,
         danger,
      };
      let mute = MenuAction {
         row:         row("Mute all servers & mark as read", true),
         priority:    0,
         conditional: false,
         children:    Vec::new(),
      };
      let more = MenuAction {
         row:         row("More muting", false),
         priority:    0,
         conditional: false,
         children:    MORE.iter().map(|&(label, _)| row(label, false)).collect(),
      };
      let mut rows = Vec::new();
      for (hook, action) in [(Hook::MuteAndRead, &mute), (Hook::More, &more)] {
         rows.push(
            add_menu_action(hook.into(), MenuTarget::Guild, action)
               .map_err(|err| format!("menu row: {}", err.name()))?,
         );
      }
      ROWS.set(rows);
      declare_commands(Options::load().commands);
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      if matches!(key, OptionsKey::Commands) {
         declare_commands(options.commands);
      }
   }

   async fn menu_action(tag: Hook, child: Option<u32>, _target: MenuTarget, _id: u64) {
      let job = match (tag, child) {
         (Hook::More, Some(child)) => {
            let Some(&(_, job)) = usize::try_from(child).ok().and_then(|index| MORE.get(index)) else {
               return;
            };
            job
         },
         _ => tag,
      };
      if let Some(note) = run(job).await {
         say(&note);
      }
   }

   async fn command_with(tag: Hook, _arguments: Vec<Argument>, _place: Place) -> Outcome {
      run(tag).await.map_or(Outcome::None, Outcome::Reply)
   }
}
