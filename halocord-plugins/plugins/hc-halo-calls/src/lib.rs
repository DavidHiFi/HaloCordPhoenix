//! Halo Calls (HaloCord's HaloCalls, once RoundedVCPFP): fills voice call tiles with the
//! person's full-size picture, rounded, over their profile banner, and lights it while they
//! speak. Rejoining calls after a restart lives in Voice Rejoin.

mod logic;

use std::{
   cell::{
      Cell as Flag,
      RefCell,
   },
   collections::{
      HashMap,
      VecDeque,
      hash_map::Entry,
   },
};

use sunbird::plugin::{
   discord::get,
   host::{
      defer,
      sleep,
   },
   json::Value,
   stores::{
      Cell,
      sql,
   },
   ui::{
      Decorator,
      Piece,
      Rendered,
      decorate,
   },
   voice,
};

const TILES: u32 = 2;
const STREAMS: u32 = 3;
/// The places by name: the SDK this builds against has no names for them yet.
const PLACES: [(u32, &str); 2] = [(TILES, "call-tile"), (STREAMS, "stream-tile")];
/// Reads a person's picture from the cache.
const LOAD: u32 = 10;
/// Works through the profile look-ups one at a time.
const FETCH: u32 = 11;
/// Puts a failed look-up back in line after its wait.
const RETRY: u32 = 12;

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Spot {
   #[choice(value = "top-left", label = "Top left")]
   TopLeft,
   #[choice(value = "top", label = "Top middle")]
   Top,
   #[choice(value = "top-right", label = "Top right")]
   TopRight,
   #[choice(value = "left", label = "Middle left")]
   Left,
   #[choice(value = "center", label = "Center")]
   Center,
   #[choice(value = "right", label = "Middle right")]
   Right,
   #[choice(value = "bottom-left", label = "Bottom left")]
   BottomLeft,
   #[choice(value = "bottom", label = "Bottom middle")]
   Bottom,
   #[choice(value = "bottom-right", label = "Bottom right")]
   BottomRight,
}

impl Spot {
   const fn name(self) -> &'static str {
      match self {
         Self::TopLeft => "top-left",
         Self::Top => "top",
         Self::TopRight => "top-right",
         Self::Left => "left",
         Self::Center => "center",
         Self::Right => "right",
         Self::BottomLeft => "bottom-left",
         Self::Bottom => "bottom",
         Self::BottomRight => "bottom-right",
      }
   }
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Indicator {
   #[choice(value = "box", label = "Tile border")]
   Box,
   #[choice(value = "picture", label = "Profile picture")]
   Picture,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Choice)]
enum Play {
   #[choice(value = "hover", label = "While you point at the tile")]
   Hover,
   #[choice(value = "always", label = "Always")]
   Always,
   #[choice(value = "never", label = "Never")]
   Never,
}

