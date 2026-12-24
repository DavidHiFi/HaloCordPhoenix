mod logic;

use std::{
   cell::RefCell,
   collections::HashMap,
};

use exports::sunbird::plugin::ui_handler::Event as UiEvent;
use logic::Picture;
use sunbird::plugin::{
   host::defer,
   json::Value,
   log::{
      Level,
      write,
   },
   stores::{
      Cell,
      sql,
   },
   tweaks::{
      Held,
      take,
   },
   types::{
      Icon,
      Place,
   },
   ui::{
      Action,
      Align,
      Button,
      ButtonStyle,
      Choice,
      Component,
      Dialog,
      DialogSize,
      Image,
      MenuAction,
      MenuTarget,
      Mounted,
      Node,
      Space,
      Stack,
      UiError,
      add_menu_action,
      current_place,
      open_dialog,
      open_url,
      toast,
   },
};
use sunbird_sdk::Tweak;

#[derive(Clone, Copy, sunbird_sdk::Choice)]
enum Format {
   #[choice(value = "webp", label = "webp")]
   Webp,
   #[choice(value = "png", label = "png")]
   Png,
   #[choice(value = "jpg", label = "jpg")]
   Jpg,
}

impl Format {
   const fn name(self) -> &'static str {
      match self {
         Self::Webp => "webp",
         Self::Png => "png",
         Self::Jpg => "jpg",
      }
   }
}

#[derive(Clone, Copy, sunbird_sdk::Choice)]
enum Size {
   #[choice(value = "128", label = "128")]
   S128,
   #[choice(value = "256", label = "256")]
   S256,
   #[choice(value = "512", label = "512")]
   S512,
   #[choice(value = "1024", label = "1024")]
   S1024,
   #[choice(value = "2048", label = "2048")]
   S2048,
   #[choice(value = "4096", label = "4096")]
   S4096,
}

impl Size {
   const fn name(self) -> &'static str {
      match self {
         Self::S128 => "128",
         Self::S256 => "256",
         Self::S512 => "512",
         Self::S1024 => "1024",
         Self::S2048 => "2048",
         Self::S4096 => "4096",
      }
   }
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "format",
      title = "Format",
      description = "Choose the image format to use for non-animated images. Animated images will always use .webp",
      default = Format::Webp
   )]
   format: Format,
   #[setting(key = "imgSize", title = "Image Size", description = "The image size to use", default = Size::S1024)]
   size:   Size,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Avatar,
   ServerAvatar,
   Decoration,
   Icon,
   Banner,
   Viewer,
   Open,
   Person,
   Server,
}

const PICTURE: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="currentColor" fill-rule="evenodd" d="M2 5a3 3 0 0 1 3-3h14a3 3 0 0 1 3 3v14a3 3 0 0 1-3 3H5a3 3 0 0 1-3-3V5Zm13.35 8.13 3.5 4.67c.37.5.02 1.2-.6 1.2H5.81a.75.75 0 0 1-.59-1.22l1.86-2.32a1.5 1.5 0 0 1 2.34 0l.5.64 2.23-2.97a2 2 0 0 1 3.2 0ZM10.2 5.98c.23-.91-.88-1.55-1.55-.9a.93.93 0 0 1-1.3 0c-.67-.65-1.78-.01-1.55.9a.93.93 0 0 1-.65 1.12c-.9.26-.9 1.54 0 1.8.48.14.77.63.65 1.12-.23.91.88 1.55 1.55.9a.93.93 0 0 1 1.3 0c.67.65 1.78.01 1.55-.9a.93.93 0 0 1 .65-1.12c.9-.26.9-1.54 0-1.8a.93.93 0 0 1-.65-1.12Z" clip-rule="evenodd"/></svg>"#;

/// The pictures a person has besides the avatar, as last looked up.
#[derive(Clone, Default)]
struct Person {
   server_avatar: Option<String>,
   decoration:    Option<String>,
}

/// The pictures a server has, as last looked up.
#[derive(Clone, Default)]
struct Server {
   icon:   Option<String>,
   banner: Option<String>,
}

struct Viewer {
   _dialog: Mounted,
   /// The picture at full size.
   link:    String,
}

