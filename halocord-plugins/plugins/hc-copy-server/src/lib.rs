mod logic;

use std::cell::RefCell;

use logic::{
   Channel,
   Expression,
   Role,
   Server,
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
      toast,
   },
};

#[derive(Clone, Copy, sunbird_sdk::Choice)]
enum EmojiFormat {
   #[choice(value = "table", label = "A table: name, kind, id and link")]
   Table,
   #[choice(value = "json", label = "JSON")]
   Json,
   #[choice(value = "links", label = "Just the links")]
   Links,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "info",
      title = "Copy server info",
      description = "Add a row that copies the server's name, id, owner, age, members and boosts",
      default = true
   )]
   info:     bool,
   #[setting(
      key = "layout",
      title = "Copy server layout",
      description = "Add a row that copies the server's roles and channels as an outline",
      default = true
   )]
   layout:   bool,
   #[setting(
      key = "emoji",
      title = "Copy server emoji",
      description = "Add a row that copies the server's emoji and stickers",
      default = true
   )]
   emoji:    bool,
   #[setting(
      key = "stickers",
      title = "Include stickers",
      description = "List the server's stickers with its emoji",
      default = true
   )]
   stickers: bool,
   #[setting(
      key = "emojiFormat",
      title = "Emoji list format",
      description = "How the emoji list is written",
      default = EmojiFormat::Table
   )]
   format:   EmojiFormat,
}

const INFO: u32 = 0;
const LAYOUT: u32 = 1;
const EMOJI: u32 = 2;

thread_local! {
   static ROWS: RefCell<Vec<Action>> = const { RefCell::new(Vec::new()) };
}

fn sync(options: &Options) {
   ROWS.with_borrow_mut(Vec::clear);
   let wanted = [
      (INFO, options.info, "Copy Server Info"),
      (LAYOUT, options.layout, "Copy Server Layout"),
      (EMOJI, options.emoji, "Copy Server Emoji"),
   ];
   for (tag, on, label) in wanted {
      if !on {
         continue;
      }
      let row = MenuAction {
         row:         Choice {
            label: label.to_owned(),
            icon:  None,
            danger: false,
         },
         priority:    0,
         conditional: false,
         children:    Vec::new(),
      };
      match add_menu_action(tag, MenuTarget::Guild, &row) {
         Ok(action) => ROWS.with_borrow_mut(|rows| rows.push(action)),
         Err(err) => toast(&format!("Copy Server: could not add {label} ({})", err.name())),
      }
   }
}

async fn fetch(path: String) -> Result<Value, String> {
   let response = get(path).await.map_err(|err| err.name().to_string())?;
   if response.status != 200 {
      return Err(format!("HTTP {}", response.status));
   }
   Value::parse(&response.body).ok_or_else(|| "an unreadable answer".to_owned())
}

fn text(value: &Value, key: &str) -> String {
   value.get(key).and_then(|inner| inner.text()).unwrap_or_default()
}

fn number(value: &Value, key: &str) -> Option<i64> {
   value.get(key).and_then(|inner| inner.integer())
}

fn roles(guild: &Value) -> Vec<Role> {
   guild
      .get("roles")
      .map(|list| list.items())
      .unwrap_or_default()
      .iter()
      .map(|role| Role {
         name:     text(role, "name"),
         position: number(role, "position").unwrap_or(0),
      })
      .collect()
}

fn channels(list: &Value) -> Vec<Channel> {
   list
      .items()
      .iter()
      .map(|channel| Channel {
         id:       text(channel, "id"),
         name:     text(channel, "name"),
         kind:     number(channel, "type").unwrap_or(0),
         parent:   channel.get("parent_id").and_then(|inner| inner.text()),
         position: number(channel, "position").unwrap_or(0),
      })
      .collect()
}

fn expressions(list: &Value, stickers: bool) -> Vec<Expression> {
   list
      .items()
      .iter()
      .map(|item| Expression {
         name:     text(item, "name"),
         id:       text(item, "id"),
         animated: item.get("animated").and_then(|inner| inner.boolean()).unwrap_or(false),
         sticker:  if stickers { number(item, "format_type") } else { None },
      })
      .collect()
}

async fn all_expressions(id: u64, stickers: bool) -> Result<Vec<Expression>, String> {
   let mut items = expressions(&fetch(format!("/guilds/{id}/emojis")).await?, false);
   if stickers {
      // Stickers are a bonus: a server that refuses them still gives its emoji.
      if let Ok(list) = fetch(format!("/guilds/{id}/stickers")).await {
         items.extend(expressions(&list, true));
      }
   }
   Ok(items)
}

async fn render(tag: u32, id: u64) -> Result<String, String> {
   let options = Options::load();
   match tag {
      INFO => {
         let guild = fetch(format!("/guilds/{id}?with_counts=true")).await?;
         let server = Server {
            id:      id.to_string(),
            name:    text(&guild, "name"),
            owner:   text(&guild, "owner_id"),
            members: guild.get("approximate_member_count").and_then(|inner| inner.unsigned()),
            online:  guild.get("approximate_presence_count").and_then(|inner| inner.unsigned()),
            boosts:  guild.get("premium_subscription_count").and_then(|inner| inner.unsigned()).unwrap_or(0),
            tier:    guild.get("premium_tier").and_then(|inner| inner.unsigned()).unwrap_or(0),
         };
         let rooms = channels(&fetch(format!("/guilds/{id}/channels")).await?);
         let items = all_expressions(id, true).await.unwrap_or_default();
         Ok(logic::info(&server, &rooms, roles(&guild).len(), &items))
      },
      LAYOUT => {
         let guild = fetch(format!("/guilds/{id}")).await?;
         let rooms = channels(&fetch(format!("/guilds/{id}/channels")).await?);
         Ok(logic::layout(&roles(&guild), &rooms))
      },
      _ => {
         let items = all_expressions(id, options.stickers).await?;
         if items.is_empty() {
            return Err("this server has no emoji".to_owned());
         }
         Ok(match options.format {
            EmojiFormat::Table => logic::table(&items),
            EmojiFormat::Json => logic::json(&items),
            EmojiFormat::Links => logic::links(&items),
         })
      },
   }
}

struct CopyServer;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [discord_read],
   description: "Adds rows to a server's right-click menu that copy its info, its roles and channels, or its emoji",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for CopyServer {
   async fn init() -> Result<(), String> {
      sync(&Options::load());
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      if matches!(key, OptionsKey::Info | OptionsKey::Layout | OptionsKey::Emoji) {
         sync(&settings);
      }
   }

   async fn menu_action(tag: u32, _child: Option<u32>, _target: MenuTarget, id: u64) {
      match render(tag, id).await {
         Ok(out) => {
            copy(&out);
            toast("Copied");
         },
         Err(err) => toast(&format!("Copy Server: could not copy ({err})")),
      }
   }
}
