mod logic;

use std::cell::{
   Cell,
   RefCell,
};

use logic::{
   GROUP_DM,
   Group,
   ids,
   pick,
   plural,
   preview,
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
      current_user,
      sleep,
   },
   json::Value,
   log::{
      Level,
      write,
   },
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
      notify,
      toast,
   },
};

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Menu,
   Leave,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "isEnabled",
      title = "Turn on leaving",
      description = "Off, the menu rows and the command go away",
      default = true
   )]
   enabled:    bool,
   #[setting(
      key = "confirmBeforeLeave",
      title = "Ask before leaving",
      description = "Ask for confirmation before leaving all groups, with the groups named",
      default = true
   )]
   confirm_before_leave: bool,
   #[setting(
      key = "silent",
      title = "Leave quietly",
      description = "Leave without the \"left the group\" message where Discord allows it",
      default = true
   )]
   silent:     bool,
   #[setting(key = "keepOwned", title = "Keep groups I own", description = "Stay in groups you made", default = true)]
   keep_owned: bool,
   #[setting(
      key = "keep",
      title = "Groups to keep",
      description = "Channel IDs of groups to stay in, separated by commas or spaces",
      default = ""
   )]
   keep:       String,
   #[setting(
      key = "delayBetweenLeaves",
      title = "Delay between leaves (ms)",
      description = "Delay in milliseconds between each group leave (to avoid rate limiting). 50 to 2000",
      default = 200.0
   )]
   delay_between_leaves: f64,
   #[setting(
      key = "showNotifications",
      title = "Show notifications",
      description = "Show notifications during actions",
      default = true
   )]
   show_notifications: bool,
   #[setting(key = "debugMode", title = "Debug mode", description = "Debug mode (detailed logs)", default = false)]
   debug_mode: bool,
   #[setting(
      key = "menu",
      title = "Menu rows",
      description = "Add Leave all groups to server and user right-click menus",
      default = true
   )]
   menu:       bool,
   #[setting(key = "commands", title = "Slash command", description = "Add /leavegroups", default = true)]
   commands:   bool,
}

#[derive(Default)]
struct Held {
   _menu:     Vec<Action>,
   _commands: Vec<Command>,
}

thread_local! {
   static HELD: RefCell<Held> = RefCell::new(Held::default());
   static BUSY: Cell<bool> = const { Cell::new(false) };
}

fn row(label: &str, icon: Option<&str>, danger: bool) -> Choice {
   Choice {
      label: label.to_owned(),
      icon: icon.map(|name| Icon::Mana(name.to_owned())),
      danger,
   }
}

fn snowflake(value: &Value) -> Option<u64> {
   value.unsigned().or_else(|| value.text()?.parse().ok())
}

fn retry_after_ms(body: &str) -> u32 {
   Value::parse(body)
      .and_then(|json| json.get("retry_after"))
      .and_then(|value| value.number())
      .map_or(1000, |secs| {
         #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped to 0..=60000")]
         let ms = (secs.clamp(0.0, 60.0) * 1000.0).ceil() as u32;
         ms
      })
}

async fn groups() -> Result<Vec<Group>, String> {
   let response = get("/users/@me/channels".to_owned()).await.map_err(|err| format!("{err:?}"))?;
   if !(200..300).contains(&response.status) {
      return Err(format!("Discord returned HTTP {}", response.status));
   }
   let list = Value::parse(&response.body).ok_or_else(|| "Discord's answer is not JSON".to_owned())?;
   Ok(list
      .items()
      .iter()
      .filter(|channel| channel.get("type").and_then(|kind| kind.unsigned()) == Some(GROUP_DM))
      .filter_map(|channel| {
         Some(Group {
            id:    channel.get("id").as_ref().and_then(snowflake)?,
            owner: channel.get("owner_id").as_ref().and_then(snowflake),
            name:  channel.get("name").and_then(|name| name.text()).unwrap_or_default(),
         })
      })
      .collect())
}

async fn leave(id: u64, silent: bool) -> bool {
   let path = if silent { format!("/channels/{id}?silent=true") } else { format!("/channels/{id}") };
   for attempt in 0..3 {
      let request = Write {
         method: WriteMethod::Delete,
         path:   path.clone(),
         body:   None,
      };
      match send(request).await {
         Ok(response) if (200..300).contains(&response.status) || response.status == 404 => return true,
         Ok(response) if response.status == 429 && attempt < 2 => sleep(retry_after_ms(&response.body)).await,
         _ => return false,
      }
   }
   false
}

