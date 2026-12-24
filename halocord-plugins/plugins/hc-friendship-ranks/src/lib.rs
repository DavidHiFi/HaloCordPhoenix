mod logic;

use std::cell::RefCell;

use logic::Friends;
use sunbird::plugin::{
   gateway::{
      Filter,
      GatewayError,
      Payload,
      Subscription,
      subscribe,
   },
   host::now,
   json::{
      Kind,
      Value,
   },
   ui::{
      Action,
      Choice,
      Decorator,
      Glyph,
      GlyphArt,
      MenuAction,
      MenuTarget,
      Piece,
      Rendered,
      add_menu_action,
      add_profile_section,
      choose,
      decorate,
      toast,
   },
};
use sunbird_sdk::{
   Decoration,
   Event,
};

/// Discord's friend icon, the one the original draws beside friends' messages.
const FRIEND_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="currentColor" d="M13 10a4 4 0 1 0 0-8 4 4 0 0 0 0 8Z"/><path fill="currentColor" d="M3 5v-.75C3 3.56 3.56 3 4.25 3s1.24.56 1.33 1.25C6.12 8.65 9.46 12 13 12h1a8 8 0 0 1 8 8 2 2 0 0 1-2 2 .21.21 0 0 1-.2-.15 7.65 7.65 0 0 0-1.32-2.3c-.15-.2-.42-.06-.39.17l.25 2c.02.15-.1.28-.25.28H9a2 2 0 0 1-2-2v-2.22c0-1.57-.67-3.05-1.53-4.37A15.85 15.85 0 0 1 3 5Z"/></svg>"#;
/// A heart, filled with the rank's color beside names.
const RANK_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="currentColor" d="M12 21s-7.5-4.6-9.6-9.2C.9 8.4 3 4.5 6.7 4.5c2.1 0 3.6 1.2 4.3 2.4h2c.7-1.2 2.2-2.4 4.3-2.4 3.7 0 5.8 3.9 4.3 7.3C19.5 16.4 12 21 12 21Z"/></svg>"#;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "showFriendsInChat",
      title = "Friend icon in chat",
      description = "Show a friend icon on messages from friends.",
      default = false
   )]
   in_chat:      bool,
   #[setting(
      key = "menuRow",
      title = "Rank on the person menu",
      description = "A row on a friend's right-click menu that shows your friendship rank. Discord's desktop profile has no badge spot for plugins, so this stands in for the original's profile badge",
      default = true
   )]
   menu_row:     bool,
   #[setting(key = "menuLabel", title = "Menu row label", description = "The words on that row", default = "Friendship Rank")]
   menu_label:   String,
   #[setting(
      key = "profileSection",
      title = "Rank on phone profiles",
      description = "A Friendship section on a friend's profile in the phone app",
      default = true
   )]
   section:      bool,
   #[setting(
      key = "rankBesideNames",
      title = "Rank beside names",
      description = "A heart in the rank's color beside friends in the member list",
      default = false
   )]
   beside_names: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Ready,
   Relationship,
   RelationshipGone,
   Row,
   Section,
   Chat,
   Names,
}

#[derive(Default)]
struct State {
   friends: Friends,
   hooks:   Vec<Subscription>,
   row:     Option<Action>,
   section: Option<Decorator>,
   chat:    Option<Decorator>,
   names:   Option<Decorator>,
}

impl State {
   fn redraw(&self) {
      for decorator in [&self.section, &self.chat, &self.names].into_iter().flatten() {
         decorator.invalidate(None);
      }
   }

