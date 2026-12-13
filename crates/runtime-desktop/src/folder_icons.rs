//! Pictures in place of a collapsed server folder's icons. The grid's detour
//! has Discord draw the tile with no servers, which also drops the voice
//! badge. The grid hands back a finished element no layer fits in, so a second
//! detour pushes the image layer into the mask the grid starts from. Until a
//! link loads, the layer keeps the image it drew last, or the first server's
//! icon.

use std::{
   cell::Cell,
   ffi::c_void,
   panic::{
      self,
      AssertUnwindSafe,
   },
   sync::{
      Arc,
      OnceLock,
      PoisonError,
      RwLock,
      atomic::{
         AtomicBool,
         Ordering,
      },
   },
};

use phoenix_hook::image::Image;
use phoenix_sigs::{
   index::Isa,
   locate::folder_icon::{
      FIELDS,
      FOLDER,
      ID_BYTES,
      IdLayout,
      LAYER_BYTES,
      MASK_SIZES,
      SOURCE_BYTES,
   },
};

use crate::{
   gpui::RawAnyElement,
   server_list,
};

/// The tile's mask rounds the picture.
const TILE: u16 = 48;

// Each is over 16 bytes, so every C ABI returns it through a hidden slot as
// Discord does. Linux x86-64 keeps a mask 8 past a 16-byte boundary, so none
// is aligned past 8.
#[repr(C, align(8))]
struct Mask<const N: usize>([u8; N]);

#[repr(C, align(8))]
struct Source([u8; SOURCE_BYTES]);

#[repr(C, align(8))]
struct Layer {
   source: Source,
   fields: [u8; LAYER_BYTES - SOURCE_BYTES],
}

#[repr(C, align(8))]
struct Id([u8; ID_BYTES]);

// `FolderGrid::check` accepts a grid only for buffers of these sizes.
const _: () = assert!(
   size_of::<Mask<{ MASK_SIZES[0] }>>() == MASK_SIZES[0]
      && size_of::<Mask<{ MASK_SIZES[1] }>>() == MASK_SIZES[1]
      && size_of::<Source>() == SOURCE_BYTES
      && size_of::<Layer>() == LAYER_BYTES
      && size_of::<Id>() == ID_BYTES
);

/// Win64 passes the slide in the stack slot after the badge, so it sits
/// there. Hooked plainly, since `crate::hook_sret` would take `cx` in `x7`.
type GridFn = unsafe extern "C" fn(
   *const u8,
   *const u8,
   *const usize,
   usize,
   *const u8,
   f32,
   usize,
   usize,
   *mut c_void,
) -> RawAnyElement;
/// [`GridFn`] where the grid takes the badge's element id as a `&str` before
/// `cx`.
type NamedGridFn = unsafe extern "C" fn(
   *const u8,
   *const u8,
   *const usize,
   usize,
   *const u8,
   f32,
   usize,
   usize,
   *const u8,
   usize,
   *mut c_void,
) -> RawAnyElement;
/// The 12-byte shape after the id comes by pointer or in two registers, by
/// ABI, and is only forwarded.
type MaskFn<const N: usize> = unsafe extern "C" fn(*const u8, usize, usize) -> Mask<N>;
type LayerFn<const N: usize> = unsafe extern "C" fn(*mut Mask<N>, *mut Layer) -> Mask<N>;
type SourceFn = unsafe extern "C" fn(*const u8, usize) -> Source;
type FolderIdFn = unsafe extern "C" fn(*const u8, usize, u64) -> Id;

/// Picture id, folder `ElementId` key and URL, oldest first. A folder shows
/// its latest.
static ICONS: RwLock<Vec<(u64, u64, Arc<str>)>> = RwLock::new(Vec::new());
/// Read before every grid draws.
static ANY: AtomicBool = AtomicBool::new(false);
static HOOKED: OnceLock<Hooked> = OnceLock::new();
/// The trampoline of the hooked [`MaskFn`]. Apart from [`HOOKED`], since masks
/// outside folders start here too, also when the grid's hook fails.
static MASK_NEW: OnceLock<usize> = OnceLock::new();

thread_local! {
   /// The picture of the folder whose grid runs on this thread, until the
   /// grid starts its mask.
   static PENDING: Cell<Option<(Arc<str>, Layer)>> = const { Cell::new(None) };
}