impl Play {
   const fn name(self) -> &'static str {
      match self {
         Self::Hover => "hover",
         Self::Always => "always",
         Self::Never => "never",
      }
   }
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "tiles",
      title = "Full profile pictures",
      description = "Fills each voice tile with the person's full-size picture, with rounded corners",
      default = true
   )]
   tiles:       bool,
   #[setting(
      key = "avatarRadius",
      title = "Picture rounding",
      description = "0 is a square, 50 and up is a circle, from 0 to 52",
      default = 5.0
   )]
   radius:      f64,
   #[setting(
      key = "cornerRadius",
      title = "Tile rounding",
      description = "Corner rounding of the tile itself in pixels, from 0 to 52",
      default = 12.0
   )]
   corner:      f64,
   #[setting(
      key = "zoom",
      title = "Picture size",
      description = "Lower values shrink the picture inside the tile, from 25 to 100 percent",
      default = 100.0
   )]
   zoom:        f64,
   #[setting(
      key = "picturePosition",
      title = "Picture position",
      description = "Where the picture sits in its tile. Off the center it keeps 12 pixels from the edge",
      default = Spot::Center
   )]
   spot:        Spot,
   #[setting(
      key = "showUserBanners",
      title = "Profile banners",
      description = "Uses the person's profile banner as the tile background when they have no USRBG background",
      default = true
   )]
   banners:     bool,
   #[setting(
      key = "playBanners",
      title = "Play animated banners",
      description = "When a moving banner plays on its tile. Always uses more of your graphics card",
      default = Play::Hover
   )]
   play:        Play,
   #[setting(
      key = "preferBanners",
      title = "Banners over USRBG",
      description = "Shows the profile banner even when the person has a USRBG background. HaloCord draws no USRBG backgrounds yet, so banners always show",
      default = false
   )]
   #[expect(dead_code, reason = "HaloCord draws no USRBG backgrounds, so the banner always wins")]
   prefer:      bool,
   #[setting(
      key = "hideTileBackground",
      title = "Hide tile background",
      description = "Turns off Discord's background box behind the picture",
      default = false
   )]
   hide:        bool,
   #[setting(
      key = "hideUserBackgrounds",
      title = "Hide user backgrounds",
      description = "Also hides backgrounds people set themselves, like USRBG banners",
      default = false
   )]
   hide_users:  bool,
   #[setting(
      key = "speakingIndicator",
      title = "Speaking glow",
      description = "Where the glow shows while someone talks. Camera tiles keep the tile border",
      default = Indicator::Box
   )]
   indicator:   Indicator,
   #[setting(
      key = "overrideGlow",
      title = "Custom glow colour",
      description = "Replaces Discord's green speaking ring with your own colour",
      default = false
   )]
   custom:      bool,
   #[setting(
      key = "glowColor",
      title = "Glow colour",
      description = "Main colour of the speaking glow, like #89B4FA",
      default = "#89B4FA"
   )]
   glow:        String,
   #[setting(
      key = "glowColor2",
      title = "Second glow colour",
      description = "Turns the glow into a gradient. Leave it empty for one colour",
      default = ""
   )]
   glow_second: String,
   #[setting(
      key = "hoverGlow",
      title = "Glow on hover",
      description = "Lights a tile's glow while your pointer is over it",
      default = false
   )]
   hover:       bool,
}

/// Where a person's pictures stand this session.
#[derive(Default)]
struct Known {
   pictures: logic::Pictures,
   /// Profile look-ups tried so far.
   tries:    u32,
   /// The profile answered, or gave up for the session.
   settled:  bool,
}

thread_local! {
   static PLACED: RefCell<Vec<Decorator>> = const { RefCell::new(Vec::new()) };
   static KNOWN: RefCell<HashMap<u64, Known>> = RefCell::new(HashMap::new());
   static QUEUE: RefCell<VecDeque<u64>> = const { RefCell::new(VecDeque::new()) };
   static RUNNING: Flag<bool> = const { Flag::new(false) };
}

fn redraw(user: Option<u64>) {
   PLACED.with_borrow(|placed| placed.iter().for_each(|place| place.invalidate(user)));
}

/// `user`'s pictures, starting their look-up the first time.
fn pictures(user: u64) -> logic::Pictures {
   KNOWN.with_borrow_mut(|known| match known.entry(user) {
      Entry::Occupied(seen) => seen.get().pictures.clone(),
      Entry::Vacant(slot) => {
         slot.insert(Known::default());
         defer(LOAD, user);
         logic::Pictures::default()
      },
   })
}

/// The voice server the account sits in, if any.
async fn guild() -> Option<u64> {
   voice::state().await.ok().filter(|state| state.connected)?.guild
}

/// `user`'s picture from the cache, before the profile answers.
async fn cached(user: u64) -> Option<String> {
   let rows = sql(
      "SELECT json_extract(CAST(v AS TEXT), '$.avatar'), \
       json_extract(CAST(v AS TEXT), '$.discriminator') FROM users WHERE k = ?"
         .to_owned(),
      vec![format!("{user:020}")],
   )
   .await
   .ok()?;
   let row = rows.rows.into_iter().next()?;
   let read = |cell: Option<&Cell>| match cell {
      Some(Cell::Text(text)) => Some(text.clone()),
      _ => None,
   };
   let own = read(row.first());
   let tag = read(row.get(1));
   Some(logic::avatar(user, None, None, own.as_deref(), tag.as_deref()))
}

fn text(value: &Value, key: &str) -> Option<String> {
   value.get(key)?.text()
}

