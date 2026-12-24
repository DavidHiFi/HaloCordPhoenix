mod logic;
#[path = "../../shared/window.rs"]
mod window;

use std::{
   cell::RefCell,
   collections::HashMap,
};

use exports::sunbird::plugin::ui_handler::Event;

use logic::{
   Shape,
   Still,
};
use sunbird::plugin::{
   discord::{
      Interceptor,
      Method,
      Request,
      Route,
      get,
      observe,
   },
   entities::Body,
   http,
   json::Value,
   types::{
      Icon,
      Place,
   },
   ui::{
      Action,
      ButtonStyle,
      Choice,
      DialogSize,
      MenuAction,
      MenuTarget,
      Mounted,
      Space,
      UiError,
      add_menu_action,
      copy,
      current_place,
      open_url,
      save_file,
      toast,
   },
};
use sunbird_sdk::Api;

#[derive(Clone, Copy, sunbird_sdk::Choice)]
enum Format {
   #[choice(value = "png", label = "PNG")]
   Png,
   #[choice(value = "webp", label = "WebP")]
   Webp,
   #[choice(value = "jpg", label = "JPEG")]
   Jpg,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "grouped",
      title = "Put the rows in one group",
      description = "Show one row on a person's right-click menu that opens to the rest",
      default = false
   )]
   grouped:  bool,
   #[setting(
      key = "copyRows",
      title = "Copy link rows",
      description = "Add rows that copy the avatar's and the banner's link. A group always has them",
      default = false
   )]
   copying:  bool,
   #[setting(
      key = "label",
      title = "Group label",
      description = "The text of the row when the rows are in one group",
      default = "Profile Media"
   )]
   label:    String,
   #[setting(
      key = "size",
      title = "Picture size",
      description = "Width in pixels, rounded to the nearest size Discord serves (16 to 4096)",
      default = 4096.0
   )]
   size:     f64,
   #[setting(
      key = "format",
      title = "Still picture type",
      description = "The file type for pictures that do not move",
      default = Format::Png
   )]
   format:   Format,
   #[setting(
      key = "animated",
      title = "Keep animations",
      description = "Give moving avatars and banners as GIFs",
      default = true
   )]
   animated: bool,
   #[setting(
      key = "serverProfile",
      title = "Prefer server profile",
      description = "In a server, use the person's server avatar and banner when they set one",
      default = false
   )]
   server:   bool,
   #[setting(
      key = "toast",
      title = "Say what happened",
      description = "Show a short note after a link is copied or a picture is saved",
      default = true
   )]
   toast:    bool,
}

const VIEW_AVATAR: u32 = 0;
const SAVE_AVATAR: u32 = 1;
const VIEW_BANNER: u32 = 2;
const SAVE_BANNER: u32 = 3;
const COPY_AVATAR: u32 = 4;
const COPY_BANNER: u32 = 5;
const GROUP: u32 = 6;
const LOADED: u32 = 7;
const WINDOW: u32 = 8;
const OPEN: u32 = 9;
const SAVE: u32 = 10;
const COPY: u32 = 11;

const ROWS: [(u32, &str, &str); 6] = [
   (VIEW_AVATAR, "View Avatar", "Images"),
   (SAVE_AVATAR, "Download Avatar", "Download"),
   (VIEW_BANNER, "View Banner", "Images"),
   (SAVE_BANNER, "Download Banner", "Download"),
   (COPY_AVATAR, "Copy Avatar Link", "link"),
   (COPY_BANNER, "Copy Banner Link", "link"),
];

/// A picture to show, save or copy.
#[derive(Clone)]
struct Picture {
   url:    String,
   name:   String,
   banner: bool,
}

thread_local! {
   static ROW: RefCell<Vec<Action>> = const { RefCell::new(Vec::new()) };
   static WATCH: RefCell<Option<Interceptor>> = const { RefCell::new(None) };
   /// Whether each person whose profile was loaded has a banner.
   static BANNERS: RefCell<HashMap<u64, bool>> = RefCell::new(HashMap::new());
   static SHOWN: RefCell<Option<(Mounted, Picture)>> = const { RefCell::new(None) };
}

