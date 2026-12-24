mod logic;

use std::cell::RefCell;

use logic::{
   Activity,
   Button,
   Cache,
   Target,
   Wanted,
};
use sunbird::plugin::{
   discord::get,
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   json::{
      Kind,
      Value,
   },
   log::{
      Level,
      write,
   },
   ui::{
      Action,
      Choice,
      MenuAction,
      MenuTarget,
      add_menu_action,
      choose,
      copy,
      open_url,
      toast,
   },
};

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Act {
   #[choice(value = "copy", label = "Copy the link")]
   Copy,
   #[choice(value = "open", label = "Open it in the browser")]
   Open,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "label",
      title = "Menu row label",
      description = "The text of the row on a person's right-click menu",
      default = "Copy Status Link"
   )]
   label:      String,
   #[setting(
      key = "action",
      title = "When you pick a link",
      description = "Copy it, or open it in your browser",
      default = Act::Copy
   )]
   action:     Act,
   #[setting(
      key = "buttons",
      title = "Activity buttons",
      description = "Offer the links behind buttons like \"Join\" or \"Watch\"",
      default = true
   )]
   buttons:    bool,
   #[setting(
      key = "streams",
      title = "Stream links",
      description = "Offer the link of someone who is live",
      default = true
   )]
   streams:    bool,
   #[setting(
      key = "songs",
      title = "Spotify songs",
      description = "Offer the Spotify link of the song someone listens to",
      default = true
   )]
   songs:      bool,
   #[setting(
      key = "askAlways",
      title = "Always ask which link",
      description = "Show the list even when there is only one link",
      default = false
   )]
   ask_always: bool,
   #[setting(
      key = "noPreview",
      title = "No preview card",
      description = "Wrap the copied link in < > so Discord shows it as a plain link when you paste it",
      default = false
   )]
   no_preview: bool,
   #[setting(
      key = "toast",
      title = "Say when copied",
      description = "Show a short note after the link is copied",
      default = true
   )]
   toast:      bool,
}

impl Options {
   fn wanted(&self) -> Wanted {
      Wanted { buttons: self.buttons, streams: self.streams, songs: self.songs }
   }
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Presence,
   Guild,
   List,
   Ready,
   Row,
}

#[derive(Default)]
struct State {
   cache: Cache,
   hooks: Vec<Subscription>,
   row:   Option<Action>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

fn text(value: &Value, key: &str) -> Option<String> {
   value.get(key)?.text().filter(|text| !text.is_empty())
}

fn snowflake(value: &Value) -> Option<u64> {
   value.text().and_then(|text| text.parse().ok()).or_else(|| value.unsigned())
}

/// A session id goes into a URL path, so only plain ones are used.
fn session(value: &Value) -> Option<String> {
   text(value, "session_id").filter(|id| !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'))
}

fn activity(value: &Value) -> Activity {
   let urls: Vec<String> = value
      .get("metadata")
      .and_then(|metadata| metadata.get("button_urls"))
      .filter(|list| list.kind() == Kind::Array)
      .map(|list| list.items().iter().map(|url| url.text().unwrap_or_default()).collect())
      .unwrap_or_default();
   let buttons: Vec<Button> = value
      .get("buttons")
      .filter(|list| list.kind() == Kind::Array)
      .map(|list| list.items())
      .unwrap_or_default()
      .into_iter()
      .enumerate()
      .filter_map(|(index, button)| {
         let made = match button.kind() {
            Kind::Text => Button { index, label: button.text().filter(|label| !label.is_empty())?, url: None },
            Kind::Object => Button { index, label: text(&button, "label")?, url: text(&button, "url") },
            _ => return None,
         };
         // The index is the button's place in the presence's own list, before any is skipped.
         Some(logic::with_metadata_url(made, &urls))
      })
      .collect();
   let spotify = text(value, "id").is_some_and(|id| id.starts_with("spotify:"))
      || value.get("party").and_then(|party| text(&party, "id")).is_some_and(|id| id.starts_with("spotify:"));
   Activity {
      kind: value.get("type").and_then(|kind| kind.unsigned()).unwrap_or(0),
      name: text(value, "name").unwrap_or_default(),
      details: text(value, "details"),
      url: text(value, "url"),
      sync_id: text(value, "sync_id"),
      session: session(value),
      app: value.get("application_id").as_ref().and_then(snowflake),
      buttons,
      spotify,
   }
}

/// Remembers the links in one presence: `{ user: { id }, activities }` or `{ user_id, activities }`.
fn remember(state: &mut State, presence: &Value, user: Option<u64>) {
   let user = user.or_else(|| {
      presence.get("user").and_then(|user| user.get("id")).or_else(|| presence.get("user_id")).as_ref().and_then(snowflake)
   });
   let Some(user) = user else {
      return;
   };
   let Some(list) = presence.get("activities").filter(|list| list.kind() == Kind::Array) else {
      return;
   };
   let activities: Vec<Activity> = list.items().iter().map(activity).collect();
   state.cache.put(user, logic::links(user, &activities));
}

fn each(state: &mut State, list: Option<Value>) {
   for presence in list.filter(|list| list.kind() == Kind::Array).map(|list| list.items()).unwrap_or_default() {
      remember(state, &presence, None);
   }
}

fn add_row(label: String) {
   let row = MenuAction {
      row:         Choice { label, icon: None, danger: false },
      priority:    0,
      conditional: true,
      children:    Vec::new(),
   };
   let made = add_menu_action(Hook::Row.into(), MenuTarget::User, &row);
   if let Err(err) = &made {
      write(Level::Warn, &format!("menu row: {}", err.name()));
   }
   STATE.with_borrow_mut(|state| state.row = made.ok());
}

async fn resolve(target: Target) -> Result<String, String> {
   match target {
      Target::Url(url) => Ok(url),
      Target::Button { user, session, app, index } => {
         let response = get(logic::metadata_path(user, &session, app))
            .await
            .map_err(|err| format!("could not ask Discord ({})", err.name()))?;
         if response.status != 200 {
            return Err(format!("Discord did not give the link (HTTP {})", response.status));
         }
         let body = Value::parse(&response.body).ok_or("Discord sent something unreadable")?;
         body
            .get("button_urls")
            .map(|list| list.items())
            .unwrap_or_default()
            .get(index)
            .and_then(Value::text)
            .filter(|url| logic::web(url))
            .ok_or_else(|| "that button has no web link".to_owned())
      },
   }
}

struct CopyStatusUrls;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway, discord_read],
   description: "Adds Copy Status Link to a person's right-click menu, for the links behind their activity buttons, stream or Spotify song",
   version: "0.1.1",
   author: "HaloCord (from Equicord's CopyStatusUrls)",
   tags: Hook,
)]
impl Plugin for CopyStatusUrls {
   async fn init() -> Result<(), String> {
      let all = || Filter { channel: None, guild: None, author: None };
      let mut hooks = Vec::new();
      for (hook, event) in [
         (Hook::Presence, "PRESENCE_UPDATE"),
         (Hook::Guild, "GUILD_CREATE"),
         (Hook::Guild, "GUILD_MEMBERS_CHUNK"),
         (Hook::List, "GUILD_MEMBER_LIST_UPDATE"),
         (Hook::Ready, "READY"),
         (Hook::Ready, "READY_SUPPLEMENTAL"),
      ] {
         match subscribe(hook.into(), event, all()) {
            Ok(made) => hooks.push(made),
            Err(err) => write(Level::Info, &format!("cannot watch {event}: {}", err.name())),
         }
      }
      STATE.with_borrow_mut(|state| state.hooks = hooks);
      add_row(Options::load().label);
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      if key == OptionsKey::Label {
         add_row(settings.label);
      }
   }

