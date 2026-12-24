mod logic;
mod manage;

use std::cell::{
   Cell,
   RefCell,
};

use exports::sunbird::plugin::ui_handler::Event;
use logic::Emoji;
use sunbird::plugin::{
   discord::get,
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   entities::{
      Message,
      StickerFormat,
      StickerItem,
   },
   gateway::Payload,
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
   types::Place,
   ui::{
      Action,
      Choice,
      MessageAction,
      add_message_action,
      choose,
      copy,
      open_url,
      toast,
   },
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "rowLabel",
      title = "Menu row label",
      description = "The text of the row on a message's menu",
      default = "Clone Emoji"
   )]
   label:         String,
   #[setting(
      key = "namePrefix",
      title = "Name prefix",
      description = "Put this in front of every cloned emoji's name. Letters, digits and _ only",
      default = ""
   )]
   prefix:        String,
   #[setting(
      key = "keepAnimated",
      title = "Keep animated emojis moving",
      description = "Off uploads a still picture of animated emojis",
      default = true
   )]
   keep_animated: bool,
   #[setting(
      key = "imageSize",
      title = "Picture size (px)",
      description = "Discord shows emojis at 48px; bigger pictures may go over the 256 KB limit",
      default = 128.0
   )]
   size:          f64,
   #[setting(
      key = "copyRow",
      title = "Also offer Copy Emoji Link",
      description = "Adds a row that copies the emoji's picture link, no server needed",
      default = true
   )]
   copy_row:      bool,
   #[setting(
      key = "editAndDelete",
      title = "Edit and Delete",
      description = "Add \"Edit\" and \"Delete\" rows for emojis and stickers of servers you manage",
      default = true
   )]
   manage:        bool,
   #[setting(
      key = "stickerCopyAndOpen",
      title = "Sticker links",
      description = "Add \"Copy Sticker Link\" and \"Open Sticker Link\" rows to messages with a sticker",
      default = true
   )]
   sticker_links: bool,
}

const CLONE: u32 = 1;
const LINK: u32 = 2;
const UPLOAD: u32 = 3;
const EDIT_EMOJI: u32 = 4;
const DELETE_EMOJI: u32 = 5;
const STICKER_LINK: u32 = 6;
const STICKER_OPEN: u32 = 7;
const EDIT_STICKER: u32 = 8;
const DELETE_STICKER: u32 = 9;

thread_local! {
   static ROWS: RefCell<Vec<Action>> = const { RefCell::new(Vec::new()) };
   static BUSY: Cell<bool> = const { Cell::new(false) };
}

fn row(tag: u32, label: &str) -> Option<Action> {
   let row = MessageAction {
      row:         Choice {
         label:  label.to_owned(),
         icon:   None,
         danger: matches!(tag, DELETE_EMOJI | DELETE_STICKER),
      },
      priority:    0,
      conditional: true,
      children:    Vec::new(),
   };
   add_message_action(tag, &row)
      .inspect_err(|err| write(Level::Warn, &format!("hc-expression-manager: row: {}", err.name())))
      .ok()
}

fn sync(options: &Options) {
   ROWS.set(Vec::new());
   let mut wanted = vec![(CLONE, options.label.as_str()), (UPLOAD, "Upload as Emoji")];
   if options.copy_row {
      wanted.push((LINK, "Copy Emoji Link"));
   }
   if options.sticker_links {
      wanted.extend([(STICKER_LINK, "Copy Sticker Link"), (STICKER_OPEN, "Open Sticker Link")]);
   }
   if options.manage {
      wanted.extend([
         (EDIT_EMOJI, "Edit Emoji"),
         (DELETE_EMOJI, "Delete Emoji"),
         (EDIT_STICKER, "Edit Sticker"),
         (DELETE_STICKER, "Delete Sticker"),
      ]);
   }
   let rows: Vec<Action> = wanted.into_iter().filter_map(|(tag, label)| row(tag, label)).collect();
   ROWS.set(rows);
}

fn size(options: &Options) -> u32 {
   logic::image_size(options.size)
}

/// The message a forward carries.
fn forwarded(message: &Message) -> Option<Message> {
   message.snapshots().into_iter().next()
}

