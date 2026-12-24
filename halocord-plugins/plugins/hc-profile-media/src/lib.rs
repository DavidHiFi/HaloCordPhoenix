mod logic;

use std::cell::RefCell;

use logic::{
   Shape,
   Still,
};
use sunbird::plugin::{
   discord::get,
   json::Value,
   ui::{
      Action,
      Choice,
      MenuAction,
      MenuTarget,
      add_menu_action,
      copy,
      current_place,
      open_url,
      toast,
   },
};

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
      key = "label",
      title = "Menu row label",
      description = "The text of the row on a person's right-click menu",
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
      description = "Show a short note after a link is copied, or when there is no banner",
      default = true
   )]
   toast:    bool,
}

const VIEW_AVATAR: u32 = 0;
const COPY_AVATAR: u32 = 1;
const VIEW_BANNER: u32 = 2;
const COPY_BANNER: u32 = 3;

thread_local! {
   static ROW: RefCell<Option<Action>> = const { RefCell::new(None) };
}

fn child(label: &str) -> Choice {
   Choice {
      label:  label.to_owned(),
      icon:   None,
      danger: false,
   }
}

fn add_row(label: String) -> Result<(), String> {
   ROW.set(None);
   let row = MenuAction {
      row:         Choice {
         label,
         icon: None,
         danger: false,
      },
      priority:    0,
      conditional: false,
      children:    vec![
         child("View Avatar"),
         child("Copy Avatar Link"),
         child("View Banner"),
         child("Copy Banner Link"),
      ],
   };
   let action =
      add_menu_action(0, MenuTarget::User, &row).map_err(|err| format!("menu row: {}", err.name()))?;
   ROW.set(Some(action));
   Ok(())
}

fn say(text: &str) {
   if Options::load().toast {
      toast(text);
   }
}

fn hash(value: Option<&Value>, key: &str) -> Option<String> {
   value?.get(key)?.text().filter(|hash| !hash.is_empty())
}

/// The picture link the pressed row asks for, or the note to show instead.
async fn link(user: u64, wants_banner: bool, options: &Options) -> Result<String, String> {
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
   if wants_banner {
      if let (Some(guild), Some(found)) = (guild, hash(member.as_ref(), "banner")) {
         return Ok(logic::server_banner(guild, user, &found, shape));
      }
      return hash(person.as_ref(), "banner")
         .map(|found| logic::banner(user, &found, shape))
         .ok_or_else(|| "They have no banner".to_owned());
   }
   if let (Some(guild), Some(found)) = (guild, member_avatar) {
      return Ok(logic::server_avatar(guild, user, &found, shape));
   }
   Ok(logic::avatar(user, hash(person.as_ref(), "avatar").as_deref(), shape))
}

struct ProfileMedia;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [discord_read],
   description: "Adds Profile Media to a person's right-click menu: view or copy their avatar and banner at full size",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for ProfileMedia {
   async fn init() -> Result<(), String> {
      add_row(Options::load().label)
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      if matches!(key, OptionsKey::Label) {
         let _ = add_row(settings.label);
      }
   }

   async fn menu_action(_tag: u32, child: Option<u32>, _target: MenuTarget, id: u64) {
      let child = child.unwrap_or(VIEW_AVATAR);
      let options = Options::load();
      let wants_banner = matches!(child, VIEW_BANNER | COPY_BANNER);
      let url = match link(id, wants_banner, &options).await {
         Ok(url) => url,
         Err(note) => {
            say(&note);
            return;
         },
      };
      if matches!(child, COPY_AVATAR | COPY_BANNER) {
         copy(&url);
         say(if wants_banner { "Banner link copied" } else { "Avatar link copied" });
      } else if open_url(&url).is_err() {
         copy(&url);
         say("Could not open the picture, so its link was copied");
      }
   }
}
