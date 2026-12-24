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
      add_profile_section,
      decorate,
   },
};
use sunbird_sdk::Decoration;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "days",
      title = "Newer than (days)",
      description = "Amount of days to trigger badge.",
      default = 30.0
   )]
   days:     f64,
   #[setting(
      key = "label",
      title = "Label",
      description = "Text drawn after the mark, before the age. Empty for none",
      default = ""
   )]
   label:    String,
   #[setting(
      key = "showAge",
      title = "Show age",
      description = "How old the account is beside the mark, like 3d",
      default = true
   )]
   show_age: bool,
   #[setting(
      key = "icon",
      title = "Show icon",
      description = "The red exclamation mark",
      default = true
   )]
   icon:     bool,
   #[setting(
      key = "color",
      title = "Colour",
      description = "Hex colour of the mark, like #dd2e44",
      default = "#dd2e44"
   )]
   color:    String,
   #[setting(
      key = "inChat",
      title = "In chat",
      description = "Enable on messages.",
      default = true
   )]
   in_chat:  bool,
   #[setting(
      key = "inLists",
      title = "In member and DM lists",
      description = "Enable on member list.",
      default = true
   )]
   in_lists: bool,
   #[setting(
      key = "badges",
      title = "On profiles",
      description = "Enable on badges. Phones only, as a line on the profile",
      default = true
   )]
   badges:   bool,
}

const RED: u32 = 0xFFDD_2E44;
const MARK: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path d="M12 2c1.9 0 3.2 1.4 3 3.3l-1 9.2c-.1 1.1-.9 1.8-2 1.8s-1.9-.7-2-1.8l-1-9.2C8.8 3.4 10.1 2 12 2z"/><circle cx="12" cy="19.7" r="2.3"/></svg>"#;

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {
   Chat,
   Lists,
   Profile,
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
   if options.badges {
      // Only phones have a place for it, and the rest should work without.
      made.extend(add_profile_section(Hook::Profile.into(), "New account", 0).ok());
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
   description: "Adds an indicator if a person's account was created recently",
   version: "0.3.0",
   author: "DavidHiFi",
   tags: Hook,
)]
impl Plugin for NewUserIndicator {
   async fn init() -> Result<(), String> {
      place(&Options::load())
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      if matches!(key, OptionsKey::InChat | OptionsKey::InLists | OptionsKey::Badges) {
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

   fn render(tag: Hook, id: u64) -> Option<Rendered> {
      let options = Options::load();
      let age = logic::young(id, now(), options.days)?;
      if is_bot(id) != Some(false) {
         return None;
      }
      let color = logic::color(&options.color).unwrap_or(RED);
      if matches!(tag, Hook::Profile) {
         return Some(Rendered {
            pieces: vec![Piece {
               text:  logic::created(age),
               color: Some(color),
               icons: Vec::new(),
            }],
            tint:   None,
         });
      }
      let mut text = options.label.trim().to_owned();
      if options.show_age {
         if !text.is_empty() {
            text.push(' ');
         }
         text.push_str(&logic::short_age(age));
      }
      let icons = if options.icon {
         vec![Glyph {
            art:   GlyphArt::Svg(MARK.to_owned()),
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