thread_local! {
   static HELD: RefCell<Option<Held>> = const { RefCell::new(None) };
   static ROWS: RefCell<Vec<Action>> = const { RefCell::new(Vec::new()) };
   static VIEWER: RefCell<Option<Viewer>> = const { RefCell::new(None) };
   /// By person, with the server they were looked up in.
   static PEOPLE: RefCell<HashMap<u64, (Option<u64>, Person)>> = RefCell::new(HashMap::new());
   static SERVERS: RefCell<HashMap<u64, Server>> = RefCell::new(HashMap::new());
}

fn row(tag: Hook, target: MenuTarget, label: &str) -> Option<Action> {
   add_menu_action(tag.into(), target, &MenuAction {
      row:         Choice { label: label.to_owned(), icon: Some(Icon::Svg(PICTURE.to_owned())), danger: false },
      priority:    0,
      conditional: true,
      children:    Vec::new(),
   })
   .inspect_err(|err| write(Level::Info, &format!("hc-view-icons: no menu row: {}", err.name())))
   .ok()
}

/// The client's own copy of a person, member or server.
async fn cached(query: &str, key: String) -> Option<Value> {
   let rows = sql(query.to_owned(), vec![key]).await.ok()?;
   match rows.rows.into_iter().next()?.into_iter().next()? {
      Cell::Text(text) => Value::parse(&text),
      _ => None,
   }
}

fn text(value: Option<&Value>, key: &str) -> Option<String> {
   value?.get(key)?.text().filter(|text| !text.is_empty())
}

async fn account(user: u64) -> Option<Value> {
   cached("SELECT CAST(v AS TEXT) FROM users WHERE k = ?", format!("{user:020}")).await
}

async fn look_up_person(user: u64) -> Person {
   let guild = current_place().guild;
   let member = match guild {
      Some(guild) => cached("SELECT CAST(v AS TEXT) FROM members WHERE k = ?", format!("{guild:020}:{user:020}")).await,
      None => None,
   };
   let account = account(user).await;
   let decoration = account.as_ref().and_then(|account| account.get("avatar_decoration_data"));
   let person =
      Person { server_avatar: text(member.as_ref(), "avatar"), decoration: text(decoration.as_ref(), "asset") };
   PEOPLE.with_borrow_mut(|people| people.insert(user, (guild, person.clone())));
   person
}

async fn look_up_server(guild: u64) -> Server {
   let found = cached("SELECT CAST(v AS TEXT) FROM guilds WHERE k = ?", format!("{guild:020}")).await;
   let properties = found.as_ref().and_then(|found| found.get("properties"));
   let source = properties.as_ref().or(found.as_ref());
   let server = Server { icon: text(source, "icon"), banner: text(source, "banner") };
   SERVERS.with_borrow_mut(|servers| servers.insert(guild, server.clone()));
   server
}

async fn picture(tag: Hook, id: u64) -> Result<Picture, &'static str> {
   match tag {
      Hook::ServerAvatar => {
         let guild = current_place().guild.ok_or("Open a server first")?;
         let hash = look_up_person(id).await.server_avatar.ok_or("They have no avatar just for this server")?;
         Ok(Picture::ServerAvatar { guild, user: id, hash })
      },
      Hook::Decoration => {
         look_up_person(id).await.decoration.map(Picture::Decoration).ok_or("They have no avatar decoration")
      },
      Hook::Icon => look_up_server(id)
         .await
         .icon
         .map(|hash| Picture::Icon { guild: id, hash })
         .ok_or("This server has no icon"),
      Hook::Banner => look_up_server(id)
         .await
         .banner
         .map(|hash| Picture::Banner { guild: id, hash })
         .ok_or("This server has no banner"),
      _ => {
         let account = account(id).await.ok_or("Discord has not loaded this person yet")?;
         Ok(Picture::Avatar { user: id, hash: text(Some(&account), "avatar") })
      },
   }
}

const fn title(tag: Hook) -> &'static str {
   match tag {
      Hook::ServerAvatar => "Server Avatar",
      Hook::Decoration => "Avatar Decoration",
      Hook::Icon => "Icon",
      Hook::Banner => "Banner",
      _ => "Avatar",
   }
}