/// `original` is a [`GridFn`] for [`grid`] and a [`NamedGridFn`] for
/// [`grid_named`], and `layer` a [`LayerFn`] for the mask size whose [`mask`]
/// is hooked.
struct Hooked {
   original:  usize,
   layer:     usize,
   source:    SourceFn,
   folder_id: FolderIdFn,
   id:        IdLayout,
   image:     u16,
   /// Where the layer's fields start past its source.
   gap:       usize,
}

/// Runs before `server_list` hooks the entry the locator reads.
pub fn install(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>) {
   let found = crate::located::FOLDER_GRID.get(ix).and_then(|found| {
      let id = found.check(Isa::HOST, || Ok(crate::located::SCALE_FADE.get(ix)?.layout))?;
      Ok((found, id))
   });
   let (found, id) = match found {
      Ok(found) => found,
      Err(err) => {
         log::warn!("folder icons: {err}, no folder pictures");
         return;
      },
   };
   let Some(mask_new) = found.mask_new else {
      log::warn!("folder icons: the grid builds its mask inline, no folder pictures");
      return;
   };
   let size = MASK_SIZES.iter().position(|&size| size == found.mask_size);
   let mask_detour = match size {
      Some(0) => mask::<{ MASK_SIZES[0] }> as *const () as usize,
      Some(1) => mask::<{ MASK_SIZES[1] }> as *const () as usize,
      _ => {
         log::warn!(
            "folder icons: no buffer for a {:#x} byte mask",
            found.mask_size
         );
         return;
      },
   };
   let grid_detour = if found.takes_name {
      grid_named as *const () as usize
   } else {
      grid as *const () as usize
   };
   // SAFETY: the locator found these with these signatures on this build,
   // and `check` matched the sizes they return by value.
   let (source, folder_id) = unsafe {
      (
         std::mem::transmute::<usize, SourceFn>(found.source),
         std::mem::transmute::<usize, FolderIdFn>(found.folder_id),
      )
   };
   // SAFETY: runs before Discord's threads, and `mask` has the constructor's
   // native ABI.
   let Some(new) =
      (unsafe { crate::hook::<usize>(image, mask_new, mask_detour, "folder icons mask") })
   else {
      return;
   };
   let _ = MASK_NEW.set(new);
   // SAFETY: runs before Discord's threads, and the detour has the grid's
   // native ABI.
   let Some(original) =
      (unsafe { crate::hook::<usize>(image, found.grid, grid_detour, "folder icons") })
   else {
      return;
   };
   let _ = HOOKED.set(Hooked {
      original,
      layer: found.layer,
      source,
      folder_id,
      id,
      image: found.layout.image,
      gap: found.layout.fields - SOURCE_BYTES,
   });
   log::info!(
      "folder icons: hooked the folder grid @ {:#x} and its mask @ {mask_new:#x}",
      found.grid
   );
}

/// False when the grid is not hooked.
pub fn set(id: u64, folder: u64, url: &str) -> bool {
   let Some(key) = HOOKED.get().and_then(|hooked| hooked.key(folder)) else {
      return false;
   };
   let mut icons = ICONS.write().unwrap_or_else(PoisonError::into_inner);
   icons.retain(|&(held, ..)| held != id);
   icons.push((id, key, url.into()));
   ANY.store(true, Ordering::Release);
   drop(icons);
   server_list::invalidate();
   true
}

pub fn remove(id: u64) {
   let mut icons = ICONS.write().unwrap_or_else(PoisonError::into_inner);
   let before = icons.len();
   icons.retain(|&(held, ..)| held != id);
   if icons.len() != before {
      ANY.store(!icons.is_empty(), Ordering::Release);
      drop(icons);
      server_list::invalidate();
   }
}

impl Hooked {
   /// The key in folder `folder`'s `ElementId`.
   fn key(&self, folder: u64) -> Option<u64> {
      // SAFETY: `folder_id` builds an `ElementId` named by `FOLDER`, a static,
      // into a slot larger than any `ElementId`.
      let id = unsafe { (self.folder_id)(FOLDER.as_ptr(), FOLDER.len(), folder) };
      let at = &self.id;
      if *id.0.get(at.tag_at)? != at.tag {
         return None;
      }
      let key = id.0.get(at.key_at..at.key_at + 8)?;
      Some(u64::from_ne_bytes(key.try_into().ok()?))
   }

