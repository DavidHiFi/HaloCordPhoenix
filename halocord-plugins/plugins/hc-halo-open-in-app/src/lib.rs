//! Open In App (Vencord's OpenInApp idea): Spotify, TIDAL, Apple Music, Deezer and Steam links in
//! a message open in their desktop app from the message's menu, and `discord.com/channels` links
//! open in Sunbird itself, through Halo's Sunbird open-link patch (#5).
mod logic;

use std::cell::RefCell;

use logic::App;
use sunbird::plugin::{
   discord::get,
   entities::Message,
   host::{
      current_user,
      sunbird_version,
   },
   json::Value,
   log::{
      Level,
      write,
   },
   ui::{
      Action,
      Choice,
      MessageAction,
      UiError,
      add_message_action,
      open_url,
      toast,
   },
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "spotify",
      title = "Spotify",
      description = "Open in Spotify on messages with Spotify links. Off: no Spotify app on this computer yet",
      default = false
   )]
   spotify: bool,
   #[setting(
      key = "tidal",
      title = "TIDAL",
      description = "Open in TIDAL on messages with TIDAL links. Off: no TIDAL app on this computer yet",
      default = false
   )]
   tidal:   bool,
   #[setting(
      key = "appleMusic",
      title = "Apple Music",
      description = "Open in Apple Music on messages with Apple Music links (music:// links). Off: Apple has no Linux app",
      default = false
   )]
   apple:   bool,
   #[setting(
      key = "deezer",
      title = "Deezer",
      description = "Open in Deezer on messages with Deezer links. Off: no Deezer app on this computer yet",
      default = false
   )]
   deezer:  bool,
   #[setting(
      key = "steam",
      title = "Steam",
      description = "Open in Steam on messages with Steam store or community links (the Steam app is installed)",
      default = true
   )]
   steam:   bool,
   #[setting(
      key = "sunbird",
      title = "Discord links",
      description = "Open in HaloCord on messages with discord.com/channels links, never the browser",
      default = true
   )]
   sunbird: bool,
}

impl Options {
   const fn wants(&self, app: App) -> bool {
      match app {
         App::Spotify => self.spotify,
         App::Tidal => self.tidal,
         App::AppleMusic => self.apple,
         App::Deezer => self.deezer,
         App::Steam => self.steam,
         App::Sunbird => self.sunbird,
      }
   }
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Spotify,
   Tidal,
   AppleMusic,
   Deezer,
   Steam,
   Sunbird,
}

impl Hook {
   const fn app(self) -> App {
      match self {
         Self::Spotify => App::Spotify,
         Self::Tidal => App::Tidal,
         Self::AppleMusic => App::AppleMusic,
         Self::Deezer => App::Deezer,
         Self::Steam => App::Steam,
         Self::Sunbird => App::Sunbird,
      }
   }

   const fn of(app: App) -> Self {
      match app {
         App::Spotify => Self::Spotify,
         App::Tidal => Self::Tidal,
         App::AppleMusic => Self::AppleMusic,
         App::Deezer => Self::Deezer,
         App::Steam => Self::Steam,
         App::Sunbird => Self::Sunbird,
      }
   }
}

thread_local! {
   static ROWS: RefCell<Vec<Action>> = const { RefCell::new(Vec::new()) };
   /// Apps this Sunbird refused to open, already told once.
   static TOLD: RefCell<Vec<App>> = const { RefCell::new(Vec::new()) };
}

fn say(level: Level, text: &str) {
   write(level, &format!("open-in-app: {text}"));
}

/// Whether this Sunbird opens app links and `discord.com/channels` links in itself, through a
/// command runner inside Discord's runtime: Halo's build (its version ends in `-halo`), or any
/// build that grants the `app-links` and `commands-in-runtime` capability tweaks, which change
/// nothing and are let go at once. Stock Sunbird would hand them to the browser.
fn opens_channels() -> bool {
   capable(&["app-links", "commands-in-runtime"])
}

/// Halo's build, or one that grants every capability tweak in `names`, cached for the plugin's
/// life. A build without one refuses its name without asking Discord anything.
fn capable(names: &[&str]) -> bool {
   thread_local! {
      static KNOWN: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
   }
   KNOWN.with(|known| {
      if let Some(capable) = known.get() {
         return capable;
      }
      let capable = logic::private_build(&sunbird_version())
         || names.iter().all(|name| sunbird::plugin::tweaks::take(name).is_ok());
      known.set(Some(capable));
      capable
   })
}

