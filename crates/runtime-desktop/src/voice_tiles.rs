//! Redraws what fills people's call tiles for plugins that ask with a piece of
//! text starting [`SPEC`]: a large rounded picture, their banner behind it,
//! round tile corners and the glow of whoever speaks. The glow is made of
//! markers the scene fills in ([`crate::voice_meters`]), so it fades without
//! redrawing Discord.

use std::{
   cell::Cell,
   collections::HashMap,
   ffi::c_void,
   sync::{
      Mutex,
      OnceLock,
   },
};

use phoenix_hook::image::Image;
use phoenix_sigs::locate::voice_row::TilePicture;

use crate::{
   accessories::RenderedAccessory,
   gpui::{
      self,
      RawAnyElement,
      RawDiv,
   },
   members::{
      STREAMS,
      TILES,
   },
   tile_glow::{
      self,
      Band,
   },
   tile_hover,
   voice_meters::{
      self,
      Along,
      GLOW_REACH,
      Glow,
      Marker,
      Part,
      Picture,
      Spec,
      Spot,
      cover,
   },
   voice_rows::{
      self,
      ChildFn,
   },
};

/// How a piece's text asks for a tile's look, then `key=value` pairs joined by
/// `&`: `corner` (px), `radius` (percent of the picture), `zoom` (percent),
/// `at` (one of [`Spot::parse`]'s nine), `hide` (`1` leaves the tile's back
/// out), `ring` (`box` or `picture`, what lights up), `c1` and `c2` (its
/// colors, `RRGGBB`), `hover` (`1` draws a line around the tile under the
/// pointer), `deaf` (`1` keeps the light while the account is deafened), and
/// `avatar` and `banner`, paths on Discord's CDN without an extension, and
/// `play` (`hover`, `always` or `never`, when an animated banner moves).
pub const SPEC: &str = "sunbird:call-tile?";

const CDN: &str = "https://cdn.discordapp.com/";
/// The space a glow needs between the picture and the tile's edge.
const GLOW_ROOM: f32 = 15.0;
/// How far a picture that is not in the middle stays from the edge.
const SIDE_ROOM: f32 = 12.0;
/// The smallest picture worth drawing.
const SMALLEST: f32 = 8.0;
/// The width of the line around a hovered tile.
const HOVER: f32 = 2.0;
/// A banner's width over its height until its own is known: Discord's 5:2.
const BANNER: f32 = 2.5;
/// The widest an animated banner is fetched, since every frame of it is kept.
const MOVING: f32 = 512.0;
/// Banners whose shape is kept before the oldest are forgotten.
const RATIOS_KEPT: usize = 256;

/// Each banner's own width over its height, by path, read once from the
/// picture's first bytes. `None` while it is being read or if it couldn't be.
static RATIOS: Mutex<Option<HashMap<String, Option<f32>>>> = Mutex::new(None);

static FOUND: OnceLock<TilePicture> = OnceLock::new();
static ORIG_CONTENT: OnceLock<ChildFn> = OnceLock::new();
static ORIG_SPEAKING: OnceLock<ChildFn> = OnceLock::new();

thread_local! {
   /// The render whose content was last seen on this thread, by its frame, and
   /// the picture it drew.
   static CONTENT: Cell<Option<(usize, Content)>> = const { Cell::new(None) };
}

/// The picture on a tile.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Content {
   picture: Picture,
   /// Whether it was drawn here and not by Discord.
   own:     bool,
}

/// What lights up when someone speaks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lit {
   Tile,
   Picture,
}

/// When an animated banner plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Play {
   Hover,
   Always,
   Never,
}

/// How a plugin wants someone's tile.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
   corner: f32,
   /// The share of the picture's side its corners take, `0.0..=0.5`.
   radius: f32,
   zoom:   f32,
   at:     Spot,
   hide:   bool,
   lit:    Lit,
   glow:   Glow,
   hover:  bool,
   avatar: Option<String>,
   banner: Option<String>,
   play:   Play,
}

