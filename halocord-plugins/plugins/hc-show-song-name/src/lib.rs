mod logic;

use std::cell::RefCell;

use exports::sunbird::plugin::rewrite_handler::Verdict;
use hcs_logic::json::string;
use logic::Song;
use sunbird::plugin::{
   gateway::{
      Filter,
      Payload,
      Subscription,
   },
   host::current_user,
   json::{
      Kind,
      Value,
   },
   log::{
      Level,
      write,
   },
   rewrite::intercept,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "format",
      title = "Status text",
      description = "What shows after \"Listening to\". Use {song}, {artist}, {album} and {app}",
      default = "{song}"
   )]
   format:       String,
   #[setting(
      key = "onlySpotify",
      title = "Only Spotify",
      description = "Leave other music apps showing their own name",
      default = false
   )]
   only_spotify: bool,
   #[setting(
      key = "memberList",
      title = "In the member list",
      description = "Show the song in server member lists",
      default = true
   )]
   member_list:  bool,
   #[setting(
      key = "friends",
      title = "For friends and DMs",
      description = "Show the song for friends, in DMs and on profiles",
      default = true
   )]
   friends:      bool,
   #[setting(
      key = "self",
      title = "For yourself",
      description = "Show your own song too",
      default = true
   )]
   own:          bool,
}

/// Every event that carries presences.
const EVENTS: [&str; 6] = [
   "PRESENCE_UPDATE",
   "GUILD_MEMBER_LIST_UPDATE",
   "GUILD_CREATE",
   "READY",
   "READY_SUPPLEMENTAL",
   "SESSIONS_REPLACE",
];

thread_local! {
   static HOOKS: RefCell<Vec<Subscription>> = const { RefCell::new(Vec::new()) };
}

fn text(value: &Value, key: &str) -> String {
   value.get(key).and_then(|field| field.text()).unwrap_or_default()
}

/// Renames the listening activities in one `activities` array.
fn rename(activities: Option<Value>, options: &Options) {
   let Some(activities) = activities.filter(|list| list.kind() == Kind::Array) else {
      return;
   };
   for activity in activities.items() {
      let kind = activity.get("type").and_then(|kind| kind.unsigned()).unwrap_or(0);
      let app = text(&activity, "name");
      if !logic::wanted(kind, &app, options.only_spotify) {
         continue;
      }
      let (song, artist) = (text(&activity, "details"), text(&activity, "state"));
      let album = activity.get("assets").map(|assets| text(&assets, "large_text")).unwrap_or_default();
      let found = Song { app: &app, song: &song, artist: &artist, album: &album };
      if let Some(name) = logic::label(&options.format, &found) {
         activity.set("name", &string(&name));
      }
   }
}

/// One presence object: `{ user: { id }, activities }` or `{ user_id, activities }`.
fn presence(presence: &Value, options: &Options, me: Option<u64>) {
   let user = presence
      .get("user")
      .and_then(|user| user.get("id"))
      .or_else(|| presence.get("user_id"))
      .and_then(|id| id.text().and_then(|text| text.parse().ok()).or_else(|| id.unsigned()));
   if user.is_some() && user == me && !options.own {
      return;
   }
   rename(presence.get("activities"), options);
}

fn each(list: Option<Value>, options: &Options, me: Option<u64>) {
   for item in list.filter(|list| list.kind() == Kind::Array).map(|list| list.items()).unwrap_or_default() {
      presence(&item, options, me);
   }
}

/// `merged_presences`: `friends` is a list, `guilds` a list of lists.
fn merged(json: &Value, options: &Options, me: Option<u64>) {
   let Some(merged) = json.get("merged_presences") else {
      return;
   };
   if options.friends {
      each(merged.get("friends"), options, me);
   }
   if options.member_list {
      for guild in merged.get("guilds").map(|guilds| guilds.items()).unwrap_or_default() {
         each(Some(guild), options, me);
      }
   }
}

fn member_list(json: &Value, options: &Options, me: Option<u64>) {
   for op in json.get("ops").map(|ops| ops.items()).unwrap_or_default() {
      let rows = op.get("items").map(|items| items.items()).unwrap_or_default();
      for row in rows.into_iter().chain(op.get("item")) {
         if let Some(found) = row.get("member").and_then(|member| member.get("presence")) {
            presence(&found, options, me);
         }
      }
   }
}

struct ShowSongName;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [rewrite],
   description: "Shows the song people listen to in place of \"Spotify\" in their status",
   version: "0.1.0",
   author: "HaloCord (from Equicord's ShowSongName)",
)]
impl Plugin for ShowSongName {
   async fn init() -> Result<(), String> {
      let mut hooks = Vec::with_capacity(EVENTS.len());
      for event in EVENTS {
         match intercept(0, event, Filter { channel: None, guild: None, author: None }) {
            Ok(hook) => hooks.push(hook),
            Err(err) => write(Level::Info, &format!("cannot watch {event}: {}", err.name())),
         }
      }
      if hooks.is_empty() {
         return Err("no presence events can be watched in this build".to_owned());
      }
      HOOKS.set(hooks);
      Ok(())
   }

   fn rewrite(_tag: u32, payload: &Payload) -> Verdict {
      let options = Options::load();
      let me = current_user();
      let json = payload.json();
      match payload.event().as_str() {
         "PRESENCE_UPDATE" => {
            let guild = payload.guild().is_some();
            if (guild && options.member_list) || (!guild && options.friends) {
               presence(&json, &options, me);
            }
         },
         "GUILD_MEMBER_LIST_UPDATE" if options.member_list => member_list(&json, &options, me),
         "GUILD_CREATE" if options.member_list => each(json.get("presences"), &options, me),
         "READY" | "READY_SUPPLEMENTAL" => {
            if options.friends {
               each(json.get("presences"), &options, me);
            }
            merged(&json, &options, me);
            // Your own sessions: a song already playing on another device when Discord starts.
            if options.own {
               for session in json.get("sessions").filter(|list| list.kind() == Kind::Array).map(|list| list.items()).unwrap_or_default() {
                  rename(session.get("activities"), &options);
               }
            }
         },
         "SESSIONS_REPLACE" if options.own => {
            for session in json.items() {
               rename(session.get("activities"), &options);
            }
         },
         _ => {},
      }
      Verdict::Keep
   }
}
