//! IRC Colors (Vencord's IrcColors): everyone's name takes a colour worked out from their id.

mod logic;
#[path = "../../shared/role_colour.rs"]
mod role_colour;

use std::{
   cell::RefCell,
   collections::HashMap,
};

use role_colour::Heard;
use sunbird::plugin::{
   gateway::{
      Payload,
      Subscription,
   },
   host::{
      Platform,
      current_user,
      defer,
      running_on,
   },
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

/// Hues remembered before the list starts over.
const KEPT: usize = 4096;

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Mode {
   #[choice(value = "name", label = "Name")]
   Name,
   #[choice(value = "dot", label = "Dot after the name")]
   Dot,
   #[choice(value = "tint", label = "Name and message text")]
   Tint,
   #[choice(value = "both", label = "Dot, name and message text")]
   Both,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "lightness",
      title = "Lightness",
      description = "Lightness, in %. Change if the colors are too light or too dark",
      default = 70.0
   )]
   lightness:  f64,
   #[setting(
      key = "saturation",
      title = "Saturation",
      description = "Saturation, in %. Change if the colors are too vibrant or dull",
      default = 100.0
   )]
   saturation: f64,
   #[setting(
      key = "seed",
      title = "Seed",
      description = "Changing this will shuffle everyone's username color to a new color",
      default = ""
   )]
   seed:       String,
   #[setting(
      key = "memberListColors",
      title = "Member List Colors",
      description = "Show the colors in the member list, as a dot after each name",
      default = true
   )]
   lists:      bool,
   #[setting(
      key = "applyColorOnlyToUsersWithoutColor",
      title = "Apply Color Only To Users Without Color",
      description = "Apply colors only to users who don't have a predefined color",
      default = false
   )]
   uncoloured: bool,
   #[setting(
      key = "applyColorOnlyInDms",
      title = "Apply Color Only In DMs",
      description = "Apply colors only in direct messages; do not apply colors in servers.",
      default = false
   )]
   dms:        bool,
   #[setting(
      key = "mode",
      title = "What to color in chat",
      description = "Phones can't color a name on its own, so they show the dot instead",
      default = Mode::Name
   )]
   mode:       Mode,
   #[setting(
      key = "dmContrast",
      title = "Keep DM Colors Apart",
      description = "In a DM, flip the other person's color when it sits too close to yours",
      default = false
   )]
   contrast:   bool,
   #[setting(
      key = "skipSelf",
      title = "Leave My Own Name Alone",
      description = "Your own name and messages keep Discord's colors",
      default = false
   )]
   skip_self:  bool,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   /// The author's name on desktop. The id is the person's.
   Name,
   /// The same dot on phones. The id is the message's.
   Header,
   /// A message's name and text. The id is the message's.
   Message,
   List,
   /// Looks up whether a role already colours someone.
   Look,
   Roles,
}