fn text_emojis(message: &Message) -> Vec<Emoji> {
   let content = message.content().unwrap_or_default();
   let mut found = logic::emojis(&content);
   logic::add_new(&mut found, logic::linked(&content));
   found
}

/// Custom emojis in the words, in a forwarded message, and in the reactions.
fn emojis(message: &Message) -> Vec<Emoji> {
   let mut found = text_emojis(message);
   if let Some(inner) = forwarded(message) {
      logic::add_new(&mut found, text_emojis(&inner));
   }
   let reactions = message.json().get("reactions").map(|list| list.items()).unwrap_or_default();
   let reacted = reactions
      .iter()
      .filter_map(|reaction| {
         let emoji = reaction.get("emoji")?;
         let id = emoji.get("id")?;
         Some(Emoji {
            name:     emoji.get("name")?.text()?,
            id:       id.text().and_then(|id| id.parse().ok()).or_else(|| id.unsigned())?,
            animated: emoji.get("animated").and_then(|animated| animated.boolean()).unwrap_or(false),
         })
      })
      .collect();
   logic::add_new(&mut found, reacted);
   found
}

fn stickers(message: &Message) -> Vec<StickerItem> {
   let mut found = message.sticker_items();
   found.extend(forwarded(message).iter().flat_map(Message::sticker_items));
   found.retain(|sticker| !matches!(sticker.format, StickerFormat::Lottie));
   found
}

/// A picture attached to a message.
struct Picture {
   url:  String,
   name: String,
   kind: String,
}

fn pictures(message: &Message) -> Vec<Picture> {
   let mut files = message.attachments();
   files.extend(forwarded(message).iter().flat_map(Message::attachments));
   files
      .iter()
      .filter_map(|file| {
         let kind = file.content_type()?;
         let kind = kind.split(';').next().unwrap_or_default().to_owned();
         if !matches!(kind.as_str(), "image/png" | "image/jpeg" | "image/gif" | "image/webp") {
            return None;
         }
         Some(Picture {
            url: file.proxy_url().or_else(|| file.url())?,
            name: file.filename()?,
            kind,
         })
      })
      .collect()
}

fn owned(message: &Message, sticker: bool) -> Vec<manage::Owned> {
   let ids: Vec<u64> = if sticker {
      stickers(message).iter().map(|sticker| sticker.id).collect()
   } else {
      emojis(message).iter().map(|emoji| emoji.id).collect()
   };
   ids.into_iter().filter_map(manage::find).filter(|item| item.sticker.is_some() == sticker).collect()
}

async fn pick_emoji(found: &[Emoji], title: &str, all: bool) -> Option<Vec<Emoji>> {
   if found.len() == 1 {
      return Some(found.to_vec());
   }
   let mut rows: Vec<Choice> = found
      .iter()
      .map(|emoji| Choice {
         label:  format!(":{}:", emoji.name),
         icon:   None,
         danger: false,
      })
      .collect();
   if all {
      rows.push(Choice {
         label:  format!("All {}", found.len()),
         icon:   None,
         danger: false,
      });
   }
   let at = choose(Some(title.to_owned()), None, rows).await? as usize;
   if at < found.len() { Some(vec![found[at].clone()]) } else { Some(found.to_vec()) }
}

/// Servers where you may add emojis, as (id, name).
async fn servers() -> Result<Vec<(String, String)>, String> {
   let reply = get("/users/@me/guilds".to_owned()).await.map_err(|err| format!("servers: {}", err.name()))?;
   if reply.status != 200 {
      return Err(format!("servers: status {}", reply.status));
   }
   let json = Value::parse(&reply.body).ok_or("servers: bad reply")?;
   let mut out: Vec<(String, String)> = json
      .items()
      .iter()
      .filter(|guild| {
         let owner = guild.get("owner").and_then(|value| value.boolean()).unwrap_or(false);
         let permissions = guild
            .get("permissions")
            .and_then(|value| {
               value.text().and_then(|text| text.parse().ok()).or_else(|| value.unsigned())
            })
            .unwrap_or(0);
         logic::can_add(owner, permissions)
      })
      .filter_map(|guild| {
         let id = guild.get("id")?.text()?;
         let name = guild.get("name").and_then(|value| value.text()).unwrap_or_else(|| id.clone());
         Some((id, name))
      })
      .collect();
   out.sort_by_key(|(_, name)| name.to_lowercase());
   Ok(out)
}