   fn picked(&self, id: *const u8, slide: f32) -> Option<(Arc<str>, Layer)> {
      let at = &self.id;
      // SAFETY: Discord hands the folder's live `ElementId`, inside which the
      // located tag and key sit.
      if unsafe { id.add(at.tag_at).read() } != at.tag {
         return None;
      }
      // SAFETY: as above, the tag naming the variant with the key.
      let key = unsafe { id.add(at.key_at).cast::<u64>().read_unaligned() };
      let url = ICONS
         .read()
         .unwrap_or_else(PoisonError::into_inner)
         .iter()
         .rev()
         .find(|&&(_, held, _)| held == key)
         .map(|(.., url)| Arc::clone(url))?;
      Some((url, layer(self.image, self.gap, slide)))
   }
}

/// Discord leaves the `gap` bytes before the fields zero.
fn layer(image: u16, gap: usize, slide: f32) -> Layer {
   #[expect(
      clippy::cast_possible_truncation,
      clippy::cast_sign_loss,
      reason = "saturates at 0 and u16::MAX like the grid's own rounding"
   )]
   let slide = slide.round() as u16;
   let mut layer = Layer {
      source: Source([0; SOURCE_BYTES]),
      fields: [0; LAYER_BYTES - SOURCE_BYTES],
   };
   // Kind, four corner radii, x and y, width and height.
   let fields: [u16; FIELDS] = [image, 0, 0, 0, 0, 0, slide, TILE, TILE];
   let after = layer.fields.get_mut(gap..).unwrap_or_default();
   for (into, field) in after.as_chunks_mut().0.iter_mut().zip(fields) {
      *into = field.to_ne_bytes();
   }
   layer
}

/// Calls Discord's grid once either way, since nothing located could drop a
/// second element.
unsafe extern "C" fn grid(
   id: *const u8,
   color: *const u8,
   guilds: *const usize,
   count: usize,
   badge: *const u8,
   slide: f32,
   a5: usize,
   a6: usize,
   cx: *mut c_void,
) -> RawAnyElement {
   // The jump is written just before `HOOKED` is set, all before Discord
   // runs.
   let hooked = HOOKED.wait();
   // SAFETY: `install` hooked this detour for a grid without the name.
   let original = unsafe { std::mem::transmute::<usize, GridFn>(hooked.original) };
   draw(hooked, id, slide, count, |count| {
      // SAFETY: the trampoline runs the grid with Discord's own arguments,
      // the server count aside.
      unsafe { original(id, color, guilds, count, badge, slide, a5, a6, cx) }
   })
}

/// [`grid`] for grids taking the badge's element id.
unsafe extern "C" fn grid_named(
   id: *const u8,
   color: *const u8,
   guilds: *const usize,
   count: usize,
   badge: *const u8,
   slide: f32,
   a5: usize,
   a6: usize,
   name: *const u8,
   name_len: usize,
   cx: *mut c_void,
) -> RawAnyElement {
   let hooked = HOOKED.wait();
   // SAFETY: `install` hooked this detour for a grid taking the name.
   let original = unsafe { std::mem::transmute::<usize, NamedGridFn>(hooked.original) };
   draw(hooked, id, slide, count, |count| {
      // SAFETY: as in `grid`.
      unsafe {
         original(
            id, color, guilds, count, badge, slide, a5, a6, name, name_len, cx,
         )
      }
   })
}

/// Starts a mask as Discord does, with the picture on it when a folder's grid
/// left one for this thread.
unsafe extern "C" fn mask<const N: usize>(id: *const u8, a1: usize, a2: usize) -> Mask<N> {
   // SAFETY: `install` hooked the instantiation for the located mask size,
   // and set its trampoline before Discord runs.
   let new = unsafe { std::mem::transmute::<usize, MaskFn<N>>(*MASK_NEW.wait()) };
   // SAFETY: the trampoline runs the constructor with Discord's own arguments.
   let started = unsafe { new(id, a1, a2) };
   match PENDING.try_with(Cell::take) {
      // Only a grid detour leaves one, which waited for `HOOKED`.
      Ok(Some((url, layer))) => pushed(HOOKED.wait(), started, &url, layer),
      _ => started,
   }
}

