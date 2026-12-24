mod logic;

use std::{
   cell::RefCell,
   collections::HashMap,
};

use sunbird::plugin::{
   host::{
      defer,
      now,
   },
   stores::{
      Cell,
      sql,
   },
   ui::{
      Decorator,
      Glyph,
      GlyphArt,
      Piece,
      Rendered,
      decorate,
   },
};
use sunbird_sdk::Decoration;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "days",
      title = "Newer than (days)",
      description = "Accounts younger than this many days get the mark",
      default = 30.0
   )]
   days:     f64,
   #[setting(
      key = "label",
      title = "Label",
      description = "Text drawn beside a new account's name. Leave empty for only the icon and age",
      default = "New"
   )]
   label:    String,
   #[setting(
      key = "showAge",
      title = "Show age",
      description = "Add how old the account is, like 3d",
      default = true
   )]
   show_age: bool,
   #[setting(
      key = "icon",
      title = "Show icon",
      description = "Draw a small sprout before the label",
      default = true
   )]
   icon:     bool,
   #[setting(
      key = "color",
      title = "Colour",
      description = "Hex colour of the mark, like #a6e3a1",
      default = "#a6e3a1"
   )]
   color:    String,
   #[setting(
      key = "inChat",
      title = "In chat",
      description = "Mark names in message headers",
      default = true
   )]
   in_chat:  bool,
   #[setting(
      key = "inLists",
      title = "In member and DM lists",
      description = "Mark names in the member list and DM list",
      default = true
   )]
   in_lists: bool,
}

const GREEN: u32 = 0xFF57_F287;
const SPROUT: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M11 20v-6.2C7.6 13.4 5 10.5 5 7V5h2c2.4 0 4.5 1.2 5.7 3.1C13.9 6.2 16 5 18.5 5H20v1.5c0 3.4-2.5 6.2-7 6.7V20z"/></svg>"#;

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {
   Chat,
   Lists,
   /// Looks up whether a young account is a bot.
   Bot,
}

/// Accounts looked up before the list starts over.
const KEPT: usize = 4096;

thread_local! {
   /// Whether each young account is a bot, `None` while its row is read.
   static BOTS: RefCell<HashMap<u64, Option<bool>>> = RefCell::new(HashMap::new());
   static DECORATORS: RefCell<Vec<Decorator>> = const { RefCell::new(Vec::new()) };
}

/// Draws in the places the settings ask for, dropping the old drawings first.
fn place(options: &Options) -> Result<(), String> {
   DECORATORS.with_borrow_mut(Vec::clear);
   let mut wanted = Vec::new();
   if options.in_chat {
      wanted.push((Hook::Chat, Decoration::AuthorName));
   }
   if options.in_lists {
      wanted.push((Hook::Lists, Decoration::MemberName));
   }
   let mut made = Vec::with_capacity(wanted.len());
   for (hook, place) in wanted {
      made.push(
         decorate(hook.into(), place.name(), 0)
            .map_err(|err| format!("{}: {}", place.name(), err.name()))?,
      );
   }
   DECORATORS.set(made);
   Ok(())
}

/// Whether `user` is a bot, asking for a look-up the first time.
fn is_bot(user: u64) -> Option<bool> {
   BOTS.with_borrow_mut(|bots| {
      if let Some(bot) = bots.get(&user) {
         return *bot;
      }
      if bots.len() >= KEPT {
         bots.clear();
      }
      bots.insert(user, None);
      defer(Hook::Bot.into(), user);
      None
   })
}

struct NewUserIndicator;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [gateway],
   description: "Marks accounts made in the last few days beside their name in chat and in member lists",
   version: "0.2.1",
   author: "DavidHiFi",
   tags: Hook,
)]
impl Plugin for NewUserIndicator {
   async fn init() -> Result<(), String> {
      place(&Options::load())
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      if matches!(key, OptionsKey::InChat | OptionsKey::InLists) {
         let _ = place(&settings);
      } else {
         DECORATORS.with_borrow(|all| {
            for decorator in all {
               decorator.invalidate(None);
            }
         });
      }
   }

   async fn deferred(tag: Hook, user: u64) {
      if !matches!(tag, Hook::Bot) {
         return;
      }
      let row = sql(
         "SELECT coalesce(json_extract(CAST(v AS TEXT), '$.bot'), 0) FROM users WHERE k = ?".to_owned(),
         vec![format!("{user:020}")],
      )
      .await;
      let bot = row.is_ok_and(|rows| {
         matches!(rows.rows.first().and_then(|row| row.first()), Some(Cell::Integer(bot)) if *bot != 0)
      });
      BOTS.with_borrow_mut(|bots| bots.insert(user, Some(bot)));
      if !bot {
         DECORATORS.with_borrow(|all| {
            for decorator in all {
               decorator.invalidate(Some(user));
            }
         });
      }
   }

   fn render(_tag: Hook, id: u64) -> Option<Rendered> {
      let options = Options::load();
      let age = logic::young(id, now(), options.days)?;
      if is_bot(id) != Some(false) {
         return None;
      }
      let color = logic::color(&options.color).unwrap_or(GREEN);
      let mut text = options.label.trim().to_owned();
      if options.show_age {
         if !text.is_empty() {
            text.push(' ');
         }
         text.push_str(&logic::short_age(age));
      }
      let icons = if options.icon {
         vec![Glyph {
            art:   GlyphArt::Svg(SPROUT.to_owned()),
            color: Some(color),
            uri:   None,
         }]
      } else {
         Vec::new()
      };
      if text.is_empty() && icons.is_empty() {
         return None;
      }
      Some(Rendered {
         pieces: vec![Piece {
            text,
            color: Some(color),
            icons,
         }],
         tint:   None,
      })
   }
}