/// Asks Discord for `user`'s profile, `None` when it did not answer.
async fn profile(user: u64) -> Option<logic::Pictures> {
   let guild = guild().await;
   let reply = get(logic::route(user, guild)).await.ok()?;
   if reply.status != 200 {
      return None;
   }
   let json = Value::parse(&reply.body)?;
   let account = json.get("user")?;
   let member = json.get("guild_member").and_then(|member| text(&member, "avatar"));
   let own = text(&account, "avatar");
   let tag = text(&account, "discriminator");
   let banner = text(&account, "banner");
   Some(logic::Pictures {
      avatar: Some(logic::avatar(user, guild, member.as_deref(), own.as_deref(), tag.as_deref())),
      banner: banner.and_then(|hash| logic::banner(user, Some(&hash))),
   })
}

/// Puts `user` in line for a profile look-up and starts the line if it stopped.
fn queue(user: u64) {
   QUEUE.with_borrow_mut(|queue| queue.push_back(user));
   if !RUNNING.get() {
      defer(FETCH, 0);
   }
}

/// One look-up at a time, 300 ms apart, as the original did to stay clear of rate limits.
async fn run() {
   if RUNNING.replace(true) {
      return;
   }
   while let Some(user) = QUEUE.with_borrow_mut(VecDeque::pop_front) {
      let answer = profile(user).await;
      let again = KNOWN.with_borrow_mut(|known| {
         let seen = known.entry(user).or_default();
         seen.tries += 1;
         let again = answer.is_none() && seen.tries < logic::TRIES;
         if let Some(pictures) = answer {
            seen.pictures = pictures;
         }
         seen.settled = !again;
         again
      });
      if again {
         defer(RETRY, user);
      } else {
         redraw(Some(user));
      }
      sleep(logic::GAP_MS).await;
   }
   RUNNING.set(false);
}

struct HaloCalls;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [gateway, discord_read, voice],
   description: "Fills voice call tiles with full-size profile pictures and banners, rounded, with a speaking glow",
   version: "0.1.2",
   author: "DavidHiFi",
)]
impl Plugin for HaloCalls {
   async fn init() -> Result<(), String> {
      let mut placed = Vec::with_capacity(PLACES.len());
      for (tag, place) in PLACES {
         placed.push(decorate(tag, place, 0).map_err(|err| {
            format!("Halo Calls needs a newer HaloCord: no {place} place ({})", err.name())
         })?);
      }
      PLACED.set(placed);
      Ok(())
   }

   async fn setting_changed(_key: OptionsKey, _options: Options) {
      redraw(None);
   }

   async fn deferred(tag: u32, user: u64) {
      match tag {
         LOAD => {
            if let Some(avatar) = cached(user).await {
               KNOWN.with_borrow_mut(|known| {
                  let seen = known.entry(user).or_default();
                  if !seen.settled {
                     seen.pictures.avatar = Some(avatar);
                  }
               });
               redraw(Some(user));
            }
            queue(user);
         },
         FETCH => run().await,
         RETRY => {
            let tries = KNOWN.with_borrow(|known| known.get(&user).map_or(1, |seen| seen.tries));
            sleep(logic::retry_ms(tries)).await;
            queue(user);
         },
         _ => {},
      }
   }

   fn render(tag: u32, id: u64) -> Option<Rendered> {
      let options = Options::load();
      if !options.tiles {
         return None;
      }
      // Streams take only the tile's rounding and background; their picture is the video.
      let pictures = if tag == TILES { pictures(id) } else { logic::Pictures::default() };
      // Banners show unless user backgrounds are hidden.
      let banner = (options.banners && !options.hide_users)
         .then_some(pictures.banner.as_deref())
         .flatten();
      let look = logic::Look {
         corner:  options.corner,
         radius:  options.radius,
         zoom:    options.zoom,
         at:      options.spot.name(),
         hide:    options.hide,
         picture: options.indicator == Indicator::Picture,
         colors:  logic::glow(options.custom, &options.glow, &options.glow_second),
         hover:   options.hover,
         avatar:  pictures.avatar.as_deref(),
         banner,
         play:    options.play.name(),
      };
      Some(Rendered {
         pieces: vec![Piece {
            text:  logic::spec(&look),
            color: None,
            icons: Vec::new(),
         }],
         tint:   None,
      })
   }
}