impl Look {
   /// Reads a piece's text, `None` when it asks for no look. Unknown keys and
   /// bad values keep the defaults.
   pub fn parse(text: &str) -> Option<Self> {
      let mut look = Self {
         corner: 12.0,
         radius: 0.05,
         zoom:   1.0,
         at:     Spot::at(Along::Center, Along::Center),
         hide:   false,
         lit:    Lit::Tile,
         glow:   Glow {
            colors: [0xFF23_A55A; 2],
            deaf:   false,
         },
         hover:  false,
         avatar: None,
         banner: None,
         play:   Play::Hover,
      };
      for (key, value) in text
         .strip_prefix(SPEC)?
         .split('&')
         .filter_map(|pair| pair.split_once('='))
      {
         match key {
            "corner" => look.corner = number(value, 0.0, 100.0).unwrap_or(look.corner),
            "radius" => {
               look.radius =
                  number(value, 0.0, 50.0).map_or(look.radius, |percent| percent / 100.0);
            },
            "zoom" => {
               look.zoom = number(value, 10.0, 300.0).map_or(look.zoom, |percent| percent / 100.0);
            },
            "at" => look.at = Spot::parse(value).unwrap_or(look.at),
            "hide" => look.hide = value == "1",
            "ring" => {
               look.lit = if value == "picture" {
                  Lit::Picture
               } else {
                  Lit::Tile
               };
            },
            "c1" => look.glow.colors[0] = color(value).unwrap_or(look.glow.colors[0]),
            "c2" => look.glow.colors[1] = color(value).unwrap_or(look.glow.colors[1]),
            "deaf" => look.glow.deaf = value == "1",
            "hover" => look.hover = value == "1",
            "avatar" => look.avatar = path(value),
            "banner" => look.banner = path(value),
            "play" => {
               look.play = match value {
                  "always" => Play::Always,
                  "never" => Play::Never,
                  _ => Play::Hover,
               };
            },
            _ => {},
         }
      }
      Some(look)
   }

   /// What a plugin asked for on `user`'s tile, or on the stream they share.
   fn of(user: u64, stream: bool) -> Option<Self> {
      let decorations = if stream { &STREAMS } else { &TILES };
      Self::among(&decorations.lookup(user)?)
   }

   /// Whether the line around the whole tile lights up, not a glow around a
   /// picture of ours. Streams and cameras show no picture of ours, so they
   /// light the tile even when the picture was asked for: Discord's own border
   /// would otherwise stay, at its smaller corners, and lose them to the
   /// tile's rounder clip.
   const fn lights_tile(&self, stream: bool, own_picture: bool) -> bool {
      matches!(self.lit, Lit::Tile) || stream || !own_picture
   }

   /// The look among one tile's `items`. The light stays while the account is
   /// deafened when the tile asks for it or when its meters stay too, as
   /// HaloCalls followed VoiceVUMeters' setting.
   pub fn among(items: &[RenderedAccessory]) -> Option<Self> {
      let mut look = items.iter().find_map(|item| Self::parse(&item.text))?;
      look.glow.deaf |= items
         .iter()
         .filter_map(|item| Spec::parse(&item.text))
         .any(|spec| spec.deaf);
      Some(look)
   }

   /// The picture on a tile of `width` by `height`, `None` when it has no room
   /// for one.
   fn picture(&self, width: f32, height: f32) -> Option<Picture> {
      let short = width.min(height);
      let middle = Spot::at(Along::Center, Along::Center);
      let mut inset = if self.at == middle { 0.0 } else { SIDE_ROOM };
      if self.lit == Lit::Picture {
         // What the zoom leaves free around the picture counts as room.
         inset = (1.0 - self.zoom)
            .mul_add(-0.5 * short, GLOW_ROOM)
            .max(inset);
      }
      let side = inset.mul_add(-2.0, short) * self.zoom;
      (side >= SMALLEST).then_some(Picture {
         side,
         radius: side * self.radius,
         pixels: true,
         spot: self.at,
         inset,
      })
   }
}

fn number(value: &str, least: f32, most: f32) -> Option<f32> {
   let value = value.parse::<f32>().ok()?;
   value.is_finite().then(|| value.clamp(least, most))
}

fn color(value: &str) -> Option<u32> {
   let hex = value.len() == 6 && value.bytes().all(|byte| byte.is_ascii_hexdigit());
   hex.then(|| u32::from_str_radix(value, 16).ok())
      .flatten()
      .map(|rgb| 0xFF00_0000 | rgb)
}

/// A path on the CDN that can only name a picture there.
fn path(value: &str) -> Option<String> {
   let plain = value
      .bytes()
      .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'/' | b'_'));
   let rooted = !value.starts_with('/') && !value.contains("//");
   (plain && rooted && !value.is_empty() && value.len() <= 200).then(|| value.to_owned())
}

/// The address of `path`'s picture, at least `px` pixels large where there is
/// a choice. Animated hashes (`a_...`) fetch `.gif` so animated banners and
/// avatars play instead of freezing on a static PNG.
fn address(path: &str, px: f32) -> String {
   if path.starts_with("embed/") {
      return format!("{CDN}{path}.png");
   }
   let size = [256u16, 512, 1024]
      .into_iter()
      .find(|&size| f32::from(size) >= px)
      .unwrap_or(1024);
   let ext = if animated(path) { "gif" } else { "png" };
   format!("{CDN}{path}.{ext}?size={size}")
}