   async fn gateway_event(tag: Hook, payload: &Payload) {
      let json = payload.json();
      STATE.with_borrow_mut(|state| match tag {
         Hook::Presence => remember(state, &json, None),
         Hook::Guild => each(state, json.get("presences")),
         Hook::List => {
            for op in json.get("ops").map(|ops| ops.items()).unwrap_or_default() {
               let rows = op.get("items").map(|items| items.items()).unwrap_or_default();
               for row in rows.into_iter().chain(op.get("item")) {
                  let Some(member) = row.get("member") else {
                     continue;
                  };
                  let user = member.get("user").and_then(|user| user.get("id")).as_ref().and_then(snowflake);
                  if let Some(presence) = member.get("presence") {
                     remember(state, &presence, user);
                  }
               }
            }
         },
         Hook::Ready => {
            if payload.event() == "READY" {
               state.cache.clear();
            }
            each(state, json.get("presences"));
            if let Some(merged) = json.get("merged_presences") {
               each(state, merged.get("friends"));
               for guild in merged.get("guilds").map(|guilds| guilds.items()).unwrap_or_default() {
                  each(state, Some(guild));
               }
            }
         },
         Hook::Row => {},
      });
   }

   fn menu_action_visible(_tag: Hook, target: MenuTarget, id: u64) -> bool {
      let wanted = Options::load().wanted();
      target == MenuTarget::User && STATE.with_borrow(|state| state.cache.get(id).iter().any(|link| link.enabled(wanted)))
   }

   fn menu_children(_tag: Hook, _target: MenuTarget, _id: u64) -> Vec<Choice> {
      Vec::new()
   }

   async fn menu_action(_tag: Hook, _child: Option<u32>, _target: MenuTarget, id: u64) {
      let options = Options::load();
      let wanted = options.wanted();
      let links: Vec<_> = STATE.with_borrow(|state| {
         state.cache.get(id).iter().filter(|link| link.enabled(wanted)).cloned().collect()
      });
      let picked = if links.len() == 1 && !options.ask_always {
         links.into_iter().next()
      } else if links.is_empty() {
         None
      } else {
         let rows = links.iter().map(|link| Choice { label: link.label.clone(), icon: None, danger: false }).collect();
         let at = choose(Some("Which link?".to_owned()), None, rows).await;
         at.and_then(|at| links.into_iter().nth(at as usize))
      };
      let Some(link) = picked else {
         return;
      };
      let url = match resolve(link.target).await {
         Ok(url) => url,
         Err(why) => {
            toast(&format!("Copy Status Link: {why}"));
            return;
         },
      };
      match options.action {
         Act::Open => {
            if let Err(err) = open_url(&url) {
               toast(&format!("Copy Status Link: could not open it ({})", err.name()));
            }
         },
         Act::Copy => {
            copy(&if options.no_preview { hcs_logic::no_preview(&url) } else { url });
            if options.toast {
               toast(&format!("Copied {}", link.label));
            }
         },
      }
   }
}
