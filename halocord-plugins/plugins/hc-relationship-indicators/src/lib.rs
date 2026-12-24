mod logic;

use std::{
   cell::RefCell,
   collections::HashMap,
};

use logic::Tie;
use sunbird::plugin::{
   discord::get,
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   json::Value as Json,
   log::{
      Level,
      write,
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
use sunbird_sdk::{
   Decoration,
   Event,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "messages",
      title = "In messages",
      description = "Show the icon after the author's name in messages",
      default = true
   )]
   messages: bool,
   #[setting(
      key = "list",
      title = "In the member list",
      description = "Show the icon after names in the member and DM lists",
      default = true
   )]
   list: bool,
   #[setting(
      key = "friends",
      title = "Mark friends",
      description = "Draw the friend icon",
      default = true
   )]
   friends: bool,
   #[setting(
      key = "blocked",
      title = "Mark blocked people",
      description = "Draw the blocked icon",
      default = true
   )]
   blocked: bool,
   #[setting(
      key = "friendColor",
      title = "Friend icon colour",
      description = "ARGB hex, like FF23A55A",
      default = "FF23A55A"
   )]
   friend_color: String,
   #[setting(
      key = "blockedColor",
      title = "Blocked icon colour",
      description = "ARGB hex, like FFF23F43",
      default = "FFF23F43"
   )]
   blocked_color: String,
}

const MESSAGES: u32 = 0;
const LIST: u32 = 1;
const CHANGED: u32 = 2;

const FRIEND: &str = concat!(
   r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">"#,
   r#"<path d="M12 3a4.5 4.5 0 1 1 0 9a4.5 4.5 0 1 1 0-9zM4 20c0-3.9 3.6-6.5 8-6.5s8 2.6 8 "#,
   r#"6.5v1H4z"/></svg>"#,
);
const BLOCKED: &str = concat!(
   r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill-rule="evenodd" "#,
   r#"d="M12 2a10 10 0 1 1 0 20a10 10 0 1 1 0-20zM6.3 7.7A7 7 0 0 0 16.3 17.7zM17.7 16.3A7 7 "#,
   r#"0 0 0 7.7 6.3z"/></svg>"#,
);

#[derive(Default)]
struct State {
   ties:   HashMap<u64, Tie>,
   decors: Vec<Decorator>,
   watch:  Vec<Subscription>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn id_of(value: &Json) -> Option<u64> {
   value.text().and_then(|text| text.parse().ok()).or_else(|| value.unsigned())
}

fn user_of(relationship: &Json) -> Option<u64> {
   relationship
      .get("id")
      .and_then(|id| id_of(&id))
      .or_else(|| relationship.get("user")?.get("id").and_then(|id| id_of(&id)))
}

fn color(hex: &str, fallback: u32) -> u32 {
   u32::from_str_radix(hex.trim().trim_start_matches('#'), 16).unwrap_or(fallback)
}

fn redraw() {
   STATE.with_borrow(|state| {
      for decor in &state.decors {
         decor.invalidate(None);
      }
   });
}

async fn load() -> Result<(), String> {
   let response = get("/users/@me/relationships".to_owned())
      .await
      .map_err(|err| format!("{err:?}"))?;
   if !(200..300).contains(&response.status) {
      return Err(format!("HTTP {}", response.status));
   }
   let list = Json::parse(&response.body).ok_or("not JSON")?;
   STATE.with_borrow_mut(|state| {
      state.ties.clear();
      for relationship in list.items() {
         if let Some(id) = user_of(&relationship) {
            let kind = relationship.get("type").and_then(|kind| kind.unsigned());
            logic::apply(&mut state.ties, id, kind);
         }
      }
   });
   redraw();
   Ok(())
}

fn decorations(options: &Options) -> Result<Vec<Decorator>, String> {
   let mut decors = Vec::new();
   if options.messages {
      let decor = decorate(MESSAGES, Decoration::AuthorName.name(), 0);
      decors.push(decor.map_err(|err| format!("{err:?}"))?);
   }
   if options.list {
      let decor = decorate(LIST, Decoration::MemberName.name(), 0);
      decors.push(decor.map_err(|err| format!("{err:?}"))?);
   }
   Ok(decors)
}

struct RelationshipIndicators;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway, discord_read],
   description: "An icon after the names of friends and blocked people",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for RelationshipIndicators {
   async fn init() -> Result<(), String> {
      let watch = [Event::RelationshipAdd, Event::RelationshipUpdate, Event::RelationshipRemove]
         .into_iter()
         .map(|event| {
            let all = Filter { channel: None, guild: None, author: None };
            subscribe(CHANGED, event.name(), all)
         })
         .collect::<Result<Vec<_>, _>>()
         .map_err(|err| format!("{err:?}"))?;
      let decors = decorations(&Options::load())?;
      STATE.with_borrow_mut(|state| {
         state.watch = watch;
         state.decors = decors;
      });
      if let Err(err) = load().await {
         write(Level::Warn, &format!("relationship-indicators: loading: {err}"));
      }
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, options: Options) {
      STATE.with_borrow_mut(|state| state.decors.clear());
      match decorations(&options) {
         Ok(decors) => STATE.with_borrow_mut(|state| state.decors = decors),
         Err(err) => write(Level::Warn, &format!("relationship-indicators: {err}")),
      }
      redraw();
   }

   async fn gateway_event(_tag: u32, payload: &Payload) {
      let json = payload.json();
      let Some(id) = user_of(&json) else {
         return;
      };
      let kind = if payload.event() == Event::RelationshipRemove.name() {
         None
      } else {
         json.get("type").and_then(|kind| kind.unsigned())
      };
      STATE.with_borrow_mut(|state| logic::apply(&mut state.ties, id, kind));
      STATE.with_borrow(|state| {
         for decor in &state.decors {
            decor.invalidate(Some(id));
         }
      });
   }

   fn render(_tag: u32, id: u64) -> Option<Rendered> {
      let tie = STATE.with_borrow(|state| state.ties.get(&id).copied())?;
      let options = Options::load();
      let (svg, color) = match tie {
         Tie::Friend if options.friends => (FRIEND, color(&options.friend_color, 0xFF23_A55A)),
         Tie::Blocked if options.blocked => (BLOCKED, color(&options.blocked_color, 0xFFF2_3F43)),
         _ => return None,
      };
      let glyph = Glyph { art: GlyphArt::Svg(svg.to_owned()), color: Some(color), uri: None };
      let piece = Piece { text: String::new(), color: None, icons: vec![glyph] };
      Some(Rendered { pieces: vec![piece], tint: None })
   }
}
