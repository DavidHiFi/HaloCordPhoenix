mod logic;

use std::cell::RefCell;

use logic::{
   Guild,
   Owners,
};
use sunbird::plugin::{
   gateway::{
      Filter,
      Payload,
      Subscription,
      subscribe,
   },
   json::{
      Kind,
      Value,
   },
   ui::{
      Decorator,
      Glyph,
      GlyphArt,
      Piece,
      Rendered,
      current_place,
      decorate,
   },
};
use sunbird_sdk::{
   Decoration,
   Event,
};

/// Discord's owner crown, 24 by 24.
const CROWN_SVG: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="currentColor" d="M5 18a1 1 0 0 0-1 1 3 3 0 0 0 3 3h10a3 3 0 0 0 3-3 1 1 0 0 0-1-1H5ZM3.04 7.76a1 1 0 0 0-1.52 1.15l2.25 6.42a1 1 0 0 0 .94.67h14.55a1 1 0 0 0 .95-.71l1.94-6.45a1 1 0 0 0-1.55-1.1l-4.11 3-3.55-5.33.82-.82a.83.83 0 0 0 0-1.18l-1.17-1.17a.83.83 0 0 0-1.18 0l-1.17 1.17a.83.83 0 0 0 0 1.18l.82.82-3.61 5.42-4.41-3.07Z"/></svg>"#;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "onlyLargeServers",
      title = "Only where Discord hides it",
      description = "Draw the crown only in large servers, where Discord leaves it out. Turn off to draw it in every server, which can show two crowns in small ones",
      default = true
   )]
   only_large: bool,
   #[setting(
      key = "crownColor",
      title = "Crown color",
      description = "A hex color like #faa61a. Leave empty for Discord's own gold",
      default = ""
   )]
   color:      String,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Ready,
   Guild,
   GuildGone,
   Draw,
}

#[derive(Default)]
struct State {
   owners:    Owners,
   hooks:     Vec<Subscription>,
   decorator: Option<Decorator>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

fn id(json: &Value, key: &str) -> Option<u64> {
   json.get(key)?.unsigned()
}

impl State {
   fn redraw(&self) {
      if let Some(decorator) = &self.decorator {
         decorator.invalidate(None);
      }
   }

   fn guild(&mut self, guild: &Value) {
      let Some(guild_id) = id(guild, "id") else {
         return;
      };
      // READY can carry the server under `properties`; GUILD_CREATE and GUILD_UPDATE at the top.
      let properties = guild.get("properties");
      let owner = properties.as_ref().and_then(|props| id(props, "owner_id")).or_else(|| id(guild, "owner_id"));
      let Some(owner) = owner else {
         return;
      };
      let before = self.owners.get(guild_id);
      let large = match guild.get("large").and_then(|value| value.boolean()) {
         Some(large) => large,
         None => before.is_some_and(|known| known.large),
      };
      let info = Guild { owner, large };
      if before != Some(info) {
         self.owners.put(guild_id, info);
         self.redraw();
      }
   }
}

struct ForceOwnerCrown;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway],
   description: "Shows the owner crown next to the server owner's name in the member list, even in large servers",
   version: "0.1.0",
   author: "DavidHiFi",
   tags: Hook,
)]
impl Plugin for ForceOwnerCrown {
   async fn init() -> Result<(), String> {
      let all = || Filter { channel: None, guild: None, author: None };
      let gateway = |err: sunbird::plugin::gateway::GatewayError| err.name().to_owned();
      let mut hooks = Vec::new();
      for (hook, event) in [
         (Hook::Ready, Event::Ready.name()),
         (Hook::Guild, Event::GuildCreate.name()),
         (Hook::Guild, "GUILD_UPDATE"),
         (Hook::GuildGone, Event::GuildDelete.name()),
      ] {
         hooks.push(subscribe(hook.into(), event, all()).map_err(gateway)?);
      }
      let decorator = decorate(Hook::Draw.into(), Decoration::MemberName.name(), 0)
         .map_err(|err| format!("member-name: {}", err.name()))?;
      STATE.with_borrow_mut(|state| {
         state.hooks = hooks;
         state.decorator = Some(decorator);
      });
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, _settings: Options) {
      STATE.with_borrow(State::redraw);
   }

   async fn gateway_event(tag: Hook, payload: &Payload) {
      let json = payload.json();
      STATE.with_borrow_mut(|state| match tag {
         Hook::Ready => {
            state.owners.clear();
            let guilds = json.get("guilds").filter(|list| list.kind() == Kind::Array);
            for guild in guilds.map(|list| list.items()).unwrap_or_default() {
               state.guild(&guild);
            }
            state.redraw();
         },
         Hook::Guild => state.guild(&json),
         Hook::GuildGone => {
            if let Some(guild) = id(&json, "id") {
               state.owners.forget(guild);
            }
         },
         Hook::Draw => {},
      });
   }

   fn render(_tag: Hook, user: u64) -> Option<Rendered> {
      let options = Options::load();
      let guild = current_place().guild;
      let crowned = STATE.with_borrow(|state| logic::crowned(&state.owners, guild, user, options.only_large));
      if !crowned {
         return None;
      }
      let color = logic::hex(&options.color).unwrap_or(logic::CROWN);
      let icon = Glyph { art: GlyphArt::Svg(CROWN_SVG.to_owned()), color: Some(color), uri: None };
      Some(Rendered { pieces: vec![Piece { text: String::new(), color: Some(color), icons: vec![icon] }], tint: None })
   }
}