async fn leave_all() -> String {
   let options = Options::load();
   let all = match groups().await {
      Ok(all) => all,
      Err(err) => return format!("Couldn't list your group DMs: {err}"),
   };
   let found = all.len();
   let chosen = pick(all, current_user(), options.keep_owned, &ids(&options.keep));
   if chosen.is_empty() {
      return if found == 0 {
         "No groups to leave".to_owned()
      } else {
         format!("All {} are on your keep list", plural(found, "group"))
      };
   }
   if options.confirm_before_leave {
      let picked = choose(
         Some(format!("Leave {}?", plural(chosen.len(), "group DM"))),
         Some(format!("{}. You'd need an invite to get back in.", preview(&chosen, 5))),
         vec![row("Leave", None, true), row("Cancel", None, false)],
      )
      .await;
      if picked != Some(0) {
         return "Stayed in every group".to_owned();
      }
   }
   #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped to 50..=2000")]
   let gap = if options.delay_between_leaves.is_finite() { options.delay_between_leaves.clamp(50.0, 2000.0) as u32 } else { 200 };
   let start = format!("Leaving {}...", plural(chosen.len(), "group"));
   if options.show_notifications {
      notify("Leave all groups", Some(&start), false);
   }
   toast(&start);
   let mut left = 0;
   for (index, group) in chosen.iter().enumerate() {
      if index > 0 {
         sleep(gap).await;
      }
      let done = leave(group.id, options.silent).await;
      if done {
         left += 1;
      }
      if options.debug_mode {
         let name = if group.name.is_empty() { format!("Group {}", group.id) } else { group.name.clone() };
         write(Level::Info, &format!("hc-leave-all-groups: {} {name} ({})", if done { "left" } else { "failed" }, group.id));
      }
   }
   let failed = chosen.len() - left;
   let text = if failed == 0 {
      format!("{} left successfully", plural(left, "group"))
   } else {
      format!("{} left, {failed} failures", plural(left, "group"))
   };
   if options.show_notifications {
      notify("Leave all groups", Some(&text), false);
   }
   text
}

async fn run() -> String {
   if !Options::load().enabled {
      return "Leave All Groups is turned off in its settings".to_owned();
   }
   if BUSY.replace(true) {
      return "Already leaving groups".to_owned();
   }
   let text = leave_all().await;
   BUSY.set(false);
   text
}

fn rebuild(options: &Options) -> Held {
   let menu = if options.enabled && options.menu {
      let menu = MenuAction {
         row:         row("Leave all groups", None, true),
         priority:    -10,
         conditional: false,
         children:    Vec::new(),
      };
      [MenuTarget::Guild, MenuTarget::User]
         .into_iter()
         .filter_map(|target| add_menu_action(Hook::Menu.into(), target, &menu).ok())
         .collect()
   } else {
      Vec::new()
   };
   let commands = if options.enabled && options.commands {
      declare(Hook::Leave.into(), "leavegroups", "Leaves your group DMs, keeping the ones you chose", None, &[])
         .ok()
         .into_iter()
         .collect()
   } else {
      Vec::new()
   };
   Held {
      _menu:     menu,
      _commands: commands,
   }
}

struct LeaveAllGroups;

#[sunbird_sdk::plugin(
   tags: Hook,
   settings: Options,
   grants: [discord_read, discord_write],
   description: "Leaves all your group DMs at once, quietly, keeping the ones you own or list",
   version: "0.4.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for LeaveAllGroups {
   async fn init() -> Result<(), String> {
      HELD.set(rebuild(&Options::load()));
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      if matches!(key, OptionsKey::Enabled | OptionsKey::Menu | OptionsKey::Commands) {
         HELD.set(Held::default());
         HELD.set(rebuild(&options));
      }
   }

   fn menu_action_visible(_tag: Hook, target: MenuTarget, _id: u64) -> bool {
      matches!(target, MenuTarget::Guild | MenuTarget::User)
   }

   async fn menu_action(_tag: Hook, _child: Option<u32>, _target: MenuTarget, _id: u64) {
      toast(&run().await);
   }

   async fn command_with(_tag: Hook, _arguments: Vec<Argument>, _place: Place) -> Outcome {
      Outcome::Reply(run().await)
   }
}