/// Whether `path`'s picture is an animated one.
fn animated(path: &str) -> bool {
   path
      .rsplit('/')
      .next()
      .is_some_and(|hash| hash.starts_with("a_"))
}

/// The address of `path`'s picture standing still.
fn still(path: &str, px: f32) -> String {
   address(path, px).replacen(".gif?", ".png?", 1)
}

/// `banner`'s width over its height, or [`BANNER`] until it is known. The
/// first ask reads the picture's header in the background and redraws the
/// tiles once it lands, so the banner can be fitted to its real shape.
fn ratio(banner: &str) -> f32 {
   let mut ratios = RATIOS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
   let ratios = ratios.get_or_insert_with(HashMap::new);
   if let Some(known) = ratios.get(banner) {
      return known.unwrap_or(BANNER);
   }
   if ratios.len() >= RATIOS_KEPT {
      ratios.clear();
   }
   ratios.insert(banner.to_owned(), None);
   let (banner, source) = (banner.to_owned(), address(banner, 256.0));
   let _ = std::thread::Builder::new()
      .name("sunbird-banner-shape".to_owned())
      .spawn(move || {
         let head = vec![("Range".to_owned(), "bytes=0-63".to_owned())];
         let Some(found) = phoenix_runtime::fetch::get_with(&source, head)
            .ok()
            .and_then(|head| shape(&head))
         else {
            return;
         };
         let mut ratios = RATIOS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
         if let Some(slot) = ratios.as_mut().and_then(|ratios| ratios.get_mut(&banner)) {
            *slot = Some(found);
         }
         drop(ratios);
         crate::accessories::invalidate_discord_windows();
      });
   BANNER
}

/// The width over the height of the GIF or PNG starting with `head`.
fn shape(head: &[u8]) -> Option<f32> {
   let [width, height] = if head.starts_with(b"GIF8") {
      let half = |at: usize| Some(u16::from_le_bytes(head.get(at..at + 2)?.try_into().ok()?));
      [u32::from(half(6)?), u32::from(half(8)?)]
   } else if head.starts_with(b"\x89PNG\r\n\x1a\n") {
      let word = |at: usize| Some(u32::from_be_bytes(head.get(at..at + 4)?.try_into().ok()?));
      [word(16)?, word(20)?]
   } else {
      return None;
   };
   #[expect(clippy::cast_precision_loss, reason = "picture sides are far below 2^24")]
   let ratio = width as f32 / height as f32;
   (width > 0 && height > 0 && (0.5..=8.0).contains(&ratio)).then_some(ratio)
}

/// The size that covers a `width` by `height` tile with a picture of `ratio`
/// (its width over its height) without stretching it, like CSS's `cover`.
fn covering(width: f32, height: f32, ratio: f32) -> [f32; 2] {
   let wide = width.max(height * ratio);
   [wide, wide / ratio]
}

/// Hooks the two calls that fill a tile. Without them tiles keep Discord's
/// picture and speaking border, and take only their corners.
pub fn install(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>) {
   gpui::locate_img(ix);
   match crate::located::TILE_PICTURE.get(ix) {
      Ok(found) => {
         let (content, speaking) = (found.content_site, found.speaking_site);
         let _ = FOUND.set(found);
         voice_rows::hook(
            image,
            "tile content",
            content,
            &ORIG_CONTENT,
            content_detour,
         );
         voice_rows::hook(
            image,
            "speaking border",
            speaking,
            &ORIG_SPEAKING,
            speaking_detour,
         );
      },
      Err(err) => log::warn!("voice tiles: pictures disabled: {err}"),
   }
}

unsafe extern "C" fn content_detour(
   out: *mut c_void,
   div: *mut c_void,
   child: *mut c_void,
   frame: *const u8,
) -> *mut c_void {
   let Some(orig) = ORIG_CONTENT.get().copied() else {
      return out;
   };
   CONTENT.set(None);
   let mut redrawn = None;
   if TILES.active() && !frame.is_null() && !child.is_null() {
      redrawn = std::panic::catch_unwind(|| redraw(child.cast(), frame))
         .ok()
         .flatten();
   }
   let child = redrawn
      .as_mut()
      .map_or(child, |element| std::ptr::from_mut(element).cast());
   // SAFETY: forwards `Div::child`'s own arguments, the child maybe wrapped in
   // an element of ours, which `Div::child` takes over either way.
   unsafe { orig(out, div, child) }
}