/// Draws the folder through `original` with its servers, or with none and its
/// picture left for [`mask`].
fn draw(
   hooked: &Hooked,
   id: *const u8,
   slide: f32,
   count: usize,
   original: impl Fn(usize) -> RawAnyElement,
) -> RawAnyElement {
   // An empty folder keeps Discord's own tile.
   let picked = if count > 0 && ANY.load(Ordering::Acquire) && !id.is_null() {
      panic::catch_unwind(AssertUnwindSafe(|| hooked.picked(id, slide)))
         .ok()
         .flatten()
   } else {
      None
   };
   if picked.is_none() {
      return original(count);
   }
   PENDING.set(picked);
   let tile = original(0);
   // A grid that started no mask must not leave its picture to the next mask
   // of this thread.
   PENDING.set(None);
   tile
}

/// `mask` with the picture at `url` pushed on it as `layer`.
fn pushed<const N: usize>(
   hooked: &Hooked,
   mut mask: Mask<N>,
   url: &str,
   mut layer: Layer,
) -> Mask<N> {
   // SAFETY: `install` hooked the `mask` for the located mask size.
   let push = unsafe { std::mem::transmute::<usize, LayerFn<N>>(hooked.layer) };
   // SAFETY: `url` is live UTF-8 for the call, and the source copies it.
   layer.source = unsafe { (hooked.source)(url.as_ptr(), url.len()) };
   // SAFETY: the constructor filled `mask`, `layer` holds a source and the
   // fields the push reads at their located offsets, and the push moves both
   // out of these buffers, which are not touched again.
   unsafe { push(&raw mut mask, &raw mut layer) }
}

#[cfg(all(test, target_arch = "x86_64"))]
mod tests {
   use std::{
      cell::RefCell,
      ptr,
   };

   use super::*;

   const N: usize = MASK_SIZES[0];
   const PICTURE: u8 = 0xAB;

   thread_local! {
      /// Masks started and pushed, in order.
      static EVENTS: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
      /// How many masks the stand-in grid starts.
      static STARTS: Cell<usize> = const { Cell::new(1) };
   }

   unsafe extern "C" fn fake_new(_id: *const u8, a1: usize, a2: usize) -> Mask<N> {
      EVENTS.with_borrow_mut(|events| events.push("new"));
      assert_eq!((a1, a2), (11, 12));
      Mask([0; N])
   }

   /// Marks the mask where [`fake_grid`] reads whether it has a picture.
   unsafe extern "C" fn fake_push(mask: *mut Mask<N>, layer: *mut Layer) -> Mask<N> {
      EVENTS.with_borrow_mut(|events| events.push("push"));
      // SAFETY: `pushed` hands over its own buffers, live for the call.
      let (mut out, layer) = unsafe { (Mask((*mask).0), &*layer) };
      assert_eq!(layer.source.0[0], PICTURE);
      out.0[0] = PICTURE;
      out
   }

   unsafe extern "C" fn fake_source(url: *const u8, len: usize) -> Source {
      // SAFETY: `pushed` hands over a live `&str`.
      let url = unsafe { std::slice::from_raw_parts(url, len) };
      assert!(url.starts_with(b"https://"));
      Source([PICTURE; SOURCE_BYTES])
   }

   unsafe extern "C" fn fake_folder_id(_name: *const u8, _len: usize, folder: u64) -> Id {
      let mut id = Id([0; ID_BYTES]);
      id.0[0] = 7;
      id.0[8..16].copy_from_slice(&folder.to_ne_bytes());
      id
   }

   /// An element as wide as Discord's, holding the server count and whether
   /// the mask it was made from has the picture.
   fn element(count: usize, mask: u8) -> RawAnyElement {
      let words = [count, usize::from(mask), 0, 0];
      // SAFETY: both are 32 plain bytes.
      unsafe { std::mem::transmute::<[usize; 4], RawAnyElement>(words) }
   }

