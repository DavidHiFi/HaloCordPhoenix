//! Force Role Color: your name above your messages in a colour you pick, wherever you post. Only
//! you see it.
//!
//! The colour is an `author-name` decoration on your own id that draws nothing but a tint, which
//! Sunbird gives the name itself where the message has no tint of its own (hook added on the
//! fork's `swarm/hooks-a`). A host without that hook shows your name as before.
//!
//! Not here, each for its own reason:
//! - The member list and the member search: their name rows take no colour from a plugin yet, and
//!   a `member-name` tint would need the same kind of hook in the member row builder.
//! - Gradients (the original's second and third colours): Phoenix draws a name in one colour, so
//!   a gradient needs a name painter that takes several.

mod logic;

use std::cell::RefCell;

use sunbird::plugin::{
   host::current_user,
   types::Place,
   ui::{
      Decorator,
      Rendered,
      current_place,
      decorate,
      toast,
   },
};
use sunbird_sdk::Decoration;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "primaryColor",
      title = "Name colour",
      description = "A hex colour like #89B4FA or #f80. Empty keeps your role colour",
      default = "#89B4FA"
   )]
   colour:   String,
   #[setting(
      key = "dmsOnly",
      title = "Only in DMs",
      description = "Colour your name only in DMs and group chats, where Discord shows no role colour",
      default = false
   )]
   dms_only: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Name,
}

#[derive(Default)]
struct State {
   tint:     Option<u32>,
   dms_only: bool,
   name:     Option<Decorator>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
}

fn apply(options: &Options) {
   let tint = logic::colour(&options.colour).map(logic::argb);
   if tint.is_none() && !options.colour.trim().is_empty() {
      toast("Force Role Color: that is not a hex colour, so your role colour stays");
   }
   STATE.with_borrow_mut(|state| {
      state.tint = tint;
      state.dms_only = options.dms_only;
      if state.name.is_none() {
         match decorate(Hook::Name.into(), Decoration::AuthorName.name(), 0) {
            Ok(decorator) => state.name = Some(decorator),
            Err(err) => toast(&format!("Force Role Color: names cannot be coloured here ({})", err.name())),
         }
      }
      redraw(state);
   });
}

fn redraw(state: &State) {
   if let (Some(name), Some(me)) = (&state.name, current_user()) {
      name.invalidate(Some(me));
   }
}

struct ForceRoleColor;

#[sunbird_sdk::plugin(
   enabled: false,
   platform: "desktop",
   settings: Options,
   grants: [],
   description: "Shows your name above your messages in a colour you pick, in every server and DM. Only you see it",
   version: "0.1.0",
   author: "HaloCord (from TestCord's ForceRoleColor by x2b)",
   tags: Hook,
)]
impl Plugin for ForceRoleColor {
   async fn init() -> Result<(), String> {
      apply(&Options::load());
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, settings: Options) {
      apply(&settings);
   }

   async fn place_changed(_place: Place) {
      // Decorations are kept per person, so a DMs-only colour is asked again in each chat.
      STATE.with_borrow(|state| {
         if state.dms_only {
            redraw(state);
         }
      });
   }

   fn render(_tag: Hook, user: u64) -> Option<Rendered> {
      let (tint, dms_only) = STATE.with_borrow(|state| (state.tint, state.dms_only));
      let tint = tint?;
      if current_user() != Some(user) || (dms_only && current_place().guild.is_some()) {
         return None;
      }
      Some(Rendered { pieces: Vec::new(), tint: Some(tint) })
   }
}