/// The tile content that takes the place of Discord's picture at `child`, which
/// goes into it unseen. `None`, with `child` untouched, for cameras and tiles
/// no plugin has a picture for.
fn redraw(child: *mut RawAnyElement, frame: *const u8) -> Option<RawAnyElement> {
   let found = FOUND.get()?;
   // SAFETY: `frame` is the tile render's own frame, live during its call, and
   // the locator decoded what it keeps in these slots.
   let (camera, height, context) = unsafe {
      (
         frame.add(found.camera).read(),
         frame.add(found.height).cast::<f32>().read_unaligned(),
         frame
            .add(found.context)
            .cast::<*const *mut c_void>()
            .read_unaligned(),
      )
   };
   if camera != 0 {
      return None;
   }
   let width = voice_rows::tile_width(frame)?;
   let note = |picture, own| {
      CONTENT.set(Some((frame.addr(), Content { picture, own })));
   };
   note(discords(width), false);
   let sized = |px: f32| (16.0..10_000.0).contains(&px);
   if !sized(width) || !sized(height) || context.is_null() || !context.is_aligned() {
      return None;
   }
   let user = voice_rows::participant(frame, false)?;
   let look = Look::of(user, false)?;
   let picture = look.picture(width, height)?;
   // SAFETY: the slot holds the render's `&mut Context`, whose first word is
   // its `&mut App`, as the locator saw it read.
   let app = unsafe { context.read() };
   let layer = gpui::with_app(app, || layer(&look, user, picture, width, height))?;
   // Nothing below fails once Discord's picture has moved.
   let mut unseen = gpui::raw_div()?;
   hide(&mut unseen);
   // SAFETY: `child` is the element the hooked call passes by address. It moves
   // into `unseen`, or stays where it is and is passed on.
   let mut native = unsafe { child.read_unaligned() };
   if !gpui::push_any(&mut unseen, &mut native) {
      return None;
   }
   let element = gpui::div_any(gpui::push_div(layer, unseen));
   note(picture, true);
   element
}

/// The picture Discord draws in the middle of a tile `width` wide.
fn discords(width: f32) -> Picture {
   let side = if width >= voice_rows::LARGE_TILE {
      80.0
   } else {
      40.0
   };
   Picture {
      side,
      radius: side / 2.0,
      pixels: false,
      spot: Spot::at(Along::Center, Along::Center),
      inset: 0.0,
   }
}

/// The banner, the glow and the picture, over the whole tile.
fn layer(look: &Look, user: u64, picture: Picture, width: f32, height: f32) -> Option<RawDiv> {
   let (row, col) = (Along::Center, Along::Center);
   let mut layer = cover(gpui::v_stack(0.0)?, row, col, |_| {});
   if let Some(banner) = &look.banner {
      // Fills the tile at the banner's own shape, centred and clipped by the
      // holder, as the web plugin's `background-size: cover` did. Discord's
      // `Img` keeps a picture's shape from its width, so a guessed shape only
      // ever grows past the tile until the real one is read.
      let size = covering(width, height, ratio(banner));
      let mut back = block(size)?;
      let source = still(banner, size[0]);
      let _ = gpui::push_any(&mut back, &mut gpui::image_any(&source, size[0], size[1], 0.0)?);
      let clipped = || {
         Some(cover(gpui::v_stack(0.0)?, row, col, |s| {
            s.set(s.at.overflow_x, OVERFLOW_HIDDEN);
            s.set(s.at.overflow_y, OVERFLOW_HIDDEN);
            s.lengths(&s.at.corner_radii, gpui::gpui_px(look.corner));
         }))
      };
      let mut holder = clipped()?;
      let moves = animated(banner) && look.play != Play::Never;
      if moves && look.play == Play::Hover {
         tile_hover::track(&mut holder, user);
      }
      layer = gpui::push_div(layer, gpui::push_div(holder, back));
      // Over the still one, which shows until the first frame is in.
      if moves
         && (look.play == Play::Always || tile_hover::over(user))
         && let Some(playing) = gpui::moving_image(
            &address(banner, size[0].min(MOVING)),
            &format!("halocord-banner-{user}"),
            size[0],
            size[1],
         )
      {
         layer = gpui::push_div(layer, gpui::push_div(clipped()?, playing));
      }
   }
   let mut square = block([picture.side; 2])?;
   if look.lit == Lit::Picture
      && let Some(slot) = glow_slot(look, user)
   {
      // A picture that does not fill its rounded square glows along its own
      // outline, as the web plugin's drop-shadow did; a filled one keeps the
      // rounded glow, which is the same all the way round.
      let outline = look.avatar.as_deref().and_then(|avatar| {
         tile_glow::outline(avatar, picture.side, picture.radius)
      });
      if let Some(outline) = outline {
         for (index, bands) in outline.layers.iter().enumerate().rev() {
            let Ok(index) = u8::try_from(index) else {
               continue;
            };
            for &band in bands {
               if let Some(glow) = band_marker(slot, Part::Shell(index), band, picture.side) {
                  square = gpui::push_div(square, glow);
               }
            }
         }
      } else {
         for reach in (1..=GLOW_REACH).rev() {
            let [inset, radius] = glow_layer(picture.radius, reach);
            let glow = marker(slot, Part::Glow(reach), inset, radius)?;
            square = gpui::push_div(square, glow);
         }
      }
   }
   let source = address(look.avatar.as_ref()?, picture.side);
   let mut image = gpui::image_any(&source, picture.side, picture.side, picture.radius)?;
   let _ = gpui::push_any(&mut square, &mut image);
   let Spot { row, col } = picture.spot;
   let holder = cover(gpui::v_stack(0.0)?, row, col, |s| {
      s.lengths(&s.at.padding, gpui::gpui_px(picture.inset));
   });
   Some(gpui::push_div(layer, gpui::push_div(holder, square)))
}