async fn upload(guild: &str, name: &str, url: String, kind: &str) -> Result<(), String> {
   let picture = fetch(Request {
      method: Method::Get,
      url,
      headers: Vec::new(),
      body: None,
   })
   .await
   .map_err(|err| format!("picture: {err:?}"))?;
   if picture.status != 200 {
      return Err(format!("couldn't get the picture (status {})", picture.status));
   }
   let reply = send(Write {
      method: WriteMethod::Post,
      path:   format!("/guilds/{guild}/emojis"),
      body:   Some(logic::create_body(name, kind, &picture.body)),
   })
   .await
   .map_err(|err| format!("upload: {}", err.name()))?;
   if reply.status >= 300 {
      let code = Value::parse(&reply.body)
         .and_then(|json| json.get("code"))
         .and_then(|code| code.integer());
      return Err(logic::failure(reply.status, code));
   }
   Ok(())
}

async fn upload_emoji(guild: &str, emoji: &Emoji, options: &Options) -> Result<(), String> {
   let moving = emoji.animated && options.keep_animated;
   let name = logic::upload_name(&options.prefix, &emoji.name);
   let url = emoji.url(options.keep_animated, size(options));
   upload(guild, &name, url, if moving { "image/gif" } else { "image/png" }).await
}

/// The server to add to, as (id, name).
async fn pick_server(title: &str) -> Option<(String, String)> {
   let mut list = match servers().await {
      Ok(list) => list,
      Err(err) => {
         write(Level::Warn, &format!("hc-expression-manager: {err}"));
         toast("Couldn't load your servers");
         return None;
      },
   };
   if list.is_empty() {
      toast("You can't add emojis to any of your servers");
      return None;
   }
   let at = ask(title, list.iter().map(|(_, name)| name.clone()).collect()).await?;
   (at < list.len()).then(|| list.swap_remove(at))
}

async fn ask(title: &str, labels: Vec<String>) -> Option<usize> {
   let rows = labels
      .into_iter()
      .map(|label| Choice {
         label,
         icon: None,
         danger: false,
      })
      .collect();
   choose(Some(title.to_owned()), None, rows).await.map(|at| at as usize)
}

async fn upload_picture(message: &Message) {
   let options = Options::load();
   let mut found = pictures(message);
   let at = if found.len() < 2 {
      Some(0)
   } else {
      ask("Which picture?", found.iter().map(|picture| picture.name.clone()).collect()).await
   };
   let Some(at) = at.filter(|at| *at < found.len()) else { return };
   let picture = found.swap_remove(at);
   let Some((guild, guild_name)) = pick_server("Upload to which server?").await else { return };
   let name = logic::upload_name(&options.prefix, logic::stem(&picture.name));
   let url = logic::shrunk(&picture.url, size(&options));
   match upload(&guild, &name, url, &picture.kind).await {
      Ok(()) => toast(&format!("Added :{name}: to {guild_name}")),
      Err(err) => {
         write(Level::Warn, &format!("hc-expression-manager: {name}: {err}"));
         toast(&format!("Couldn't add it: {err}"));
      },
   }
}

/// The link of the sticker picked.
async fn pick_sticker(message: &Message) -> Option<String> {
   let found = stickers(message);
   let at = if found.len() < 2 {
      0
   } else {
      ask("Which sticker?", found.iter().map(|sticker| sticker.name.clone()).collect()).await?
   };
   let sticker = found.get(at)?;
   Some(logic::sticker_url(sticker.id, matches!(sticker.format, StickerFormat::Gif)))
}