   fn note(&mut self, relationship: &Value) {
      let Some(user) = id(relationship, "id").or_else(|| relationship.get("user").and_then(|u| id(&u, "id"))) else {
         return;
      };
      let kind = relationship.get("type").and_then(|t| t.integer()).unwrap_or(0);
      let since = relationship.get("since").and_then(|s| s.text()).and_then(|s| logic::unix(&s));
      self.friends.note(user, kind, since);
   }
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn id(json: &Value, key: &str) -> Option<u64> {
   let value = json.get(key)?;
   value.unsigned().or_else(|| value.text()?.parse().ok())
}

/// The rank and days for a friend, or nothing for anyone else.
fn rank_of(user: u64) -> Option<(&'static logic::Rank, i64)> {
   let since = STATE.with_borrow(|state| state.friends.since(user))?;
   let days = logic::days_since(since, (now() / 1000) as i64);
   Some((logic::rank(days), days))
}

/// Puts up the rows and decorations the settings ask for, and takes down the rest.
fn place(options: &Options) {
   let row = options
      .menu_row
      .then(|| {
         let row = MenuAction {
            row:         Choice { label: options.menu_label.clone(), icon: None, danger: false },
            priority:    0,
            conditional: true,
            children:    Vec::new(),
         };
         add_menu_action(Hook::Row.into(), MenuTarget::User, &row).ok()
      })
      .flatten();
   // Phones only: desktop draws no profile sections, so a refusal there is expected.
   let section = options.section.then(|| add_profile_section(Hook::Section.into(), "Friendship", 0).ok()).flatten();
   let chat = options.in_chat.then(|| decorate(Hook::Chat.into(), Decoration::AuthorName.name(), 0).ok()).flatten();
   let names = options.beside_names.then(|| decorate(Hook::Names.into(), Decoration::MemberName.name(), 0).ok()).flatten();
   if options.in_chat && chat.is_none() || options.beside_names && names.is_none() {
      toast("Friendship Ranks: this Discord build has no spot for the icon beside names");
   }
   STATE.with_borrow_mut(|state| {
      state.row = row;
      state.section = section;
      state.chat = chat;
      state.names = names;
   });
}

struct FriendshipRanks;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [gateway],
   description: "Shows how long you have been friends with someone as a rank, from Sprout to Besties",
   version: "0.1.0",
   author: "DavidHiFi",
   tags: Hook,
)]
impl Plugin for FriendshipRanks {
   async fn init() -> Result<(), String> {
      let all = || Filter { channel: None, guild: None, author: None };
      let gateway = |err: GatewayError| err.name().to_owned();
      let mut hooks = Vec::new();
      for (hook, event) in [
         (Hook::Ready, Event::Ready.name()),
         (Hook::Relationship, "RELATIONSHIP_ADD"),
         (Hook::Relationship, "RELATIONSHIP_UPDATE"),
         (Hook::RelationshipGone, "RELATIONSHIP_REMOVE"),
      ] {
         hooks.push(subscribe(hook.into(), event, all()).map_err(gateway)?);
      }
      STATE.with_borrow_mut(|state| state.hooks = hooks);
      place(&Options::load());
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, settings: Options) {
      STATE.with_borrow_mut(|state| {
         state.row = None;
         state.section = None;
         state.chat = None;
         state.names = None;
      });
      place(&settings);
   }

   async fn gateway_event(tag: Hook, payload: &Payload) {
      let json = payload.json();
      STATE.with_borrow_mut(|state| {
         match tag {
            Hook::Ready => {
               state.friends.clear();
               let list = json.get("relationships").filter(|l| l.kind() == Kind::Array);
               for relationship in list.map(|l| l.items()).unwrap_or_default() {
                  state.note(&relationship);
               }
            },
            Hook::Relationship => state.note(&json),
            Hook::RelationshipGone => {
               if let Some(user) = id(&json, "id") {
                  state.friends.forget(user);
               }
            },
            _ => return,
         }
         state.redraw();
      });
   }

   fn render(tag: Hook, user: u64) -> Option<Rendered> {
      let (rank, days) = rank_of(user)?;
      let piece = match tag {
         Hook::Section => Piece { text: logic::card(rank, days), color: None, icons: Vec::new() },
         Hook::Chat => Piece {
            text:  "Friend".to_owned(),
            color: None,
            icons: vec![Glyph { art: GlyphArt::Svg(FRIEND_SVG.to_owned()), color: None, uri: None }],
         },
         Hook::Names => Piece {
            text:  format!("{} {}", rank.emoji, rank.title),
            color: Some(rank.color),
            icons: vec![Glyph { art: GlyphArt::Svg(RANK_SVG.to_owned()), color: Some(rank.color), uri: None }],
         },
         _ => return None,
      };
      Some(Rendered { pieces: vec![piece], tint: None })
   }

   fn menu_action_visible(_tag: Hook, target: MenuTarget, user: u64) -> bool {
      target == MenuTarget::User && rank_of(user).is_some()
   }

   fn menu_children(_tag: Hook, _target: MenuTarget, _id: u64) -> Vec<Choice> {
      Vec::new()
   }

   async fn menu_action(_tag: Hook, _child: Option<u32>, target: MenuTarget, user: u64) {
      if target != MenuTarget::User {
         return;
      }
      let Some((rank, days)) = rank_of(user) else {
         toast("Friendship Ranks: you are not friends with this person");
         return;
      };
      let close = Choice { label: "Close".to_owned(), icon: None, danger: false };
      let _ = choose(Some(format!("{} {}", rank.emoji, rank.title)), Some(logic::card(rank, days)), vec![close]).await;
   }
}