const OVERFLOW_HIDDEN: u8 = 2;

/// An element of `size` pixels that does not give way.
fn block([width, height]: [f32; 2]) -> Option<RawDiv> {
   let mut block = gpui::raw_div()?;
   gpui::style_div(&mut block, |s| {
      s.float(s.at.flex_shrink, 0.0);
      s.length(s.at.size[0], gpui::gpui_px(width));
      s.length(s.at.size[1], gpui::gpui_px(height));
   });
   Some(block)
}

/// Where the glow layer reaching `reach` pixels past a picture with corners of
/// `radius` sits: as far out as it reaches, its corners grown by as much, so
/// every layer runs the same distance from the picture all the way round.
fn glow_layer(radius: f32, reach: u8) -> [f32; 2] {
   let past = f32::from(reach);
   [-past, radius + past]
}

/// Where the line around a speaker's tile with corners of `corner` sits: on
/// the tile's very edge with the tile's own corners, so its rounded clip
/// leaves the whole line, corners too, and no gap opens inside the edge.
const fn tile_ring(corner: f32) -> [f32; 2] {
   [0.0, corner]
}

/// A marker over its parent, `inset` pixels in from its edges.
fn marker(slot: u16, part: Part, inset: f32, radius: f32) -> Option<RawDiv> {
   let mut marker = gpui::raw_div()?;
   gpui::style_div(&mut marker, |s| {
      s.set(s.at.position, gpui::POSITION_ABSOLUTE);
      s.lengths(&s.at.inset, gpui::gpui_px(inset));
      s.lengths(&s.at.corner_radii, gpui::gpui_px(radius));
      s.solid_background(
         Marker {
            slot,
            part,
            tile: true,
         }
         .color(),
      );
   });
   Some(marker)
}

/// A marker covering `band` of a picture `side` pixels square: the band's
/// place is the inset from each edge, since a marker fills between them.
fn band_marker(slot: u16, part: Part, band: Band, side: f32) -> Option<RawDiv> {
   let mut marker = gpui::raw_div()?;
   gpui::style_div(&mut marker, |s| {
      s.set(s.at.position, gpui::POSITION_ABSOLUTE);
      s.length(s.at.inset[0], gpui::gpui_px(band.y));
      s.length(s.at.inset[1], gpui::gpui_px(side - band.x - band.w));
      s.length(s.at.inset[2], gpui::gpui_px(side - band.y - band.h));
      s.length(s.at.inset[3], gpui::gpui_px(band.x));
      s.solid_background(
         Marker {
            slot,
            part,
            tile: true,
         }
         .color(),
      );
   });
   Some(marker)
}

/// The number `user`'s light goes by, when it can be drawn.
fn glow_slot(look: &Look, user: u64) -> Option<u16> {
   voice_rows::meters()
      .then(|| voice_meters::glow_slot(user, look.glow))
      .flatten()
}

/// Takes an element out of sight and out of its parent's layout.
fn hide(div: &mut RawDiv) {
   const DISPLAY_NONE: u8 = 3;
   gpui::style_div(div, |s| {
      s.set(s.at.display, DISPLAY_NONE);
      s.set(s.at.position, gpui::POSITION_ABSOLUTE);
      s.set(s.at.overflow_x, OVERFLOW_HIDDEN);
      s.set(s.at.overflow_y, OVERFLOW_HIDDEN);
      s.lengths(&s.at.max_size, gpui::gpui_px(0.0));
      s.float(s.at.opacity, 0.0);
   });
}