#[derive(Default)]
struct State {
   decorators: Vec<Decorator>,
   roles:      Vec<Subscription>,
   hues:       HashMap<u64, u32>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

fn redraw() {
   STATE.with_borrow(|state| {
      for decorator in &state.decorators {
         decorator.invalidate(None);
      }
   });
}

/// Draws in the places the settings ask for, dropping the old drawings first.
fn place(options: &Options) -> Result<(), String> {
   STATE.with_borrow_mut(|state| {
      state.decorators.clear();
      state.roles.clear();
   });
   let phone = matches!(running_on(), Platform::Android | Platform::Ios);
   let mut wanted = Vec::new();
   if options.mode != Mode::Tint {
      wanted.push(if phone { (Hook::Header, Decoration::MessageHeader) } else { (Hook::Name, Decoration::AuthorName) });
   }
   if matches!(options.mode, Mode::Tint | Mode::Both) {
      wanted.push((Hook::Message, Decoration::MessageContent));
   }
   if options.lists {
      wanted.push((Hook::List, Decoration::MemberName));
   }
   let mut decorators = Vec::with_capacity(wanted.len());
   for (hook, place) in wanted {
      decorators.push(decorate(hook.into(), place.name(), 0).map_err(|err| format!("{}: {}", place.name(), err.name()))?);
   }
   let roles = if options.uncoloured { role_colour::watch(Hook::Roles.into()) } else { Vec::new() };
   STATE.with_borrow_mut(|state| {
      state.decorators = decorators;
      state.roles = roles;
   });
   Ok(())
}

fn hue(user: u64, seed: &str) -> u32 {
   STATE.with_borrow_mut(|state| {
      if state.hues.len() >= KEPT {
         state.hues.clear();
      }
      *state.hues.entry(user).or_insert_with(|| logic::hue(user, seed))
   })
}

/// The colour `user` gets here, or none where the settings leave Discord's own.
fn colour(user: u64, options: &Options) -> Option<u32> {
   let me = current_user();
   if options.skip_self && me == Some(user) {
      return None;
   }
   let here = role_colour::here();
   if (options.dms || options.uncoloured) && here.is_none() {
      return None;
   }
   let guild = here.and_then(|here| here.guild);
   if options.dms && guild.is_some() {
      return None;
   }
   if options.uncoloured
      && let Some(guild) = guild
   {
      match role_colour::known(guild, user) {
         Some(None) => {},
         Some(Some(_)) => return None,
         None => {
            defer(Hook::Look.into(), user);
            return None;
         },
      }
   }
   let mut hue_here = hue(user, &options.seed);
   if options.contrast
      && here.is_some_and(|here| here.channel.is_some() && here.guild.is_none())
      && let Some(me) = me.filter(|me| *me != user)
   {
      hue_here = logic::apart(hue_here, hue(me, &options.seed));
   }
   Some(logic::hsl(hue_here, options.saturation, options.lightness))
}

fn dot(color: u32) -> Rendered {
   Rendered {
      pieces: vec![Piece {
         text:  "●".to_owned(),
         color: Some(color),
         icons: vec![Glyph { art: GlyphArt::Svg(DOT.to_owned()), color: Some(color), uri: None }],
      }],
      tint:   None,
   }
}

const fn tint(color: u32) -> Rendered {
   Rendered { pieces: Vec::new(), tint: Some(color) }
}

struct IrcColors;

#[sunbird_sdk::plugin(
   settings: Options,
   tags: Hook,
   grants: [gateway],
   description: "Makes username colors in chat unique, like in IRC clients",
   version: "0.2.0",
   author: "DavidHiFi",
)]
impl Plugin for IrcColors {
   async fn init() -> Result<(), String> {
      place(&Options::load())?;
      role_colour::arrive().await;
      redraw();
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      if key == OptionsKey::Seed {
         STATE.with_borrow_mut(|state| state.hues.clear());
      }
      if matches!(key, OptionsKey::Mode | OptionsKey::Lists | OptionsKey::Uncoloured) {
         let _ = place(&options);
      }
      redraw();
   }

   async fn account_switched(_user: u64) {
      redraw();
   }

   async fn place_changed(_place: Place) {
      if role_colour::arrive().await {
         redraw();
      }
   }

   async fn gateway_event(_tag: Hook, payload: &Payload) {
      if role_colour::heard(&payload.json()).await != Heard::Nobody {
         redraw();
      }
   }

   async fn deferred(_tag: Hook, user: u64) {
      let Some(guild) = role_colour::here().and_then(|here| here.guild) else {
         return;
      };
      if role_colour::colour(guild, user).await.is_none() {
         redraw();
      }
   }

   fn render(tag: Hook, id: u64) -> Option<Rendered> {
      let options = Options::load();
      match tag {
         Hook::Name if options.mode == Mode::Name => colour(id, &options).map(tint),
         Hook::Name | Hook::List => colour(id, &options).map(dot),
         Hook::Header => colour(drawn_message(id)?.author?, &options).map(dot),
         Hook::Message => colour(drawn_message(id)?.author?, &options).map(tint),
         Hook::Look | Hook::Roles => None,
      }
   }
}
