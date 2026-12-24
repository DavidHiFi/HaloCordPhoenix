mod logic;

use std::cell::RefCell;

use logic::Folder;
use sunbird::plugin::{
   gateway::{
      Filter,
      GatewayError,
      Payload,
      Subscription,
      subscribe,
   },
   stores::{
      Cell,
      sql,
   },
   ui::{
      Mounted,
      set_folder_icon,
      toast,
   },
};

/// A plain folder filled with the folder's colour. Iconify serves the
/// shape recoloured by the `color` query, which `{color}` fills (the
/// `%23` is the `#` the colour needs, percent-encoded for the query).
const PICTURE: &str = "https://api.iconify.design/mdi/folder.svg?color=%23{color}";

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(key = "pictureUrl", title = "Folder picture", description = "Web link of the picture drawn in place of the small server icons. {color} becomes the folder's colour as six hex digits", default = "https://api.iconify.design/mdi/folder.svg?color=%23{color}")]
   picture:  String,
   #[setting(key = "defaultColor", title = "Colour for folders without one", description = "Used for {color} when a folder has no colour set", default = "#89b4fa")]
   fallback: String,
}

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {
   Settings,
}

#[derive(Default)]
struct State {
   hook:    Option<Subscription>,
   folders: Vec<Folder>,
   /// One per folder; dropping them brings back the server icons.
   icons:   Vec<Mounted>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

/// Draws the picture on every known folder, in place of what was there.
fn apply() {
   let options = Options::load();
   let fallback = logic::hex_color(&options.fallback).unwrap_or(0x58_65_f2);
   let template = if logic::web_link(&options.picture) { options.picture } else { PICTURE.to_owned() };
   let folders = STATE.with_borrow_mut(|state| {
      state.icons.clear();
      state.folders.clone()
   });
   let mut icons = Vec::with_capacity(folders.len());
   let mut refused = None;
   for folder in folders {
      match set_folder_icon(folder.id, &logic::picture(&template, folder.color, fallback)) {
         Ok(icon) => icons.push(icon),
         Err(err) => refused = Some(err.name().to_owned()),
      }
   }
   if icons.is_empty()
      && let Some(err) = refused
   {
      toast(&format!("Plain Folder Icon: folders refused the picture ({err})"));
   }
   STATE.with_borrow_mut(|state| state.icons = icons);
}

/// The folders in the settings Discord keeps on disk.
async fn stored_folders() -> Vec<Folder> {
   let Ok(rows) = sql(
      "SELECT hex(v) FROM user_settings_proto WHERE k = 'settings.preloaded'".to_owned(),
      Vec::new(),
   )
   .await
   else {
      return Vec::new();
   };
   rows
      .rows
      .first()
      .and_then(|row| row.first())
      .and_then(|cell| {
         match cell {
            Cell::Text(text) => logic::unhex(text),
            _ => None,
         }
      })
      .and_then(|blob| logic::folders(&blob))
      .unwrap_or_default()
}

struct PlainFolderIcon;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway, http],
   description: "Shows a plain folder picture on server folders in place of the small server icons",
   version: "0.1.2",
   author: "DavidHiFi",
   tags: Hook,
)]
impl Plugin for PlainFolderIcon {
   async fn init() -> Result<(), String> {
      let all = Filter { channel: None, guild: None, author: None };
      let hook = subscribe(Hook::Settings.into(), "USER_SETTINGS_PROTO_UPDATE", all)
         .map_err(|err: GatewayError| err.name().to_owned())?;
      let folders = stored_folders().await;
      STATE.with_borrow_mut(|state| {
         state.hook = Some(hook);
         state.folders = folders;
      });
      apply();
      Ok(())
   }

   async fn gateway_event(_tag: Hook, payload: &Payload) {
      let json = payload.json();
      let Some(settings) = json.get("settings") else { return };
      // Type 1 is the preloaded settings, where the folders live.
      if settings.get("type").and_then(|kind| kind.unsigned()) != Some(1) {
         return;
      }
      let Some(folders) = settings
         .get("proto")
         .and_then(|proto| proto.text())
         .and_then(|proto| logic::base64(&proto))
         .and_then(|blob| logic::folders(&blob))
      else {
         return;
      };
      STATE.with_borrow_mut(|state| state.folders = folders);
      apply();
   }

   async fn setting_changed(_key: OptionsKey, _settings: Options) {
      apply();
   }
}