unsafe extern "C" fn speaking_detour(
   out: *mut c_void,
   div: *mut c_void,
   child: *mut c_void,
   frame: *const u8,
) -> *mut c_void {
   let Some(orig) = ORIG_SPEAKING.get().copied() else {
      return out;
   };
   let mut unseen = None;
   if TILES.active() && !frame.is_null() && !child.is_null() {
      unseen = std::panic::catch_unwind(|| {
         if !replaced(frame) {
            return None;
         }
         let mut unseen = gpui::raw_div()?;
         hide(&mut unseen);
         // SAFETY: as in `redraw`.
         let mut native = unsafe { child.cast::<RawAnyElement>().read_unaligned() };
         gpui::push_any(&mut unseen, &mut native)
            .then(|| gpui::div_any(unseen))
            .flatten()
      })
      .ok()
      .flatten();
   }
   let child = unseen
      .as_mut()
      .map_or(child, |element| std::ptr::from_mut(element).cast());
   // SAFETY: as in `content_detour`.
   unsafe { orig(out, div, child) }
}

/// Whether the tile drawn at `frame` shows who speaks in a way of ours, so
/// Discord's border goes.
fn replaced(frame: *const u8) -> bool {
   let Some((user, stream)) = voice_rows::participant(frame, false)
      .map(|user| (user, false))
      .or_else(|| voice_rows::participant(frame, true).map(|owner| (owner, true)))
   else {
      return false;
   };
   let Some(look) = Look::of(user, stream) else {
      return false;
   };
   if !look.glow.deaf && voice_meters::deafened() {
      return true;
   }
   // Either the tile's line or the picture's glow is ours, whichever `dress`
   // and `layer` drew.
   glow_slot(&look, user).is_some()
}

/// Whether the tile last filled on this thread shows a picture of ours. The
/// tile's children come right after its content in the same render.
fn own_picture() -> bool {
   CONTENT.get().is_some_and(|(_, content)| content.own)
}

fn content(frame: *const u8) -> Option<Content> {
   CONTENT
      .get()
      .filter(|&(at, _)| at == frame.addr())
      .map(|(_, content)| content)
}

/// The picture on the tile drawn at `frame`, `None` on cameras.
pub fn picture(frame: *const u8) -> Option<Picture> {
   content(frame).map(|content| content.picture)
}

/// Whether `text` asks for a look, which no tile shows as text.
pub fn is_look(text: &str) -> bool {
   text.starts_with(SPEC)
}

/// Gives the tile at `div` its corners, and on a person's tile the line around
/// speakers and the one under the pointer.
///
/// # Safety
///
/// `div` is the live `Div` its builder call just returned.
pub unsafe fn dress(div: *mut c_void, look: &Look, user: u64, stream: bool) {
   // SAFETY: the caller's live `Div`.
   if let Some(styled) = unsafe { gpui::styled(div.cast()) } {
      // SAFETY: as above, and nothing else runs on this render's elements.
      unsafe {
         gpui::restyle_base(styled, |s| {
            s.lengths(&s.at.corner_radii, gpui::gpui_px(look.corner));
            if look.hide {
               s.solid_background([0.0; 4]);
            } else {
               s.set(s.at.overflow_x, OVERFLOW_HIDDEN);
               s.set(s.at.overflow_y, OVERFLOW_HIDDEN);
            }
         });
      }
   }
   let own = !stream && own_picture();
   if look.lights_tile(stream, own)
      && let Some(ring) = glow_slot(look, user).and_then(|slot| {
         let [inset, radius] = tile_ring(look.corner);
         marker(slot, Part::Ring, inset, radius)
      })
   {
      voice_rows::add(div, ring);
   }
   if stream {
      return;
   }
   if look.hover {
      // Two colors take two elements: the top left corner's and the bottom
      // right one's.
      for (name, sides, argb) in [
         ("a", [0, 3], look.glow.colors[0]),
         ("b", [1, 2], look.glow.colors[1]),
      ] {
         if let Some(line) = hover_line(&format!("sunbird-tile-{name}-{user}"), sides, argb, look) {
            voice_rows::add(div, line);
         }
      }
   }
}

