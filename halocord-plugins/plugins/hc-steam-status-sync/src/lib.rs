//! Steam Status Sync (Equicord's SteamStatusSync idea): when your Discord
//! status changes, Steam chat is told to match, through Steam's own
//! `steam://friends/status/` link. Pick what each of your four statuses
//! becomes on Steam, or leave Steam alone for that one.
mod logic;

use sunbird::plugin::{
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   json::Value,
   log::{
      Level,
      write,
   },
   ui::open_url,
};
use sunbird_sdk::Event;

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Steam {
   #[choice(value = "online", label = "Online")]
   Online,
   #[choice(value = "away", label = "Away")]
   Away,
   #[choice(value = "invisible", label = "Invisible")]
   Invisible,
   #[choice(value = "offline", label = "Offline (disconnect Steam chat)")]
   Offline,
   #[choice(value = "none", label = "Disabled")]
   None,
}

impl Steam {
   fn name(self) -> &'static str {
      match self {
         Steam::Online => "online",
         Steam::Away => "away",
         Steam::Invisible => "invisible",
         Steam::Offline => "offline",
         Steam::None => "none",
      }
   }
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "onlineStatus",
      title = "When you are Online",
      description = "Steam status when your Discord status is Online",
      default = Steam::Online
   )]
   online: Steam,
   #[setting(
      key = "idleStatus",
      title = "When you are Idle",
      description = "Steam status when your Discord status is Idle",
      default = Steam::Away
   )]
   idle: Steam,
   #[setting(
      key = "dndStatus",
      title = "When you are Do Not Disturb",
      description = "Steam status when your Discord status is Do Not Disturb",
      default = Steam::None
   )]
   dnd: Steam,
   #[setting(
      key = "invisibleStatus",
      title = "When you are Invisible",
      description = "Steam status when your Discord status is Invisible",
      default = Steam::Invisible
   )]
   invisible: Steam,
   #[setting(
      key = "goInvisibleIfActivityIsHidden",
      title = "Invisible when game activity is hidden",
      description = "Always go invisible on Steam when Discord hides what you are playing",
      default = false
   )]
   hide_means_invisible: bool,
}

const PROTO: u32 = 0;

thread_local! {
   static HOOK: std::cell::RefCell<Option<Subscription>> = const { std::cell::RefCell::new(None) };
}

/// The status and show-current-game flag inside a settings proto update.
fn read(json: &Value) -> Option<(String, bool)> {
   let status = json
      .get("settings")?
      .get("proto")?
      .get("status")?;
   let value = status.get("status")?.get("value")?.text()?;
   let show_game = status
      .get("show_current_game")
      .and_then(|flag| flag.get("value"))
      .and_then(|flag| flag.boolean())
      .unwrap_or(true);
   Some((value, show_game))
}

fn tell(steam: &str) {
   let Some(url) = logic::uri(steam) else { return };
   match open_url(&url) {
      Ok(()) => write(Level::Info, &format!("steam-status-sync: Steam status set to {steam}")),
      Err(err) => write(
         Level::Warn,
         &format!("steam-status-sync: Steam was not told ({})", err.name()),
      ),
   }
}

struct SteamStatusSync;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway, http],
   enabled: false,
   warning: "Opens Steam on this computer to change your Steam chat status when your Discord status changes",
   description: "Steam Status Sync: your Discord status sets your Steam chat status too",
   version: "0.1.0",
   author: "Halo (from Equicord's SteamStatusSync)",
)]
impl Plugin for SteamStatusSync {
   async fn init() -> Result<(), String> {
      let all = Filter { channel: None, guild: None, author: None };
      let hook = subscribe(PROTO, Event::UserSettingsProtoUpdate.name(), all)
         .map_err(|err| err.name().to_owned())?;
      HOOK.with_borrow_mut(|held| *held = Some(hook));
      Ok(())
   }

   async fn gateway_event(_tag: u32, payload: &Payload) {
      let Some((discord, show_game)) = read(&payload.json()) else { return };
      let options = Options::load();
      if options.hide_means_invisible && !show_game {
         tell("invisible");
         return;
      }
      let settings = [
         options.online.name(),
         options.idle.name(),
         options.dnd.name(),
         options.invisible.name(),
      ];
      // The update carries only the field that changed; proto status rides
      // along with the current value.
      let Some(steam) = logic::mapped(&discord, settings) else { return };
      tell(steam);
   }
}
