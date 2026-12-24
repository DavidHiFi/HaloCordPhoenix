mod logic;

use std::cell::RefCell;

use sunbird::plugin::{
   discord::get,
   http::{
      Method,
      Request,
      fetch,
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
      save_file,
      toast,
   },
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "emojis",
      title = "Download emojis row",
      description = "Add Download Emojis to a server's right-click menu",
      default = true
   )]
   emojis:      bool,
   #[setting(
      key = "stickers",
      title = "Download stickers row",
      description = "Add Download Stickers to a server's right-click menu",
      default = true
   )]
   stickers:    bool,
   #[setting(
      key = "emojiSize",
      title = "Emoji picture size",
      description = "Width in pixels to download emojis at, 16 to 4096",
      default = 512.0
   )]
   emoji_size:  f64,
   #[setting(
      key = "stickerSize",
      title = "Sticker picture size",
      description = "Width in pixels to download stickers at, up to 4096",
      default = 4096.0
   )]
   sticker_size: f64,
}

const EMOJIS: u32 = 1;
const STICKERS: u32 = 2;

thread_local! {
   static ROWS: RefCell<Vec<Action>> = const { RefCell::new(Vec::new()) };
}

fn sync(options: &Options) {
   ROWS.with_borrow_mut(Vec::clear);
   for (tag, on, label) in [(EMOJIS, options.emojis, "Download Emojis"), (STICKERS, options.stickers, "Download Stickers")] {
      if !on {
         continue;
      }
      let row = MenuAction {
         row:         Choice { label: label.to_owned(), icon: None, danger: false },
         priority:    0,
         conditional: false,
         children:    Vec::new(),
      };
      match add_menu_action(tag, MenuTarget::Guild, &row) {
         Ok(action) => ROWS.with_borrow_mut(|rows| rows.push(action)),
         Err(err) => toast(&format!("Guild Picker Dumper: could not add {label} ({})", err.name())),
      }
   }
}

fn text(value: &Value, key: &str) -> String {
   value.get(key).and_then(|inner| inner.text()).unwrap_or_default()
}

fn id_of(value: &Value) -> String {
   value
      .get("id")
      .and_then(|id| id.text().or_else(|| id.unsigned().map(|number| number.to_string())))
      .unwrap_or_default()
}

/// Discord's answer for a path, parsed, or why it could not be read.
async fn api_json(path: String) -> Result<Value, String> {
   let response = get(path).await.map_err(|err| err.name().to_string())?;
   if response.status != 200 {
      return Err(format!("HTTP {}", response.status));
   }
   Value::parse(&response.body).ok_or_else(|| "an unreadable answer".to_owned())
}

/// One picture from Discord's CDN, or none when it did not serve one.
async fn picture(url: &str) -> Option<Vec<u8>> {
   let request = Request { method: Method::Get, url: url.to_owned(), headers: Vec::new(), body: None };
   let reply = fetch(request).await.ok()?;
   let served_text = reply
      .headers
      .iter()
      .any(|(name, value)| name.eq_ignore_ascii_case("content-type") && value.contains("text"));
   ((200..300).contains(&reply.status) && !served_text && !reply.body.is_empty()).then_some(reply.body)
}

async fn dump(tag: u32, guild: u64, options: &Options) {
   let sticker_kind = tag == STICKERS;
   let kind = if sticker_kind { "stickers" } else { "emojis" };
   let list = match api_json(format!("/guilds/{guild}/{kind}")).await {
      Ok(list) if list.kind() == Kind::Array => list,
      Ok(_) => {
         toast(&format!("Guild Picker Dumper: this server has no {kind}"));
         return;
      },
      Err(err) => {
         toast(&format!("Guild Picker Dumper: could not read this server's {kind} ({err})"));
         return;
      },
   };
   let emoji_size = options.emoji_size.clamp(16.0, 4096.0) as u64;
   let sticker_size = options.sticker_size.clamp(16.0, 4096.0) as u64;
   let mut assets = Vec::new();
   for item in list.items() {
      let id = id_of(&item);
      if id.is_empty() {
         continue;
      }
      let asset = if sticker_kind {
         let format = item.get("format_type").and_then(|kind| kind.unsigned()).unwrap_or(1);
         logic::sticker_asset(&text(&item, "name"), &id, format, sticker_size)
      } else {
         let animated = item.get("animated").and_then(|flag| flag.boolean()).unwrap_or(false);
         logic::emoji_asset(&text(&item, "name"), &id, animated, emoji_size)
      };
      assets.push(asset);
   }
   if assets.is_empty() {
      toast(&format!("Guild Picker Dumper: this server has no {kind}"));
      return;
   }
   let total = assets.len();
   let mut files: Vec<(String, Vec<u8>)> = Vec::new();
   for asset in &assets {
      if let Some(body) = picture(&asset.url).await {
         files.push((asset.file.clone(), body));
      } else if let Some(fallback) = &asset.fallback
         && let Some(body) = picture(fallback).await
      {
         files.push((logic::as_gif(&asset.file), body));
      }
   }
   if files.is_empty() {
      toast(&format!("Guild Picker Dumper: none of this server's {kind} could be downloaded"));
      return;
   }
   let server = match api_json(format!("/guilds/{guild}")).await {
      Ok(guild_json) => {
         let name = text(&guild_json, "name");
         if name.is_empty() { format!("server-{guild}") } else { name }
      },
      Err(_) => format!("server-{guild}"),
   };
   let packed = logic::zip(&files);
   match save_file(logic::zip_name(&server, kind), packed).await {
      Ok(true) => toast(&format!(
         "Guild Picker Dumper: saved {} of {total} {kind} as a zip",
         files.len()
      )),
      Ok(false) => {},
      Err(err) => {
         write(Level::Info, &format!("hc-guild-picker-dumper: save refused ({})", err.name()));
         toast("Guild Picker Dumper: the zip could not be saved");
      },
   }
}

struct GuildPickerDumper;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [discord_read, http],
   description: "Adds Download Emojis and Download Stickers to a server's right-click menu, each saved as one zip file",
   version: "0.1.0",
   author: "HaloCord (from Equicord's GuildPickerDumper by Cortex, Samwich, Synth and thororen)",
   enabled: false,
)]
impl Plugin for GuildPickerDumper {
   async fn init() -> Result<(), String> {
      sync(&Options::load());
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      if matches!(key, OptionsKey::Emojis | OptionsKey::Stickers) {
         sync(&settings);
      }
   }

   async fn menu_action(tag: u32, _child: Option<u32>, _target: MenuTarget, id: u64) {
      dump(tag, id, &Options::load()).await;
   }
}