/// A line along two of a tile's sides while the pointer is over it.
fn hover_line(id: &str, sides: [usize; 2], argb: u32, look: &Look) -> Option<RawDiv> {
   let mut line = gpui::raw_div()?;
   gpui::style_div(&mut line, |s| {
      s.set(s.at.position, gpui::POSITION_ABSOLUTE);
      s.lengths(&s.at.inset, gpui::gpui_px(0.0));
      s.lengths(&s.at.corner_radii, gpui::gpui_px(look.corner));
      s.lengths(
         &sides.map(|side| s.at.border_widths[side]),
         gpui::gpui_px(HOVER),
      );
      s.hsla(s.at.border_color, [0.0; 4]);
   });
   gpui::hover_style(&mut line, id, |s| {
      s.hsla(s.at.border_color, gpui::argb_to_hsla(argb));
   })
   .then_some(line)
}

#[cfg(test)]
mod tests {
   use super::*;

   fn asks(keys: &str) -> Look {
      Look::parse(&format!("{SPEC}{keys}")).unwrap()
   }

   fn close(a: f32, b: f32) -> bool {
      (a - b).abs() < 0.01
   }

   #[test]
   fn the_meters_keep_the_light_while_deafened() {
      let item = |text: String| {
         RenderedAccessory {
            text,
            ..RenderedAccessory::default()
         }
      };
      let look = item(format!("{SPEC}corner=16"));
      let alone = Look::among(&[look.clone()]).unwrap();
      assert!(!alone.glow.deaf);
      let meters = item(format!("{}deaf=1", voice_meters::SPEC));
      assert!(Look::among(&[look.clone(), meters]).unwrap().glow.deaf);
      let quiet = item(format!("{}deaf=0", voice_meters::SPEC));
      assert!(!Look::among(&[look, quiet]).unwrap().glow.deaf);
      assert!(Look::among(&[]).is_none());
   }

   #[test]
   fn a_look_reads_back() {
      let look = asks(
         "corner=16&radius=12&zoom=90&at=top-left&hide=1&ring=picture&c1=89B4FA&c2=CBA6F7&hover=1&\
          deaf=1&avatar=avatars/1/a_b2&banner=banners/1/c3&play=always",
      );
      assert!(close(look.corner, 16.0) && close(look.radius, 0.12) && close(look.zoom, 0.9));
      assert_eq!(look.at, Spot::at(Along::Start, Along::Start));
      assert!(look.hide && look.hover && look.glow.deaf && look.lit == Lit::Picture);
      assert_eq!(look.glow.colors, [0xFF89_B4FA, 0xFFCB_A6F7]);
      assert_eq!(look.avatar.as_deref(), Some("avatars/1/a_b2"));
      assert_eq!(look.banner.as_deref(), Some("banners/1/c3"));
      assert_eq!(look.play, Play::Always);
      assert_eq!(asks("").play, Play::Hover);
      assert_eq!(asks("play=never").play, Play::Never);
   }

   #[test]
   fn bad_values_keep_the_defaults() {
      assert_eq!(
         asks("corner=x&radius=NaN&zoom=&at=no&c1=12&c2=+12345&later=1"),
         asks("")
      );
      assert!(close(asks("radius=90").radius, 0.5));
      assert_eq!(Look::parse("sunbird:voice-meter?corner=1"), None);
      assert_eq!(Look::parse("hello"), None);
   }

   #[test]
   fn only_the_cdns_pictures_are_fetched() {
      for bad in [
         "",
         "/avatars/1/a",
         "//evil/a",
         "avatars//a",
         "../a",
         "avatars/1/a.png",
         "a?size=1",
         "a@b",
         "a:b",
      ] {
         assert_eq!(path(bad), None, "{bad}");
      }
      assert!(path(&"a".repeat(300)).is_none());
      assert_eq!(
         address("avatars/1/a", 270.0),
         "https://cdn.discordapp.com/avatars/1/a.png?size=512"
      );
      assert_eq!(
         address("banners/1/a", 4000.0),
         "https://cdn.discordapp.com/banners/1/a.png?size=1024"
      );
      assert_eq!(
         address("banners/1/a_9ad5", 600.0),
         "https://cdn.discordapp.com/banners/1/a_9ad5.gif?size=1024"
      );
      assert_eq!(
         address("avatars/1/a_b2", 100.0),
         "https://cdn.discordapp.com/avatars/1/a_b2.gif?size=256"
      );
      assert_eq!(
         address("avatars/a_1/b2", 100.0),
         "https://cdn.discordapp.com/avatars/a_1/b2.png?size=256"
      );
      assert_eq!(
         address("embed/avatars/3", 270.0),
         "https://cdn.discordapp.com/embed/avatars/3.png"
      );
   }

