mod logic;

use std::cell::RefCell;

use logic::{
   Copied,
   Picture,
};
use sunbird::plugin::{
   discord::get,
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   host::current_user,
   http::{
      Method,
      Request,
      fetch,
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
   ui::{
      Action,
      Choice,
      MenuAction,
      MenuTarget,
      add_menu_action,
      choose,
      copy,
      toast,
   },
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "label",
      title = "Menu row label",
      description = "The text of the row on a server's right-click menu",
      default = "Server Profile"
   )]
   label:    String,
   #[setting(
      key = "pictures",
      title = "Copy pictures too",
      description = "Paste also sets the copied server picture and banner, or takes yours off \
                     where the copy had none",
      default = true
   )]
   pictures: bool,
}

const COPY: u32 = 0;
const PASTE: u32 = 1;
const RESET: u32 = 2;

#[derive(Default)]
struct State {
   row:    Option<Action>,
   copied: Option<Copied>,
   busy:   bool,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn log(text: &str) {
   write(Level::Warn, &format!("server-profiles-toolbox: {text}"));
}

fn choice(label: &str, danger: bool) -> Choice {
   Choice {
      label: label.to_owned(),
      icon: None,
      danger,
   }
}

fn add_row(label: String) -> Result<(), String> {
   let row = MenuAction {
      row:         choice(&label, false),
      priority:    0,
      conditional: false,
      children:    vec![
         choice("Copy server profile", false),
         choice("Paste server profile", true),
         choice("Reset server profile", true),
      ],
   };
   let action = add_menu_action(0, MenuTarget::Guild, &row)
      .map_err(|err| format!("menu row: {}", err.name()))?;
   STATE.with_borrow_mut(|state| state.row = Some(action));
   Ok(())
}

fn text_cell(cell: Cell) -> Option<String> {
   match cell {
      Cell::Text(text) => Some(text),
      Cell::Blob(bytes) => String::from_utf8(bytes).ok(),
      _ => None,
   }
}

async fn guild_name(guild: u64) -> String {
   let query = "SELECT CAST(v AS TEXT) FROM guilds WHERE k = ? LIMIT 1".to_owned();
   let json = sql(query, vec![format!("{guild:020}")])
      .await
      .ok()
      .and_then(|rows| rows.rows.into_iter().next())
      .and_then(|row| row.into_iter().next())
      .and_then(text_cell)
      .and_then(|json| Value::parse(&json));
   json.and_then(|json| {
      json.get("name")
         .or_else(|| json.get("properties").and_then(|props| props.get("name")))
         .and_then(|name| name.text())
   })
   .unwrap_or_else(|| "this server".to_owned())
}

fn field(json: Option<&Value>, key: &str) -> Option<String> {
   json.and_then(|json| json.get(key)).and_then(|value| value.text())
}

/// This account's profile in `guild`, read as Discord's profile popout reads it. Discord answers
/// 400 to `@me` here, so the path names the account.
async fn read_profile(guild: u64) -> Result<Copied, String> {
   let user = current_user().ok_or("not signed in yet")?;
   let path = format!("/users/{user}/profile?guild_id={guild}");
   let response = get(path).await.map_err(|err| err.name().to_owned())?;
   if response.status != 200 {
      return Err(format!("Discord answered {}", response.status));
   }
   let json = Value::parse(&response.body).ok_or("Discord's answer wasn't JSON")?;
   let member = json.get("guild_member");
   let profile = json.get("guild_member_profile");
   let either = |key: &str| field(profile.as_ref(), key).or_else(|| field(member.as_ref(), key));
   Ok(Copied {
      guild,
      nick: field(member.as_ref(), "nick"),
      pronouns: either("pronouns"),
      bio: either("bio"),
      avatar: field(member.as_ref(), "avatar"),
      banner: either("banner"),
   })
}

/// The copied picture at `url`, or `Keep` with a note when it can't be had.
async fn picture(url: Option<String>, notes: &mut Vec<String>, what: &str) -> Picture {
   let Some(url) = url else { return Picture::Clear };
   let request = Request {
      method:  Method::Get,
      url:     url.clone(),
      headers: Vec::new(),
      body:    None,
   };
   match fetch(request).await {
      Ok(response) if response.status == 200 => match logic::data_uri(&response.body) {
         Some(uri) => Picture::Set(uri),
         None => {
            notes.push(format!("the {what} wasn't a picture"));
            Picture::Keep
         },
      },
      Ok(response) => {
         notes.push(format!("the {what} didn't download ({})", response.status));
         Picture::Keep
      },
      Err(err) => {
         notes.push(format!("the {what} didn't download ({})", String::from(err)));
         Picture::Keep
      },
   }
}

async fn patch(path: String, body: String) -> Result<(), String> {
   let request = Write {
      method: WriteMethod::Patch,
      path,
      body: Some(body),
   };
   match send(request).await {
      Ok(response) if (200..300).contains(&response.status) => Ok(()),
      Ok(response) => {
         let reason = Value::parse(&response.body)
            .and_then(|json| json.get("message"))
            .and_then(|message| message.text())
            .unwrap_or_default();
         Err(format!("Discord answered {} {reason}", response.status).trim().to_owned())
      },
      Err(err) => Err(err.name().to_owned()),
   }
}

async fn confirm(title: &str, body: String, yes: &str) -> bool {
   let options = vec![choice(yes, true), choice("Cancel", false)];
   choose(Some(title.to_owned()), Some(body), options).await == Some(0)
}

async fn copy_profile(guild: u64) -> Result<String, String> {
   let copied = read_profile(guild).await?;
   copy(&logic::clipboard(&copied));
   STATE.with_borrow_mut(|state| state.copied = Some(copied));
   Ok("Server profile copied".to_owned())
}

/// Sends both halves of a server profile, the member first; says what didn't take.
async fn send_profile(guild: u64, member: String, profile: String) -> Result<(), String> {
   let first = patch(format!("/guilds/{guild}/members/@me"), member).await;
   let second = patch(format!("/guilds/{guild}/profile/@me"), profile).await;
   match (first, second) {
      (Ok(()), Ok(())) => Ok(()),
      (Err(err), Ok(())) => Err(format!("nickname and picture: {err}")),
      (Ok(()), Err(err)) => Err(format!("bio, pronouns and banner: {err}")),
      (Err(one), Err(two)) => Err(format!("nickname and picture: {one}; bio: {two}")),
   }
}

async fn paste_profile(guild: u64) -> Result<String, String> {
   let Some(copied) = STATE.with_borrow(|state| state.copied.clone()) else {
      return Err("copy a server profile first".to_owned());
   };
   let user = current_user().ok_or("not signed in yet")?;
   let name = guild_name(guild).await;
   let pictures = Options::load().pictures;
   let mut summary = logic::paste_summary(&copied, &name);
   if !pictures {
      summary.push_str("\n(Pictures stay as they are.)");
   }
   if !confirm("Paste server profile?", summary, "Paste").await {
      return Ok(String::new());
   }
   let mut notes = Vec::new();
   let (avatar, banner) = if pictures {
      let avatar_url = copied.avatar.as_deref().map(|hash| logic::avatar_url(copied.guild, user, hash));
      let banner_url = copied.banner.as_deref().map(|hash| logic::banner_url(copied.guild, user, hash));
      (
         picture(avatar_url, &mut notes, "server picture").await,
         picture(banner_url, &mut notes, "server banner").await,
      )
   } else {
      (Picture::Keep, Picture::Keep)
   };
   let member = logic::member_body(&copied, &avatar);
   let profile = logic::profile_body(&copied, &banner);
   send_profile(guild, member, profile).await?;
   if notes.is_empty() {
      Ok("Server profile pasted".to_owned())
   } else {
      Ok(format!("Server profile pasted, but {}", notes.join(" and ")))
   }
}

async fn reset_profile(guild: u64) -> Result<String, String> {
   let name = guild_name(guild).await;
   let body = format!(
      "This empties your nickname, pronouns and bio in {name} and takes off your server picture \
       and banner, for everyone there, right away."
   );
   if !confirm("Reset server profile?", body, "Reset").await {
      return Ok(String::new());
   }
   let (member, profile) = logic::reset_bodies();
   send_profile(guild, member, profile).await?;
   Ok("Server profile reset".to_owned())
}

struct ServerProfilesToolbox;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway, discord_write, http],
   enabled: false,
   warning: "Paste and Reset change your server profile, after asking",
   description: "Copy, paste or reset your server profile from a server's right-click menu",
   version: "0.1.0",
   author: "Halo",
)]
impl Plugin for ServerProfilesToolbox {
   async fn init() -> Result<(), String> {
      add_row(Options::load().label)
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      if matches!(key, OptionsKey::Label)
         && let Err(err) = add_row(settings.label)
      {
         log(&err);
      }
   }

   async fn menu_action(_tag: u32, child: Option<u32>, target: MenuTarget, id: u64) {
      if target != MenuTarget::Guild {
         return;
      }
      if STATE.with_borrow_mut(|state| std::mem::replace(&mut state.busy, true)) {
         return;
      }
      let result = match child {
         Some(COPY) => copy_profile(id).await,
         Some(PASTE) => paste_profile(id).await,
         Some(RESET) => reset_profile(id).await,
         _ => Ok(String::new()),
      };
      STATE.with_borrow_mut(|state| state.busy = false);
      match result {
         Ok(done) if done.is_empty() => {},
         Ok(done) => toast(&done),
         Err(reason) => {
            log(&reason);
            toast(&format!("Server profile: {reason}"));
         },
      }
   }
}
