//! Role Colour Everywhere (Vencord's RoleColorEverywhere): people's top role colour in more
//! places. Message text takes it at the strength you pick, and voice channels show it as a dot.

#[path = "../../shared/role_colour.rs"]
mod role_colour;

use std::cell::RefCell;

use hcs_logic::roles::{
   alpha,
   argb,
};
use role_colour::Heard;
use sunbird::plugin::{
   gateway::{
      Payload,
      Subscription,
   },
   host::defer,
   stores::drawn_message,
   types::Place,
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

const DOT: &str = r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 16 16"><circle cx="8" cy="8" r="4.5" fill="currentColor"/></svg>"#;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "voiceUsers",
      title = "Voice Users",
      description = "Show role colors in the voice chat user list, as a dot after each name",
      default = true
   )]
   voice:      bool,
   #[setting(
      key = "colorChatMessages",
      title = "Color Chat Messages",
      description = "Color chat messages based on the author's role color",
      default = false
   )]
   messages:   bool,
   #[setting(
      key = "messageSaturation",
      title = "Message Saturation",
      description = "Intensity of message coloring, 0 to 100",
      default = 30.0
   )]
   saturation: f64,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   /// A message's text. The id is the message's.
   Text,
   /// A name in a voice channel. The id is the person's.
   Voice,
   Roles,
}

#[derive(Default)]
struct State {
   text:   Option<Decorator>,
   voice:  Option<Decorator>,
   /// Held so the role changes keep coming.
   _roles: Vec<Subscription>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

fn redraw_text(message: Option<u64>) {
   STATE.with_borrow(|state| {
      if let Some(text) = &state.text {
         text.invalidate(message);
      }
   });
}

fn redraw_voice(user: Option<u64>) {
   STATE.with_borrow(|state| {
      if let Some(voice) = &state.voice {
         voice.invalidate(user);
      }
   });
}

/// Draws in the places the settings ask for, dropping the old drawings first.
fn place(options: &Options) {
   STATE.set(State::default());
   // Discord builds without one of these places keep the other.
   let draw = |on: bool, hook: Hook, place: Decoration| on.then(|| decorate(hook.into(), place.name(), 0).ok()).flatten();
   let state = State {
      text:   draw(options.messages, Hook::Text, Decoration::MessageText),
      voice:  draw(options.voice, Hook::Voice, Decoration::VoiceUser),
      _roles: if options.messages || options.voice { role_colour::watch(Hook::Roles.into()) } else { Vec::new() },
   };
   STATE.set(state);
}

/// Who wrote a message on screen and the server it is in. None in a private chat, or while the
/// server is still being looked up.
fn author(message: u64) -> Option<(u64, u64)> {
   let drawn = drawn_message(message)?;
   let guild = drawn.guild.or_else(|| role_colour::known_guild(drawn.channel).flatten())?;
   Some((guild, drawn.author?))
}

/// The colour of `user`'s top role, asking for a look-up under `id` the first time.
fn known(hook: Hook, id: u64, guild: u64, user: u64) -> Option<u32> {
   role_colour::known(guild, user).unwrap_or_else(|| {
      defer(hook.into(), id);
      None
   })
}

struct RoleColourEverywhere;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   tags: Hook,
   grants: [gateway],
   description: "Adds the top role color anywhere possible",
   version: "0.2.0",
   author: "DavidHiFi",
)]
impl Plugin for RoleColourEverywhere {
   async fn init() -> Result<(), String> {
      place(&Options::load());
      role_colour::arrive().await;
      redraw_voice(None);
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      match key {
         OptionsKey::Saturation => redraw_text(None),
         OptionsKey::Voice | OptionsKey::Messages => place(&options),
      }
   }

   async fn place_changed(_place: Place) {
      if role_colour::arrive().await {
         redraw_voice(None);
      }
   }

   async fn gateway_event(_tag: Hook, payload: &Payload) {
      match role_colour::heard(&payload.json()).await {
         Heard::Nobody => {},
         Heard::People(people) => {
            redraw_text(None);
            for user in people {
               redraw_voice(Some(user));
            }
         },
         Heard::Everyone => {
            redraw_text(None);
            redraw_voice(None);
         },
      }
   }

   async fn deferred(tag: Hook, id: u64) {
      match tag {
         Hook::Text => {
            let Some(drawn) = drawn_message(id) else { return };
            let guild = match drawn.guild {
               Some(guild) => Some(guild),
               None => role_colour::guild_of(drawn.channel).await,
            };
            if let (Some(guild), Some(user)) = (guild, drawn.author)
               && role_colour::colour(guild, user).await.is_some()
            {
               redraw_text(Some(id));
            }
         },
         Hook::Voice => {
            if let Some(guild) = role_colour::here().and_then(|here| here.guild)
               && role_colour::colour(guild, id).await.is_some()
            {
               redraw_voice(Some(id));
            }
         },
         Hook::Roles => {},
      }
   }

   fn render(tag: Hook, id: u64) -> Option<Rendered> {
      match tag {
         Hook::Text => {
            let strength = alpha(Options::load().saturation);
            if strength == 0 {
               return None;
            }
            let Some((guild, user)) = author(id) else {
               if drawn_message(id).is_some_and(|drawn| drawn.guild.is_none() && role_colour::known_guild(drawn.channel).is_none()) {
                  defer(Hook::Text.into(), id);
               }
               return None;
            };
            let rgb = known(Hook::Text, id, guild, user)?;
            Some(Rendered { pieces: Vec::new(), tint: Some(argb(rgb, strength)) })
         },
         Hook::Voice => {
            let guild = role_colour::here()?.guild?;
            let color = Some(argb(known(Hook::Voice, id, guild, id)?, 0xFF));
            Some(Rendered {
               pieces: vec![Piece {
                  text: "●".to_owned(),
                  color,
                  icons: vec![Glyph { art: GlyphArt::Svg(DOT.to_owned()), color, uri: None }],
               }],
               tint:   None,
            })
         },
         Hook::Roles => None,
      }
   }
}
