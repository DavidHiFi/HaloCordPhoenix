//! Shows the pictures of one message under each other for the `no-mosaic`
//! tweak ([`phoenix_sigs::locate::mosaic`], a hook point Equicord 2 found).
//!
//! While on, a message with several pictures gets one row per picture, each at
//! its own shape. Off, or with one picture, Discord's layout answers.
//!
//! Discord frees the rows, so they come from its allocator.

use std::sync::{
   OnceLock,
   atomic::{
      AtomicBool,
      Ordering,
   },
};

use phoenix_hook::image::Image;
use phoenix_sigs::locate::mosaic;

/// The tallest a picture is drawn, as for a picture on its own on the web.
const MOST_HEIGHT: f32 = 350.0;
/// The narrowest a very tall picture is drawn.
const LEAST_WIDTH: f32 = 160.0;

/// A `Vec` of Discord's, as this build lays it out.
#[repr(C)]
struct HostVec<T> {
   cap: usize,
   ptr: *mut T,
   len: usize,
}

#[repr(C)]
struct Column {
   /// The pictures stacked in this column, by index.
   pictures: HostVec<usize>,
   width:    f32,
}

#[repr(C)]
struct Row {
   columns: HostVec<Column>,
   height:  f32,
   kind:    u8,
}

const _: () = assert!(size_of::<Column>() == 32 && size_of::<Row>() == 32);

/// `(out, ratios, count, max_width)`, returning `out`.
type LayoutFn =
   unsafe extern "C" fn(*mut HostVec<Row>, *const f32, usize, f32) -> *mut HostVec<Row>;

static LAYOUT: OnceLock<LayoutFn> = OnceLock::new();
static ON: AtomicBool = AtomicBool::new(false);
/// Whether Discord's own rows have the shape written here, tried once.
static SHAPE: OnceLock<bool> = OnceLock::new();

pub fn install(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>) {
   let found = match crate::located::get("mosaic::mosaic", || mosaic::mosaic(ix)) {
      Ok(found) => found,
      Err(err) => {
         log::warn!("picture mosaic: {err}");
         return;
      },
   };
   // SAFETY: runs before Discord's threads, and the detour has the layout's
   // ABI.
   let layout = unsafe {
      crate::hook::<LayoutFn>(image, found, detour as *const () as usize, "picture mosaic")
   };
   if let Some(layout) = layout {
      let _ = LAYOUT.set(layout);
      log::info!("picture mosaic: hooked @ {found:#x}");
   }
}

pub fn ready() -> bool {
   LAYOUT.get().is_some()
}

pub fn enable(on: bool) {
   ON.store(on, Ordering::Release);
}

/// The width and height a picture of `ratio` gets in at most `max_width`.
fn fitted(ratio: f32, max_width: f32) -> (f32, f32) {
   let ratio = if ratio.is_finite() && ratio > 0.0 { ratio } else { 1.0 };
   let width = (ratio * MOST_HEIGHT).max(LEAST_WIDTH).min(max_width);
   (width, (width / ratio).min(MOST_HEIGHT))
}

/// Asks Discord for one picture's row and compares it with [`Row`]. The row is
/// left behind, once per run.
fn same_shape(layout: LayoutFn) -> bool {
   const WIDTH: f32 = 200.0;
   let mut rows = HostVec::<Row> {
      cap: 0,
      ptr: std::ptr::null_mut(),
      len: 0,
   };
   let ratio = 1.0_f32;
   // SAFETY: the original with its own arguments and room for its answer.
   unsafe { layout(&raw mut rows, &raw const ratio, 1, WIDTH) };
   // SAFETY: a `Vec` of one row, checked before each pointer is followed.
   let same = unsafe {
      one(&rows).is_some_and(|row| {
         (row.height - WIDTH).abs() < 1.0
            && one(&row.columns).is_some_and(|column| {
               (column.width - WIDTH).abs() < 1.0
                  && one(&column.pictures).is_some_and(|&picture| picture == 0)
            })
      })
   };
   if !same {
      log::warn!("picture mosaic: this build lays its rows out another way");
   }
   same
}

/// The item of a list that holds exactly one.
///
/// # Safety
///
/// `list.ptr` is valid when the list says it holds one item.
unsafe fn one<T>(list: &HostVec<T>) -> Option<&T> {
   (list.cap == 1 && list.len == 1 && !list.ptr.is_null() && list.ptr.is_aligned())
      // SAFETY: forwarded from the caller.
      .then(|| unsafe { &*list.ptr })
}

/// A list of `items` in Discord's allocator.
fn host_list<T, const N: usize>(items: [T; N]) -> Option<HostVec<T>> {
   let ptr = crate::discord::host_alloc(size_of::<[T; N]>(), align_of::<T>())?.cast::<[T; N]>();
   // SAFETY: just allocated with this size and alignment.
   unsafe { ptr.write(items) };
   Some(HostVec {
      cap: N,
      ptr: ptr.cast(),
      len: N,
   })
}

/// One row per picture.
fn stacked(ratios: &[f32], max_width: f32) -> Option<HostVec<Row>> {
   let size = ratios.len().checked_mul(size_of::<Row>())?;
   let rows = crate::discord::host_alloc(size, align_of::<Row>())?.cast::<Row>();
   for (picture, &ratio) in ratios.iter().enumerate() {
      let (width, height) = fitted(ratio, max_width);
      let pictures = host_list([picture])?;
      let columns = host_list([Column { pictures, width }])?;
      // SAFETY: `rows` has room for one row per ratio.
      unsafe {
         rows.add(picture).write(Row {
            columns,
            height,
            kind: 0,
         });
      }
   }
   Some(HostVec {
      cap: ratios.len(),
      ptr: rows,
      len: ratios.len(),
   })
}

unsafe extern "C" fn detour(
   out: *mut HostVec<Row>,
   ratios: *const f32,
   count: usize,
   max_width: f32,
) -> *mut HostVec<Row> {
   let layout = *LAYOUT.wait();
   if count > 1
      && ON.load(Ordering::Acquire)
      && !ratios.is_null()
      && *SHAPE.get_or_init(|| same_shape(layout))
   {
      // SAFETY: Discord's slice, live for this call.
      let ratios = unsafe { std::slice::from_raw_parts(ratios, count) };
      if let Some(rows) = stacked(ratios, max_width) {
         // SAFETY: `out` is the caller's room for the answer.
         unsafe { out.write(rows) };
         return out;
      }
   }
   // SAFETY: the original with its own arguments.
   unsafe { layout(out, ratios, count, max_width) }
}

#[cfg(test)]
mod tests {
   use super::fitted;

   #[test]
   fn a_wide_picture_fills_the_width() {
      assert_eq!(fitted(2.0, 500.0), (500.0, 250.0));
   }

   #[test]
   fn a_tall_picture_is_as_high_as_one_on_its_own() {
      assert_eq!(fitted(0.5, 500.0), (175.0, 350.0));
   }

   #[test]
   fn a_very_tall_picture_keeps_a_width() {
      assert_eq!(fitted(0.1, 500.0), (160.0, 350.0));
   }

   #[test]
   fn a_picture_of_unknown_shape_is_square() {
      assert_eq!(fitted(f32::NAN, 300.0), (300.0, 300.0));
      assert_eq!(fitted(0.0, 500.0), (350.0, 350.0));
   }
}