   #[test]
   fn a_resting_banner_stands_still() {
      assert!(animated("banners/1/a_9ad5") && !animated("banners/a_1/9ad5"));
      assert_eq!(
         still("banners/1/a_9ad5", 600.0),
         "https://cdn.discordapp.com/banners/1/a_9ad5.png?size=1024"
      );
      assert_eq!(still("banners/1/b", 300.0), address("banners/1/b", 300.0));
   }

   #[test]
   fn a_picture_fills_its_tile() {
      let whole = asks("ring=box").picture(400.0, 300.0).unwrap();
      assert!(close(whole.side, 300.0) && close(whole.inset, 0.0));
      assert!(close(whole.radius, 15.0) && whole.pixels);
      let corner = asks("at=bottom-right").picture(400.0, 300.0).unwrap();
      assert!(close(corner.side, 276.0) && close(corner.inset, 12.0));
   }

   #[test]
   fn a_glow_has_room() {
      for zoom in [50, 90, 100, 120] {
         let look = asks(&format!("ring=picture&zoom={zoom}"));
         for short in [120.0f32, 300.0] {
            let picture = look.picture(500.0, short).unwrap();
            let free = (short - picture.side) / 2.0;
            assert!(zoom > 100 || free >= 14.0, "{zoom} {short} {free}");
         }
      }
      assert_eq!(asks("ring=picture").picture(30.0, 30.0), None);
   }

   #[test]
   fn the_tile_ring_follows_the_tiles_own_corners() {
      for corner in [0.0, 8.0, 12.0, 16.0, 100.0] {
         let look = asks(&format!("corner={corner}"));
         let [inset, radius] = tile_ring(look.corner);
         // On the edge, not a pixel in, and rounded exactly as the clip is.
         assert!(close(inset, 0.0) && close(radius, look.corner), "{corner}");
      }
   }

   #[test]
   fn every_glow_layer_runs_parallel_to_the_picture() {
      for radius in [0.0, 4.0, 20.0, 40.0] {
         let mut last = None;
         for reach in 1..=GLOW_REACH {
            let [inset, grown] = glow_layer(radius, reach);
            // Out by its reach, corners grown by as much: a constant gap.
            assert!(close(-inset, f32::from(reach)) && close(grown + inset, radius));
            if let Some(previous) = last {
               assert!(grown > previous);
            }
            last = Some(grown);
         }
      }
   }

   #[test]
   fn tiles_without_a_picture_of_ours_light_their_edge() {
      let tile = asks("");
      let picture = asks("ring=picture");
      assert!(tile.lights_tile(false, true) && tile.lights_tile(true, false));
      // The picture glows where it is ours.
      assert!(!picture.lights_tile(false, true));
      // Cameras and streams have none, so Discord's border must not stay.
      assert!(picture.lights_tile(false, false) && picture.lights_tile(true, false));
   }

   #[test]
   fn a_banner_covers_its_tile_at_its_own_shape() {
      // The owner's 750 by 370 banner on a 16:9 tile: the tile's height bounds it.
      let [wide, tall] = covering(748.0, 420.0, 750.0 / 370.0);
      assert!(close(tall, 420.0) && close(wide, 420.0 * 750.0 / 370.0));
      // A tile wider than the banner: its width bounds it.
      let [wide, tall] = covering(900.0, 300.0, 2.5);
      assert!(close(wide, 900.0) && close(tall, 360.0));
      for ratio in [1.0, 2.03, 2.5, 2.83] {
         let [wide, tall] = covering(500.0, 280.0, ratio);
         assert!(wide >= 500.0 - 0.01 && tall >= 280.0 - 0.01 && close(wide / tall, ratio));
         assert!(close(wide, 500.0) || close(tall, 280.0), "{ratio}");
      }
   }

   #[test]
   fn a_banners_shape_reads_from_its_header() {
      let mut gif = b"GIF89a".to_vec();
      gif.extend_from_slice(&750u16.to_le_bytes());
      gif.extend_from_slice(&370u16.to_le_bytes());
      assert!(close(shape(&gif).unwrap(), 750.0 / 370.0));
      let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
      png.extend_from_slice(&680u32.to_be_bytes());
      png.extend_from_slice(&240u32.to_be_bytes());
      assert!(close(shape(&png).unwrap(), 680.0 / 240.0));
      assert_eq!(shape(&gif[..8]), None);
      assert_eq!(shape(b"RIFF....WEBP"), None);
      let mut flat = b"GIF89a".to_vec();
      flat.extend_from_slice(&[1, 0, 0, 0]);
      assert_eq!(shape(&flat), None);
   }

   #[test]
   fn discords_picture_follows_the_tiles_width() {
      assert!(close(discords(124.0).side, 80.0) && close(discords(123.0).side, 40.0));
   }
}