const fn about_banner(row: u32) -> bool {
   matches!(row, VIEW_BANNER | SAVE_BANNER | COPY_BANNER)
}

fn choice(label: &str, icon: &str) -> Choice {
   Choice {
      label:  label.to_owned(),
      icon:   Some(Icon::Mana(icon.to_owned())),
      danger: false,
   }
}

fn add_rows(options: &Options) -> Result<(), String> {
   ROW.set(Vec::new());
   let add = |tag: u32, row: Choice, conditional: bool, children: Vec<Choice>| {
      add_menu_action(tag, MenuTarget::User, &MenuAction { row, priority: 0, conditional, children })
         .map_err(|err| format!("menu row: {}", err.name()))
   };
   let rows = if options.grouped {
      let children = ROWS.iter().map(|(_, label, icon)| choice(label, icon)).collect();
      vec![add(GROUP, choice(&options.label, "Images"), false, children)?]
   } else {
      ROWS
         .iter()
         .filter(|(tag, ..)| options.copying || !matches!(*tag, COPY_AVATAR | COPY_BANNER))
         .map(|(tag, label, icon)| add(*tag, choice(label, icon), about_banner(*tag), Vec::new()))
         .collect::<Result<Vec<_>, _>>()?
   };
   ROW.set(rows);
   Ok(())
}

/// Notes whether a loaded profile has a banner of either kind.
fn learn(user: u64, profile: &Value) {
   let has = |key: &str| hash(profile.get(key).as_ref(), "banner").is_some();
   let banner = has("user") || has("user_profile") || has("guild_member_profile");
   BANNERS.with_borrow_mut(|known| known.insert(user, banner));
}

fn say(text: &str) {
   if Options::load().toast {
      toast(text);
   }
}

fn hash(value: Option<&Value>, key: &str) -> Option<String> {
   value?.get(key)?.text().filter(|hash| !hash.is_empty())
}

/// The picture the pressed row asks for, or the note to show instead.
async fn find(user: u64, wants_banner: bool, options: &Options) -> Result<Picture, String> {
   let guild = options.server.then(|| current_place().guild).flatten();
   let path = match guild {
      Some(guild) => format!("/users/{user}/profile?guild_id={guild}"),
      None => format!("/users/{user}/profile"),
   };
   let profile = match get(path).await {
      Ok(response) if response.status == 200 => Value::parse(&response.body),
      Ok(response) => return Err(format!("Could not read the profile (HTTP {})", response.status)),
      Err(err) => return Err(format!("Could not read the profile: {}", err.name())),
   };
   let Some(profile) = profile else {
      return Err("Could not read the profile".to_owned());
   };
   learn(user, &profile);
   let shape = Shape {
      size:     logic::snap_size(options.size),
      still:    match options.format {
         Format::Png => Still::Png,
         Format::Webp => Still::Webp,
         Format::Jpg => Still::Jpg,
      },
      animated: options.animated,
   };
   let person = profile.get("user");
   let member = profile.get("guild_member_profile");
   let member_avatar = profile.get("guild_member").and_then(|member| hash(Some(&member), "avatar"));
   let url = if wants_banner {
      match (guild, hash(member.as_ref(), "banner")) {
         (Some(guild), Some(found)) => logic::server_banner(guild, user, &found, shape),
         _ => hash(person.as_ref(), "banner")
            .map(|found| logic::banner(user, &found, shape))
            .ok_or_else(|| "They have no banner".to_owned())?,
      }
   } else if let (Some(guild), Some(found)) = (guild, member_avatar) {
      logic::server_avatar(guild, user, &found, shape)
   } else {
      logic::avatar(user, hash(person.as_ref(), "avatar").as_deref(), shape)
   };
   let who = hash(person.as_ref(), "username").unwrap_or_else(|| user.to_string());
   let name = logic::file_name(if wants_banner { "banner" } else { "avatar" }, &who, &url);
   Ok(Picture { url, name, banner: wants_banner })
}