/// Adds a menu row for each app switched on, replacing the ones before.
fn add_rows(options: &Options) {
   ROWS.with_borrow_mut(Vec::clear);
   let mut rows = Vec::new();
   for app in App::ALL {
      if !options.wants(app) || (app == App::Sunbird && !opens_channels()) {
         continue;
      }
      let row = MessageAction {
         row:         Choice {
            label:  format!("Open in {}", app.name()),
            icon:   None,
            danger: false,
         },
         priority:    0,
         conditional: true,
         children:    Vec::new(),
      };
      match add_message_action(Hook::of(app).into(), &row) {
         Ok(action) => rows.push(action),
         Err(err) => say(Level::Warn, &format!("no {} row: {}", app.name(), err.name())),
      }
   }
   ROWS.with_borrow_mut(|kept| *kept = rows);
}

/// The message's text and the links of its embeds and forwarded messages.
fn text_of(message: &Message) -> String {
   let mut text = message.content().unwrap_or_default();
   for embed in message.embeds() {
      if let Some(url) = embed.url() {
         text.push('\n');
         text.push_str(&url);
      }
   }
   for snapshot in message.snapshots() {
      text.push('\n');
      text.push_str(&snapshot.content().unwrap_or_default());
   }
   text
}

/// Whether the channel a Discord link names is one `select_channel` may open: text, DM, group
/// DM or announcement. Opening a voice or stage channel could join its call, and the open-link
/// loader patch (#5) opens whatever the link names.
async fn safe_to_open(link: &str) -> Result<(), String> {
   let channel = logic::channel_of(link).ok_or("no channel in the link")?;
   let response = get(format!("/channels/{channel}")).await.map_err(|err| err.name().to_owned())?;
   if response.status != 200 {
      return Err(format!("Discord answered {} for that channel", response.status));
   }
   let kind = Value::parse(&response.body)
      .and_then(|json| json.get("type")?.unsigned())
      .ok_or("that channel has no type")?;
   if logic::safe_channel(kind) {
      Ok(())
   } else {
      Err(format!("it is a voice, stage or other channel (type {kind}), which opening could join"))
   }
}

async fn open(app: App, text: String) {
   let found = logic::links_for(&text, app);
   let Some(first) = found.first() else {
      toast(&format!("This message has no {} link", app.name()));
      return;
   };
   if app == App::Sunbird {
      let user = current_user();
      if let Err(why) = safe_to_open(&first.app_link).await {
         say(Level::Info, &format!("a channel link was not opened: {why}"));
         toast("Not opened: that link isn't a text channel or DM");
         return;
      }
      // The channel opens for the account in front: a switch while it checked stops it.
      if current_user() != user {
         toast("You switched accounts, so the link wasn't opened");
         return;
      }
   }
   let refused = match open_url(&first.app_link) {
      Ok(()) => {
         if found.len() > 1 {
            toast(&format!("Opened the first of {} {} links", found.len(), app.name()));
         }
         return;
      },
      Err(err) => err,
   };
   if app == App::Sunbird {
      say(Level::Warn, &format!("a channel link did not open: {}", refused.name()));
      toast("Couldn't open that channel in HaloCord");
      return;
   }
   // This Sunbird does not take the app's links (an older build): the web page still works.
   let opened = open_url(&first.web).is_ok();
   let first_time = TOLD.with_borrow_mut(|told| {
      let new = !told.contains(&app);
      if new {
         told.push(app);
      }
      new
   });
   if first_time {
      say(Level::Info, &format!("{} links refused ({}); opening the web page", app.name(), refused.name()));
   }
   let why = if matches!(refused, UiError::Refused | UiError::Failed) {
      "this HaloCord build cannot open its app links yet"
   } else {
      "the app link didn't open"
   };
   toast(&if opened {
      format!("{}: {why}; opened in the browser", app.name())
   } else {
      format!("{}: {why}", app.name())
   });
}

struct OpenInApp;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   enabled: false,
   grants: [http, discord_read],
   description: "Open In App: Spotify, TIDAL, Apple Music, Deezer and Steam links open in their app, and Discord links in HaloCord, from the message's menu",
   version: "0.1.1",
   author: "Halo",
   tags: Hook,
)]
impl Plugin for OpenInApp {
   async fn init() -> Result<(), String> {
      add_rows(&Options::load());
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, settings: Options) {
      add_rows(&settings);
   }

   fn action_visible(tag: Hook, message: &Message) -> bool {
      let app = tag.app();
      Options::load().wants(app) && !logic::links_for(&text_of(message), app).is_empty()
   }

   async fn message_action(tag: Hook, _child: Option<u32>, message: &Message) {
      let text = text_of(message);
      open(tag.app(), text).await;
   }
}