fn show(tag: Hook, picture: &Picture) -> Result<(), UiError> {
   let options = Options::load();
   let (width, height) = if tag == Hook::Banner { (720, 405) } else { (512, 512) };
   let root =
      Node::create(Hook::Viewer.into(), &Component::Column(Stack { gap: Space::Sm, align: Align::Center, wrap: false }))?;
   let image = Component::Image(Image {
      url: logic::link(picture, options.format.name(), options.size.name()),
      width,
      height,
   });
   root.insert(&Node::create(Hook::Viewer.into(), &image)?, None);
   let footer =
      Node::create(Hook::Viewer.into(), &Component::Row(Stack { gap: Space::Sm, align: Align::End, wrap: false }))?;
   let open = Component::Button(Button {
      label:    "Open in Browser".to_owned(),
      icon:     None,
      style:    ButtonStyle::Primary,
      active:   false,
      disabled: false,
   });
   footer.insert(&Node::create(Hook::Open.into(), &open)?, None);
   let dialog = open_dialog(
      &Dialog { title: title(tag).to_owned(), subtitle: None, size: DialogSize::Large },
      &root,
      Some(&footer),
   )?;
   let link = logic::link(picture, options.format.name(), logic::ORIGINAL);
   VIEWER.set(Some(Viewer { _dialog: dialog, link }));
   Ok(())
}

struct ViewIcons;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway],
   tags: Hook,
   description: "Adds View Avatar, View Server Avatar and View Avatar Decoration to people's menus, View Icon and View Banner to servers, and lets you save avatars opened from a profile",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for ViewIcons {
   async fn init() -> Result<(), String> {
      match take(Tweak::SaveAvatars.name()) {
         Ok(held) => HELD.set(Some(held)),
         Err(err) => write(Level::Info, &format!("hc-view-icons: avatars can't be saved from the viewer: {}", err.name())),
      }
      let rows = [
         row(Hook::Avatar, MenuTarget::User, "View Avatar"),
         row(Hook::ServerAvatar, MenuTarget::User, "View Server Avatar"),
         row(Hook::Decoration, MenuTarget::User, "View Avatar Decoration"),
         row(Hook::Icon, MenuTarget::Guild, "View Icon"),
         row(Hook::Banner, MenuTarget::Guild, "View Banner"),
      ];
      ROWS.set(rows.into_iter().flatten().collect());
      Ok(())
   }

   // The client's store answers later than the menu opens, so a row shows until a look-up has
   // found that the picture is missing. Each opening looks it up again for the next one.
   fn menu_action_visible(tag: Hook, _target: MenuTarget, id: u64) -> bool {
      let guild = current_place().guild;
      let person = || PEOPLE.with_borrow(|people| people.get(&id).filter(|(seen, _)| *seen == guild).map(|(_, person)| person.clone()));
      let server = || SERVERS.with_borrow(|servers| servers.get(&id).cloned());
      match tag {
         Hook::Avatar => {
            defer(Hook::Person.into(), id);
            true
         },
         Hook::ServerAvatar => guild.is_some() && person().is_none_or(|person| person.server_avatar.is_some()),
         Hook::Decoration => person().is_none_or(|person| person.decoration.is_some()),
         Hook::Icon => {
            defer(Hook::Server.into(), id);
            server().is_none_or(|server| server.icon.is_some())
         },
         Hook::Banner => server().is_none_or(|server| server.banner.is_some()),
         _ => false,
      }
   }

   async fn deferred(tag: Hook, id: u64) {
      match tag {
         Hook::Person => {
            look_up_person(id).await;
         },
         Hook::Server => {
            look_up_server(id).await;
         },
         _ => {},
      }
   }

   async fn menu_action(tag: Hook, _child: Option<u32>, _target: MenuTarget, id: u64) {
      match picture(tag, id).await {
         Ok(picture) => {
            if let Err(err) = show(tag, &picture) {
               toast(&format!("Could not show the picture: {}", err.name()));
            }
         },
         Err(note) => toast(note),
      }
   }

   async fn ui_event(tag: Hook, event: UiEvent, _place: Place) {
      match (tag, event) {
         (Hook::Open, UiEvent::Press) => {
            let link = VIEWER.with_borrow(|viewer| viewer.as_ref().map(|viewer| viewer.link.clone()));
            if link.is_some_and(|link| open_url(&link).is_err()) {
               toast("Could not open the picture");
            }
         },
         (Hook::Viewer, UiEvent::Dismissed) => VIEWER.set(None),
         _ => {},
      }
   }
}