   /// Starts its mask through the hooked constructor and returns the tile as
   /// an element, like Discord's grid.
   unsafe extern "C" fn fake_grid(
      id: *const u8,
      _color: *const u8,
      _guilds: *const usize,
      count: usize,
      _badge: *const u8,
      _slide: f32,
      a5: usize,
      a6: usize,
      _cx: *mut c_void,
   ) -> RawAnyElement {
      let mut first = 0;
      for nth in 0..STARTS.get() {
         // SAFETY: the stand-in constructor reads no memory.
         let started = unsafe { mask::<N>(id, a5, a6) };
         if nth == 0 {
            first = started.0[0];
         }
      }
      element(count, first)
   }

   /// [`GridFn`] with its return slot spelled out, which the x86-64 ABIs take
   /// as the first argument.
   type SlotGridFn = unsafe extern "C" fn(
      *mut usize,
      *const u8,
      *const u8,
      *const usize,
      usize,
      *const u8,
      f32,
      usize,
      usize,
      *mut c_void,
   ) -> *mut usize;

   /// Draws folder `folder` through the detours into a slot of exactly one
   /// element, as Discord does, and returns the count and mask byte its tile
   /// was made from.
   fn tile(folder: u64, count: usize) -> (usize, usize) {
      const CANARY: usize = 0x5A5A_5A5A_5A5A_5A5A;
      const WORDS: usize = phoenix_sigs::layout::ANY_ELEMENT / 8;
      let _ = MASK_NEW.set(fake_new as *const () as usize);
      let _ = HOOKED.set(Hooked {
         original:  fake_grid as *const () as usize,
         layer:     fake_push as *const () as usize,
         source:    fake_source,
         folder_id: fake_folder_id,
         id:        IdLayout {
            tag_at: 0,
            tag:    7,
            key_at: 8,
         },
         image:     1,
         gap:       0,
      });
      // SAFETY: the stand-in reads no memory.
      let id = unsafe { fake_folder_id(ptr::null(), 0, folder) };
      // Past the element there is room for a whole mask, so a detour writing
      // one fails the assertion rather than the test's own stack.
      let mut slot = [CANARY; WORDS + N / 8];
      // SAFETY: an x86-64 detour takes its return slot first.
      let draw = unsafe { std::mem::transmute::<GridFn, SlotGridFn>(grid) };
      // SAFETY: the slot has room for the element, and the stand-ins read
      // only the id.
      unsafe {
         draw(
            slot.as_mut_ptr(),
            id.0.as_ptr(),
            ptr::null(),
            ptr::null(),
            count,
            ptr::null(),
            0.0,
            11,
            12,
            ptr::null_mut(),
         )
      };
      assert!(
         slot[WORDS..].iter().all(|&word| word == CANARY),
         "wrote past the element's slot"
      );
      (slot[0], slot[1])
   }

   fn picture(folder: u64) {
      ICONS
         .write()
         .unwrap_or_else(PoisonError::into_inner)
         .push((folder, folder, "https://example.com/x.png".into()));
      ANY.store(true, Ordering::Release);
   }

   #[test]
   fn a_picture_goes_on_the_mask_the_grid_starts() {
      picture(1);
      assert_eq!(tile(1, 3), (0, usize::from(PICTURE)));
      assert_eq!(EVENTS.take(), ["new", "push"]);
   }

   #[test]
   fn other_folders_keep_their_servers() {
      picture(2);
      assert_eq!(tile(3, 3), (3, 0));
      assert_eq!(EVENTS.take(), ["new"]);
   }

   #[test]
   fn an_empty_folder_gets_no_picture() {
      picture(4);
      assert_eq!(tile(4, 0), (0, 0));
      assert_eq!(EVENTS.take(), ["new"]);
   }

   #[test]
   fn only_the_first_mask_of_a_grid_gets_the_picture() {
      picture(5);
      STARTS.set(2);
      assert_eq!(tile(5, 3), (0, usize::from(PICTURE)));
      assert_eq!(EVENTS.take(), ["new", "push", "new"]);
   }

   #[test]
   fn a_grid_that_starts_no_mask_leaves_no_picture_behind() {
      picture(6);
      STARTS.set(0);
      assert_eq!(tile(6, 3), (0, 0));
      STARTS.set(1);
      assert_eq!(tile(7, 3), (3, 0));
      assert_eq!(EVENTS.take(), ["new"]);
   }
}