async fn clone(message: &Message) {
   let options = Options::load();
   let found = emojis(message);
   let Some(chosen) = pick_emoji(&found, "Which emoji?", true).await else { return };
   let Some((guild, guild_name)) = pick_server("Clone to which server?").await else { return };
   let mut added = 0;
   let mut last_error = None;
   for emoji in &chosen {
      match upload_emoji(&guild, emoji, &options).await {
         Ok(()) => added += 1,
         Err(err) => {
            write(Level::Warn, &format!("hc-expression-manager: :{}: {err}", emoji.name));
            last_error = Some(err);
         },
      }
   }
   match (added, last_error) {
      (_, None) => toast(&format!("Added {} to {guild_name}", logic::plural(added, "emoji"))),
      (0, Some(err)) => toast(&format!("Couldn't add it: {err}")),
      (_, Some(err)) => toast(&format!("Added {added} of {}, then: {err}", chosen.len())),
   }
}

struct ExpressionManager;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [discord_read, discord_write, http, gateway],
   description: "Clone, edit and delete emojis and stickers from a message's menu, upload a picture as an emoji, and copy emoji and sticker links",
   warning: "Adds, renames and deletes emojis and stickers in servers you manage. Nothing happens until you pick a row and confirm",
   version: "0.1.1",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for ExpressionManager {
   async fn init() -> Result<(), String> {
      let options = Options::load();
      sync(&options);
      manage::watch(options.manage);
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      if matches!(key, OptionsKey::Manage) {
         manage::watch(options.manage);
      }
      if !matches!(key, OptionsKey::Prefix | OptionsKey::KeepAnimated | OptionsKey::Size) {
         sync(&options);
      }
   }

   async fn gateway_event(_tag: u32, _payload: &Payload) {
      manage::queue(2000);
   }

   async fn deferred(tag: u32, wait: u64) {
      if tag == manage::REFRESH {
         manage::refresh(wait).await;
      }
   }

   async fn ui_event(tag: u32, event: Event, _place: Place) {
      match (tag, event) {
         (manage::NAME | manage::DESCRIPTION | manage::TAGS, Event::Input(text)) => manage::typed(tag, text),
         (manage::NAME | manage::DESCRIPTION | manage::TAGS, Event::Submit(text)) => {
            manage::typed(tag, text);
            manage::save().await;
         },
         (manage::SAVE, Event::Press) => manage::save().await,
         (manage::CANCEL, Event::Press) | (manage::ROOT, Event::Dismissed) => manage::close(),
         _ => {},
      }
   }

   fn action_visible(tag: u32, message: &Message) -> bool {
      match tag {
         UPLOAD => !pictures(message).is_empty(),
         EDIT_EMOJI | DELETE_EMOJI => !owned(message, false).is_empty(),
         EDIT_STICKER | DELETE_STICKER => !owned(message, true).is_empty(),
         STICKER_LINK | STICKER_OPEN => !stickers(message).is_empty(),
         _ => !emojis(message).is_empty(),
      }
   }

   async fn message_action(tag: u32, _child: Option<u32>, message: &Message) {
      match tag {
         LINK => {
            let options = Options::load();
            if let Some(chosen) = pick_emoji(&emojis(message), "Copy which link?", false).await
               && let Some(emoji) = chosen.first()
            {
               copy(&emoji.url(options.keep_animated, size(&options)));
               toast(&format!("Copied the link for :{}:", emoji.name));
            }
         },
         STICKER_LINK => {
            if let Some(url) = pick_sticker(message).await {
               copy(&url);
               toast("Link copied!");
            }
         },
         STICKER_OPEN => {
            if let Some(url) = pick_sticker(message).await
               && let Err(err) = open_url(&url)
            {
               toast(&format!("Couldn't open it ({})", err.name()));
            }
         },
         EDIT_EMOJI | EDIT_STICKER => {
            if let Some(item) = manage::pick(owned(message, tag == EDIT_STICKER), "Edit which one?").await {
               manage::edit(item);
            }
         },
         DELETE_EMOJI | DELETE_STICKER => {
            if let Some(item) = manage::pick(owned(message, tag == DELETE_STICKER), "Delete which one?").await {
               manage::delete(item).await;
            }
         },
         _ if BUSY.replace(true) => toast("Already adding one, one moment"),
         _ => {
            if tag == UPLOAD {
               upload_picture(message).await;
            } else {
               clone(message).await;
            }
            BUSY.set(false);
         },
      }
   }
}