fn show(picture: &Picture) -> Result<(), UiError> {
   let (title, size, width, height) = if picture.banner {
      ("Banner", DialogSize::Large, 560, 224)
   } else {
      ("Avatar", DialogSize::Medium, 384, 384)
   };
   let image = window::image(&logic::preview(&picture.url), width, height)?;
   let root = window::tagged_column(WINDOW, Space::Md, vec![window::cell(vec![image])?])?;
   let footer = window::row(Space::Sm, vec![
      window::button(COPY, "Copy link", ButtonStyle::Secondary)?,
      window::button(OPEN, "Open in browser", ButtonStyle::Secondary)?,
      window::button(SAVE, "Download", ButtonStyle::Primary)?,
   ])?;
   let mounted = window::open(title, size, &root, Some(&footer))?;
   SHOWN.set(Some((mounted, picture.clone())));
   Ok(())
}

async fn download(picture: &Picture) {
   let request = http::Request {
      method:  http::Method::Get,
      url:     picture.url.clone(),
      headers: Vec::new(),
      body:    None,
   };
   let bytes = match http::fetch(request).await {
      Ok(answer) if answer.status == 200 => answer.body,
      _ => {
         toast("Failed to download image");
         return;
      },
   };
   match save_file(picture.name.clone(), bytes).await {
      Ok(true) => say(&format!("Saved {}", picture.name)),
      Ok(false) => {},
      Err(_) => toast("Failed to download image"),
   }
}

fn copy_link(picture: &Picture) {
   copy(&picture.url);
   say(if picture.banner { "Banner link copied" } else { "Avatar link copied" });
}

fn browse(picture: &Picture) {
   if open_url(&picture.url).is_err() {
      copy(&picture.url);
      say("Could not open the picture, so its link was copied");
   }
}

struct ProfileMedia;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [discord_read, http],
   description: "View and download people's avatars and banners at full size from the right-click menu",
   version: "0.2.0",
   author: "DavidHiFi",
)]
impl Plugin for ProfileMedia {
   async fn init() -> Result<(), String> {
      let route = Route { method: Some(Method::Get), endpoint: Api::Profile.into() };
      WATCH.set(Some(observe(LOADED, &route)));
      add_rows(&Options::load())
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      if matches!(key, OptionsKey::Label | OptionsKey::Grouped | OptionsKey::Copying) {
         let _ = add_rows(&settings);
      }
   }

   async fn discord_response(_tag: u32, request: Request, status: u16, body: &Body) {
      if status == 200
         && let (Some(user), Some(profile)) = (request.user, body.json())
      {
         learn(user, &profile);
      }
   }

   /// Banner rows go away for someone known to have none. Until their profile was loaded they
   /// stay, and pressing one says so.
   fn menu_action_visible(tag: u32, _target: MenuTarget, id: u64) -> bool {
      !about_banner(tag) || BANNERS.with_borrow(|known| known.get(&id).copied()).unwrap_or(true)
   }

   async fn menu_action(tag: u32, child: Option<u32>, _target: MenuTarget, id: u64) {
      let row = if tag == GROUP { child.unwrap_or(VIEW_AVATAR) } else { tag };
      let picture = match find(id, about_banner(row), &Options::load()).await {
         Ok(picture) => picture,
         Err(note) => {
            toast(&note);
            return;
         },
      };
      match row {
         SAVE_AVATAR | SAVE_BANNER => download(&picture).await,
         COPY_AVATAR | COPY_BANNER => copy_link(&picture),
         _ if show(&picture).is_err() => browse(&picture),
         _ => {},
      }
   }

   async fn ui_event(tag: u32, event: Event, _place: Place) {
      if matches!(event, Event::Dismissed) {
         SHOWN.set(None);
         return;
      }
      let Some(picture) = SHOWN.with_borrow(|shown| shown.as_ref().map(|(_, picture)| picture.clone()))
      else {
         return;
      };
      if !matches!(event, Event::Press) {
         return;
      }
      match tag {
         OPEN => browse(&picture),
         SAVE => download(&picture).await,
         COPY => copy_link(&picture),
         _ => {},
      }
   }
}
