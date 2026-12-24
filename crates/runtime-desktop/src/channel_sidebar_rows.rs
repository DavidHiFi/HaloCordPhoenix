//! Read-only plugin rows measured by the Windows channel list.

use std::{
   cell::Cell,
   collections::{
      BTreeMap,
      BTreeSet,
   },
   ffi::c_void,
   sync::{
      Arc, Mutex, OnceLock, PoisonError,
      atomic::{AtomicBool, Ordering},
   },
};

use phoenix_hook::image::Image;
use phoenix_sigs::locate::channel;
use rquickjs::{Array, Ctx, Exception, Function, Object, Value};

use crate::gpui::{self, Icon, Piece, RawAnyElement, RawDiv};

type Render = unsafe extern "C" fn(
   *mut RawDiv,
   *mut c_void,
   *mut c_void,
   *mut c_void,
) -> *mut RawDiv;
type Convert = unsafe extern "C" fn(*mut RawAnyElement, *mut RawDiv) -> *mut RawAnyElement;
/// The `mana_list` inner layout callback: `(out, ctx, theme, items,
/// items_end, channels, channels_end, index) -> out`.
type Layout = unsafe extern "C" fn(
   *mut LayoutOut,
   *mut c_void,
   *mut c_void,
   *const u8,
   usize,
   *const u8,
   usize,
   usize,
) -> *mut LayoutOut;

/// What the layout callback returns an item's offset and height in.
#[repr(C)]
struct LayoutOut {
   _index:  u64,
   _offset: f64,
   height:  f64,
   _scale:  f64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Kind { Text, Voice, Stage, Announcement, Forum, Media, Category }

impl Kind {
   const COUNT: usize = 7;

   const fn from_channel_type(ty: u16) -> Self {
      match ty {
         2 => Self::Voice,
         5 => Self::Announcement,
         13 => Self::Stage,
         15 => Self::Forum,
         16 => Self::Media,
         _ => Self::Text,
      }
   }

   const fn fallback(self) -> Self {
      match self {
         Self::Stage => Self::Voice,
         _ => Self::Text,
      }
   }

   const fn icon(self) -> Option<&'static str> {
      Some(match self {
         Self::Text => "icons/Text.svg",
         Self::Voice => "icons/VoiceNormal.svg",
         Self::Stage => "icons/Stage.svg",
         Self::Announcement => "icons/Announcements.svg",
         Self::Forum => "icons/Forum.svg",
         Self::Media => "icons/Images.svg",
         Self::Category => return None,
      })
   }
}

/// The most rows one rendered anchor may carry after every plugin's rows merge.
const MAX_ROWS: usize = 512;

/// How many call members one anchor may draw under its row.
const MAX_PEOPLE: usize = 64;

/// One injected row: the kind it stands for, plus the call members the masked
/// channel it replaces had, drawn under it like the call's own members.
#[derive(Clone, Debug, Eq, PartialEq)]
struct Row {
   kind:   Kind,
   people: Vec<Person>,
}

/// One call member row, with the avatar the plugin resolved from the cache.
#[derive(Clone, Debug, Eq, PartialEq)]
struct Person {
   user:   u64,
   name:   String,
   avatar: Option<String>,
}

#[derive(Clone, Default, Eq, PartialEq)]
struct Rows {
   before: Vec<Row>,
   after: Vec<Row>,
   fallback: Vec<u64>,
}

impl Rows {
   const fn len(&self) -> usize {
      self.before.len() + self.after.len()
   }

   const fn is_empty(&self) -> bool {
      self.before.is_empty() && self.after.is_empty()
   }

   /// Drops rows past [`MAX_ROWS`], keeping `before` ahead of `after`.
   fn cap(&mut self) {
      self.before.truncate(MAX_ROWS);
      self.after.truncate(MAX_ROWS - self.before.len());
   }

   fn height(&self, metrics: Metrics) -> u32 {
      self.before.iter().chain(&self.after).map(|row| row.height(metrics)).sum()
   }
}

impl Row {
   /// One row plus the call members it carries under it, each taking the row's
   /// own measured sample because a person row is the same height class as the
   /// masked channel row it answers for.
   fn height(&self, metrics: Metrics) -> u32 {
      let count = u32::try_from(self.people.len().saturating_add(1)).unwrap_or(u32::MAX);
      metrics.kinds[self.kind as usize].saturating_mul(count)
   }
}

#[derive(Clone, Copy)]
struct Metrics {
   anchor: u32,
   kinds: [u32; Kind::COUNT],
}

type Anchors = BTreeMap<u64, Rows>;

struct MeasuredRows {
   rows: Rows,
   metrics: Metrics,
}

#[derive(Default)]
struct Registry {
   plugins: BTreeMap<String, Anchors>,
   rows: Anchors,
   measured: BTreeMap<u64, Arc<MeasuredRows>>,
   /// The smallest native height seen per kind, in quarter pixels, from the
   /// layout callbacks' own returns.
   samples: [Option<u32>; Kind::COUNT],
}

static REGISTRY: Mutex<Option<Registry>> = Mutex::new(None);
static READY: AtomicBool = AtomicBool::new(false);
static SIZED: AtomicBool = AtomicBool::new(false);

struct Heights {
   located: channel::ChannelListHeights,
   layout:  Layout,
}

static HEIGHTS: OnceLock<Heights> = OnceLock::new();
static BUILDER: OnceLock<Render> = OnceLock::new();
static CONVERTER: OnceLock<Convert> = OnceLock::new();
static ROW_PIECES: OnceLock<[Vec<Piece>; Kind::COUNT]> = OnceLock::new();

thread_local! {
   static BUILDING: Cell<bool> = const { Cell::new(false) };
   static ROW: Cell<u64> = const { Cell::new(0) };
}

pub fn capturing() -> bool {
   BUILDING.get()
}

pub fn record(channel: u64) {
   ROW.set(channel);
}

pub fn install(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>) {
   if !gpui::supports_accessories() {
      log::warn!("channel sidebar rows: this GPUI build has no accessories");
      return;
   }
   if !gpui::supports_push_any() {
      log::warn!("channel sidebar rows: this GPUI build cannot push AnyElement");
      return;
   }
   let Some(into_any) = gpui::div_into_any_addr() else {
      log::warn!("channel sidebar rows: Div::into_any is not located");
      return;
   };
   let heights = match crate::located::get("channel::channel_list_heights", || {
      channel::channel_list_heights(ix)
   }) {
      Ok(heights) => heights,
      Err(err) => {
         log::warn!("channel sidebar rows: {err}");
         return;
      },
   };
   let found = match crate::located::get("channel::channel_row_conversions", || {
      let row = crate::located::get("channel::channel_row", || channel::channel_row(ix))?;
      channel::channel_row_conversions(ix, &row, into_any)
   }) {
      Ok(found) => found,
      Err(err) => {
         log::warn!("channel sidebar rows: {err}");
         return;
      },
   };
   // SAFETY: the locator matched the row builder and the following `Div::into_any` call.
   let _ = BUILDER.set(unsafe { std::mem::transmute::<usize, Render>(found.render) });
   // The function the conversion sites call, which may be an inlined clone
   // of the GPUI locator's `Div::into_any`, not that function itself.
   let _ = CONVERTER.set(unsafe { std::mem::transmute::<usize, Convert>(found.convert) });
   // SAFETY: the locator matched the mana_list layout inner function and its two call sites.
   let _ = HEIGHTS.set(unsafe {
      Heights {
         located: heights,
         layout: std::mem::transmute::<usize, Layout>(heights.layout),
      }
   });
   let mut undo = Vec::new();
   if let Err(err) = install_hooks(image, &found, &heights, &mut undo) {
      for (site, bytes) in undo.into_iter().rev() {
         // SAFETY: these are the bytes this install replaced at `site`.
         if let Err(err) = unsafe { image.write_code(site, &bytes) } {
            log::error!("channel sidebar rows: could not restore {site:#x}: {err}");
         }
      }
      log::warn!("channel sidebar rows: {err}");
      return;
   }
   READY.store(true, Ordering::Release);
   log::info!("channel sidebar rows: installed");
}

fn install_hooks(
   image: &Image<'static>,
   found: &channel::ChannelRowConversions,
   heights: &channel::ChannelListHeights,
   undo: &mut Vec<(usize, Vec<u8>)>,
) -> Result<(), phoenix_hook::Error> {
   for &(render, convert) in &found.sites {
      // SAFETY: installed before Phoenix renders, with the original call signatures.
      patch(image, undo, convert, &[], convert_row as *const () as usize)?;
      patch(image, undo, render, &[], build_row as *const () as usize)?;
   }
   for site in heights.layout_sites {
      // SAFETY: forwards the native layout call's arguments and return storage unchanged.
      patch(image, undo, site, &[], layout_heights as *const () as usize)?;
   }
   Ok(())
}

/// Points one call at `detour`, recording the bytes it held so a later failure
/// can restore every site this install touched.
fn patch(
   image: &Image<'static>,
   undo: &mut Vec<(usize, Vec<u8>)>,
   site: usize,
   prefix: &[u8],
   detour: usize,
) -> Result<(), phoenix_hook::Error> {
   let original = image
      .read(site, 6)
      .or_else(|| image.read(site, 5))
      .map(<[u8]>::to_vec);
   // SAFETY: forwarded from `install`, which runs before Phoenix calls these sites.
   unsafe { image.hook_call(site, prefix, detour)? };
   if let Some(bytes) = original {
      undo.push((site, bytes));
   }
   Ok(())
}

/// The call members one row draws under it, from the row's `participants` array
/// of `{ userId, name }`.
fn people_of<'js>(ctx: &Ctx<'js>, entry: &Object<'js>) -> rquickjs::Result<Vec<Person>> {
   let Some(list) = entry.get::<_, Option<Array<'js>>>("participants")? else {
      return Ok(Vec::new());
   };
   let mut people = Vec::new();
   for item in list.iter::<Object<'js>>() {
      let Ok(person) = item else {
         continue;
      };
      let user = person
         .get::<_, String>("userId")?
         .parse::<u64>()
         .ok()
         .filter(|&id| id >= crate::members::MIN_SNOWFLAKE)
         .ok_or_else(|| Exception::throw_type(ctx, "invalid channel row participant"))?;
      let name = person.get::<_, Option<String>>("name")?.unwrap_or_default();
      people.push(Person {
         user,
         name,
         avatar: None,
      });
      if people.len() == MAX_PEOPLE {
         break;
      }
   }
   Ok(people)
}

fn kind_of(ctx: &Ctx<'_>, kind: &str) -> rquickjs::Result<Kind> {
   match kind {
      "text" => Ok(Kind::Text),
      "voice" => Ok(Kind::Voice),
      "stage" => Ok(Kind::Stage),
      "announcement" => Ok(Kind::Announcement),
      "forum" => Ok(Kind::Forum),
      "media" => Ok(Kind::Media),
      "category" => Ok(Kind::Category),
      _ => Err(Exception::throw_type(ctx, "invalid channel row type")),
   }
}

/// The rows under `key`, accepting both the current `{ kind, participants }`
/// objects and the plain kinds older bundles send.
fn rows_of<'js>(ctx: &Ctx<'js>, entry: &Object<'js>, key: &str) -> rquickjs::Result<Vec<Row>> {
   let Some(list) = entry.get::<_, Option<Array<'js>>>(key)? else {
      return Ok(Vec::new());
   };
   let mut rows = Vec::new();
   for item in list.iter::<Value<'js>>() {
      let item = item?;
      let (kind, people) = if let Some(kind) = item.as_string() {
         (kind_of(ctx, &kind.to_string()?)?, Vec::new())
      } else if let Some(row) = item.into_object() {
         let kind = kind_of(ctx, &row.get::<_, String>("kind")?)?;
         (kind, people_of(ctx, &row)?)
      } else {
         return Err(Exception::throw_type(ctx, "invalid channel row"));
      };
      rows.push(Row { kind, people });
   }
   Ok(rows)
}

pub fn install_api<'js>(ctx: &Ctx<'js>, ui: &Object<'js>, owner: &str) -> rquickjs::Result<()> {
   let ready = READY.load(Ordering::Acquire);
   let owner = owner.to_owned();
   ui.set("setChannelSidebarRows", Function::new(ctx.clone(), move |ctx: Ctx<'js>, input: Vec<Object<'js>>| {
      if !ready {
         return Ok(());
      }
      let mut anchors = Anchors::new();
      if input.len() > 32_768 {
         return Err(Exception::throw_type(&ctx, "too many channel row anchors"));
      }
      for entry in input {
         let id = entry.get::<_, String>("channelId")?.parse::<u64>()
            .ok().filter(|&id| id >= crate::members::MIN_SNOWFLAKE)
            .ok_or_else(|| Exception::throw_type(&ctx, "invalid channel row anchor"))?;
         let fallback = entry.get::<_, Option<Vec<String>>>("fallbackChannelIds")?
            .unwrap_or_default().into_iter().take(16)
            .filter_map(|value| value.parse::<u64>().ok())
            .filter(|&candidate| candidate >= crate::members::MIN_SNOWFLAKE && candidate != id)
            .collect();
         let mut before = rows_of(&ctx, &entry, "before")?;
         let mut after = rows_of(&ctx, &entry, "after")?;
         // Older bundles send one flat participant list for the first masked
         // voice row, so keep that shape working.
         let mut people = people_of(&ctx, &entry)?;
         for rows in [&mut before, &mut after] {
            for row in rows.iter_mut() {
               if people.is_empty() {
                  break;
               }
               if row.people.is_empty() && matches!(row.kind, Kind::Voice | Kind::Stage) {
                  row.people = std::mem::take(&mut people);
               }
            }
         }
         let rows = Rows { before, after, fallback };
         if rows.len() > MAX_ROWS {
            return Err(Exception::throw_type(
               &ctx,
               &format!("channel {id} has {} rows, more than {MAX_ROWS}", rows.len()),
            ));
         }
         if !rows.is_empty() {
            anchors.insert(id, rows);
         }
      }
      // A promise job of an unloaded plugin can still reach this binding after
      // reading its rows, so re-check the original instance just before publishing.
      if phoenix_runtime::js::granted(&ctx, &owner).is_none() {
         return Ok(());
      }
      replace_rows(&owner, anchors);
      Ok::<(), rquickjs::Error>(())
   })?)
}

/// Replaces `owner`'s rows with the ones a wasm plugin sent.
pub fn publish(owner: &str, anchors: &[phoenix_runtime::SidebarAnchor]) {
   let mut converted = Anchors::new();
   // The JS API refuses more anchors than this; a wasm call has no way to
   // report it, so the rest are ignored.
   for anchor in anchors.iter().take(32_768) {
      if anchor.channel < crate::members::MIN_SNOWFLAKE {
         continue;
      }
      let mut rows = Rows {
         before:   anchor.before.iter().map(row_of).collect(),
         after:    anchor.after.iter().map(row_of).collect(),
         fallback: anchor
            .fallback
            .iter()
            .copied()
            .take(16)
            .filter(|&id| id >= crate::members::MIN_SNOWFLAKE && id != anchor.channel)
            .collect(),
      };
      rows.cap();
      if !rows.is_empty() {
         converted.insert(anchor.channel, rows);
      }
   }
   replace_rows(owner, converted);
}

fn row_of(row: &phoenix_runtime::SidebarRow) -> Row {
   Row {
      kind:   match row.kind {
         phoenix_runtime::SidebarKind::Text => Kind::Text,
         phoenix_runtime::SidebarKind::Voice => Kind::Voice,
         phoenix_runtime::SidebarKind::Stage => Kind::Stage,
         phoenix_runtime::SidebarKind::Announcement => Kind::Announcement,
         phoenix_runtime::SidebarKind::Forum => Kind::Forum,
         phoenix_runtime::SidebarKind::Media => Kind::Media,
         phoenix_runtime::SidebarKind::Category => Kind::Category,
      },
      people: row
         .participants
         .iter()
         .take(MAX_PEOPLE)
         .map(|person| Person {
            user:   person.user,
            name:   person.name.clone(),
            avatar: person.avatar.clone(),
         })
         .collect(),
   }
}

pub fn unload(owner: &str) {
   replace_rows(owner, Anchors::new());
}

fn replace_rows(owner: &str, anchors: Anchors) {
   let mut guard = REGISTRY.lock().unwrap_or_else(PoisonError::into_inner);
   let registry = guard.get_or_insert_with(Registry::default);
   if registry.plugins.get(owner) == Some(&anchors)
      || (anchors.is_empty() && !registry.plugins.contains_key(owner))
   {
      return;
   }
   if anchors.is_empty() {
      registry.plugins.remove(owner);
   } else {
      registry.plugins.insert(owner.to_owned(), anchors);
   }
   let mut merged = Anchors::new();
   for anchors in registry.plugins.values() {
      for (&id, add) in anchors {
         let rows = merged.entry(id).or_default();
         rows.before.extend(add.before.iter().cloned());
         rows.after.extend(add.after.iter().cloned());
         rows.fallback.extend(&add.fallback);
      }
   }
   registry.rows = merged;
   // Keep the rows measured outside the current viewport. A layout pass
   // only covers the items it lays out, so dropping the rest made the rows of
   // every channel that scrolled out vanish until the next collection drew
   // them again. Entries of anchors this owner no longer carries still go.
   let mut keep = BTreeSet::new();
   for (&id, rows) in &registry.rows {
      keep.insert(id);
      keep.extend(rows.fallback.iter().copied());
   }
   registry.measured.retain(|id, _| keep.contains(id));
   if registry.rows.is_empty() {
      registry.measured.clear();
   }
   drop(guard);
   crate::channels::redraw_soon();
}

fn has_measured_rows() -> bool {
   REGISTRY.lock().unwrap_or_else(PoisonError::into_inner).as_ref().is_some_and(|registry| !registry.measured.is_empty())
}

fn measured_rows(id: u64) -> Option<Arc<MeasuredRows>> {
   let guard = REGISTRY.lock().unwrap_or_else(PoisonError::into_inner);
   guard.as_ref()?.measured.get(&id).map(Arc::clone)
}

fn resolve_rows(rows: &Anchors, visible: &BTreeMap<u64, Kind>) -> Anchors {
   let mut resolved = Anchors::new();
   for (&id, rows) in rows {
      let anchor = std::iter::once(id).chain(rows.fallback.iter().copied())
         .find_map(|candidate| visible.get(&candidate).map(|&kind| (candidate, kind)));
      if let Some((anchor, kind)) = anchor {
         let entry = resolved.entry(anchor).or_default();
         entry.before.extend(rows.before.iter().cloned());
         // Native participant rows follow the voice or stage header as separate list items.
         if matches!(kind, Kind::Voice | Kind::Stage) {
            entry.before.extend(rows.after.iter().cloned());
         } else {
            entry.after.extend(rows.after.iter().cloned());
         }
      }
   }
   resolved
}

/// Resolves each plugin's anchors against its own fallback list, then merges
/// them per rendered anchor within [`MAX_ROWS`].
fn resolve_owners(plugins: &BTreeMap<String, Anchors>, visible: &BTreeMap<u64, Kind>) -> Anchors {
   let mut resolved = Anchors::new();
   for anchors in plugins.values() {
      for (id, rows) in resolve_rows(anchors, visible) {
         let entry = resolved.entry(id).or_default();
         entry.before.extend(rows.before.iter().cloned());
         entry.after.extend(rows.after.iter().cloned());
      }
   }
   for rows in resolved.values_mut() {
      rows.cap();
   }
   resolved
}

/// The detour for both wrappers' calls to the layout inner function.
unsafe extern "C" fn layout_heights(
   out: *mut LayoutOut,
   ctx: *mut c_void,
   theme: *mut c_void,
   items: *const u8,
   items_end: usize,
   channels: *const u8,
   channels_end: usize,
   index: usize,
) -> *mut LayoutOut {
   let heights = HEIGHTS.wait();
   // SAFETY: forwards the native layout call's arguments and return storage unchanged.
   let result = unsafe {
      (heights.layout)(out, ctx, theme, items, items_end, channels, channels_end, index)
   };
   if result == out && !out.is_null() && !items.is_null() && !channels.is_null() && out.is_aligned() {
      // SAFETY: the callback has initialized the output, and its item and channel
      // slices are live until the native caller applies them.
      unsafe { inflate_layout(&heights.located, &mut *out, items, items_end, channels, channels_end, index) };
   }
   result
}

#[expect(
   clippy::significant_drop_tightening,
   reason = "the registry stays borrowed for the whole inflate"
)]
unsafe fn inflate_layout(
   found: &channel::ChannelListHeights,
   out: &mut LayoutOut,
   items: *const u8,
   items_end: usize,
   channels: *const u8,
   channels_end: usize,
   index: usize,
) {
   let mut guard = REGISTRY.lock().unwrap_or_else(PoisonError::into_inner);
   let Some(registry) = guard.as_mut().filter(|registry| !registry.rows.is_empty()) else {
      return;
   };
   if index >= items_end || items_end > 65_536 {
      return;
   }
   let Some(offset) = index.checked_mul(24) else {
      return;
   };
   // SAFETY: the checked index fits inside the native item slice, which the
   // callback bounds-checked against `items_end` before returning.
   let item = unsafe { items.add(offset) };
   let (channel, kind) = if unsafe { item.read() } == found.category_tag {
      (None, Kind::Category)
   } else if let Some((id, kind)) = unsafe { item_channel(found, channels, channels_end, item) } {
      (Some(id), kind)
   } else {
      return;
   };
   let quarters = quarters_of(out.height);
   if let Some(quarters) = quarters {
      let sample = &mut registry.samples[kind as usize];
      // An item with padding or attachments must not size every placeholder of its kind.
      *sample = Some(sample.map_or(quarters, |old: u32| old.min(quarters)));
   }
   let Some(id) = channel else {
      return;
   };
   let visible = BTreeMap::from([(id, kind)]);
   let resolved = resolve_owners(&registry.plugins, &visible);
   if let (Some(rows), Some(anchor)) = (resolved.get(&id), quarters) {
      let metrics = metrics_for(anchor, registry.samples);
      out.height += f64::from(rows.height(metrics)) / 4.0;
      registry.measured.insert(id, Arc::new(MeasuredRows { rows: rows.clone(), metrics }));
      if !SIZED.swap(true, Ordering::Relaxed) {
         log::info!("channel sidebar rows: sized rows during native list layout");
      }
   } else {
      registry.measured.remove(&id);
   }
}

/// The metrics for one inflated item: its own native height as the anchor,
/// and each kind's sampled height, falling back as before.
fn metrics_for(anchor: u32, samples: [Option<u32>; Kind::COUNT]) -> Metrics {
   Metrics {
      anchor,
      kinds: sidebar_kinds().map(|kind| samples[kind as usize]
         .or_else(|| samples[kind.fallback() as usize])
         .unwrap_or(anchor)),
   }
}

/// A native layout height in quarter pixels, when it is a plausible row
/// height: 1 to 512 quarters, as the height-vector entries were accepted.
#[expect(
   clippy::cast_possible_truncation,
   clippy::cast_sign_loss,
   reason = "the rounded height is range-checked to 1..=512 quarters first"
)]
fn quarters_of(height: f64) -> Option<u32> {
   let quarters = (height * 4.0).round();
   (1.0..=512.0).contains(&quarters).then_some(quarters as u32)
}

const unsafe fn item_channel(
   found: &channel::ChannelListHeights,
   channels: *const u8,
   count: usize,
   item: *const u8,
) -> Option<(u64, Kind)> {
   if item.is_null() || channels.is_null() || count > 65_536 {
      return None;
   }
   // SAFETY: both callers have live model records and item references. The locator
   // verified the lookup and the offsets of the channel id and type.
   unsafe {
      if !matches!(item.read(), 5 | 6) {
         return None;
      }
      let index = item.add(8).cast::<usize>().read_unaligned();
      if index >= count {
         return None;
      }
      let record = channels.add(index * 216);
      let id = record.add(found.channel_id).cast::<u64>().read_unaligned();
      let ty = record.add(found.channel_type).cast::<u16>().read_unaligned();
      Some((id, Kind::from_channel_type(ty)))
   }
}

unsafe extern "C" fn build_row(
   out: *mut RawDiv,
   inputs: *mut c_void,
   window: *mut c_void,
   context: *mut c_void,
) -> *mut RawDiv {
   ROW.set(0);
   let prev = BUILDING.replace(has_measured_rows());
   // SAFETY: passes the original row builder's four arguments unchanged.
   let built = unsafe { BUILDER.wait()(out, inputs, window, context) };
   BUILDING.set(prev);
   built
}

#[expect(
   clippy::cast_precision_loss,
   reason = "row heights stay far below f32's exact integer range"
)]
unsafe extern "C" fn convert_row(out: *mut RawAnyElement, div: *mut RawDiv) -> *mut RawAnyElement {
   // SAFETY: passes the conversion's arguments unchanged, with the original return slot.
   let element = unsafe { CONVERTER.wait()(out, div) };
   let channel = ROW.replace(0);
   if channel != 0 && !element.is_null()
      && let Some(entry) = measured_rows(channel)
   {
      let rows = &entry.rows;
      let metrics = entry.metrics;
      let pieces = ROW_PIECES.get_or_init(|| sidebar_kinds().map(channel_pieces));
      let mut rendered: Vec<gpui::RowRender> = Vec::new();
      let mut before = 0;
      for row in &rows.before {
         rendered.push(gpui::RowRender {
            pieces: pieces[row.kind as usize].clone(),
            avatar: None,
            user: None,
            category: row.kind == Kind::Category,
            height: row_height(row, metrics),
         });
         before += 1;
         for person in &row.people {
            rendered.push(gpui::RowRender {
               pieces: person_pieces(person),
               avatar: person.avatar.clone(),
               user: Some(person.user),
               category: false,
               height: row_height(row, metrics),
            });
         }
         before += row.people.len();
      }
      for row in &rows.after {
         rendered.push(gpui::RowRender {
            pieces: pieces[row.kind as usize].clone(),
            avatar: None,
            user: None,
            category: row.kind == Kind::Category,
            height: row_height(row, metrics),
         });
         for person in &row.people {
            rendered.push(gpui::RowRender {
               pieces: person_pieces(person),
               avatar: person.avatar.clone(),
               user: Some(person.user),
               category: false,
               height: row_height(row, metrics),
            });
         }
      }
      // SAFETY: `element` is the live element this conversion just produced
      // for GPUI, and this detour exclusively owns its return slot.
      unsafe {
         gpui::wrap_with_channel_rows(
            element,
            channel,
            &rendered,
            before,
            metrics.anchor as f32 / 4.0,
         );
      }
   }
   element
}

const fn sidebar_kinds() -> [Kind; Kind::COUNT] {
   [Kind::Text, Kind::Voice, Kind::Stage, Kind::Announcement, Kind::Forum, Kind::Media, Kind::Category]
}

#[expect(
   clippy::cast_precision_loss,
   reason = "row heights stay far below f32's exact integer range"
)]
fn row_height(row: &Row, metrics: Metrics) -> f32 {
   let height = metrics.kinds[row.kind as usize] as f32 / 4.0;
   if row.kind == Kind::Category {
      height
   } else {
      (height - 2.0).max(1.0)
   }
}

fn channel_pieces(kind: Kind) -> Vec<Piece> {
   let mut pieces = Vec::with_capacity(2);
   if let Some(path) = kind.icon() {
      pieces.push(Piece {
         text: String::new(), color: None,
         icons: vec![Icon {
            frames: [path].into(),
            frame_ms: 1,
            color: None,
            uri: None,
            radius: 0,
            press: None,
         }],
         owner: None,
      });
   }
   pieces.push(Piece { text: "No Access".to_owned(), color: None, icons: Vec::new(), owner: None });
   pieces
}

fn person_pieces(person: &Person) -> Vec<Piece> {
   // Native voice member names use the live `channels-default` token, like
   // channel names, not `text-default`.
   let color = Some(crate::mana_theme::color_to_argb(
      crate::mana_theme::sunbird_palette().channel_text,
   ));
   let mut pieces = Vec::with_capacity(2);
   // The avatar is drawn from `RowRender.avatar`; the generic icon only stands
   // in for a member whose profile has not resolved yet.
   if person.avatar.is_none()
      && let Some(icon) = user_icon()
   {
      pieces.push(Piece { text: String::new(), color, icons: vec![icon], owner: None });
   }
   pieces.push(Piece {
      text: person.name.clone(),
      color,
      icons: Vec::new(),
      owner: None,
   });
   pieces
}

fn user_icon() -> Option<Icon> {
   static USER: OnceLock<Option<Icon>> = OnceLock::new();
   USER.get_or_init(|| {
      crate::icons::register(USER_ICON_SVG).map(|path| Icon {
         frames: [path].into(),
         frame_ms: 1,
         color: None,
         uri: None,
         radius: 0,
         press: None,
      })
   }).clone()
}

const USER_ICON_SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\"><path fill=\"currentColor\" d=\"M12 12c2.76 0 5-2.24 5-5s-2.24-5-5-5-5 2.24-5 5 2.24 5 5 5zm0 2c-3.34 0-10 1.67-10 5v3h20v-3c0-3.33-6.66-5-10-5z\"/></svg>";

#[cfg(test)]
mod tests {
   use std::collections::BTreeMap;

   use super::{
      Anchors,
      Kind,
      MAX_ROWS,
      Person,
      Row,
      Rows,
      metrics_for,
      quarters_of,
      resolve_owners,
      resolve_rows,
   };

   /// A call member with no resolved avatar, for the row-shape tests.
   fn person(user: u64, name: &str) -> Person {
      Person { user, name: name.to_owned(), avatar: None }
   }

   #[test]
   fn preserves_native_voice_groups_at_primary_and_fallback_anchors() {
      let rows = Anchors::from([(1, Rows {
         before: vec![Row { kind: Kind::Category, people: Vec::new() }],
         after: vec![Row { kind: Kind::Forum, people: Vec::new() }],
         fallback: vec![2],
      })]);
      for (anchor, kind) in [(1, Kind::Voice), (2, Kind::Stage)] {
         let resolved = resolve_rows(&rows, &BTreeMap::from([(anchor, kind)]));
         assert_eq!(
            resolved[&anchor].before.iter().map(|row| row.kind).collect::<Vec<_>>(),
            [Kind::Category, Kind::Forum]
         );
         assert_eq!(resolved[&anchor].after, Vec::new());
      }
      let resolved = resolve_rows(&rows, &BTreeMap::from([(1, Kind::Text), (2, Kind::Voice)]));
      assert_eq!(
         resolved[&1].before.iter().map(|row| row.kind).collect::<Vec<_>>(),
         [Kind::Category]
      );
      assert_eq!(
         resolved[&1].after.iter().map(|row| row.kind).collect::<Vec<_>>(),
         [Kind::Forum]
      );
   }

   #[test]
   fn inflates_native_layout_height_with_the_same_metrics_used_to_render() {
      let rows = Rows {
         before: vec![Row { kind: Kind::Category, people: Vec::new() }],
         after: vec![Row { kind: Kind::Stage, people: Vec::new() }],
         fallback: vec![],
      };
      let mut samples = [None; Kind::COUNT];
      samples[Kind::Category as usize] = Some(160);
      samples[Kind::Voice as usize] = Some(132);
      let metrics = metrics_for(128, samples);
      assert_eq!(metrics.anchor, 128);
      // The Stage row falls back to the Voice sample.
      assert_eq!(128 + rows.height(metrics), 420);
      assert_eq!(quarters_of(32.0), Some(128));
      assert_eq!(quarters_of(0.0), None);
      assert_eq!(quarters_of(200.0), None);
   }

   #[test]
   fn keeps_each_masked_voice_rows_participants_through_resolution() {
      let rows = Anchors::from([(1, Rows {
         before: vec![Row { kind: Kind::Text, people: vec![person(7, "seven")] }],
         after: vec![
            Row { kind: Kind::Voice, people: vec![person(8, "eight"), person(9, "nine")] },
            Row { kind: Kind::Voice, people: vec![person(10, "ten")] },
         ],
         fallback: vec![],
      })]);
      let resolved = resolve_rows(&rows, &BTreeMap::from([(1, Kind::Voice)]));
      let entry = &resolved[&1];
      assert_eq!(
         entry.before.iter().map(|row| row.kind).collect::<Vec<_>>(),
         [Kind::Text, Kind::Voice, Kind::Voice]
      );
      assert_eq!(entry.before[1].people, vec![person(8, "eight"), person(9, "nine")]);
      assert_eq!(entry.before[2].people, vec![person(10, "ten")]);
      assert_eq!(entry.after, Vec::new());
   }

   #[test]
   fn counts_participant_rows_in_the_inflated_height() {
      let rows = Rows {
         before: vec![Row {
            kind: Kind::Voice,
            people: vec![person(1, ""), person(2, "")],
         }],
         after: vec![],
         fallback: vec![],
      };
      let mut samples = [None; Kind::COUNT];
      samples[Kind::Voice as usize] = Some(132);
      let metrics = metrics_for(128, samples);
      assert_eq!(128 + rows.height(metrics), 128 + 132 * 3);
   }

   #[test]
   fn resolves_each_plugin_against_its_own_fallback() {
      let plugins = BTreeMap::from([
         ("a".to_owned(), Anchors::from([(7, Rows {
            before: vec![Row { kind: Kind::Text, people: Vec::new() }],
            after: vec![],
            fallback: vec![1],
         })])),
         ("b".to_owned(), Anchors::from([(7, Rows {
            before: vec![Row { kind: Kind::Forum, people: Vec::new() }],
            after: vec![],
            fallback: vec![2],
         })])),
      ]);
      let visible = BTreeMap::from([(1, Kind::Voice), (2, Kind::Stage)]);
      let resolved = resolve_owners(&plugins, &visible);
      assert_eq!(
         resolved[&1].before.iter().map(|row| row.kind).collect::<Vec<_>>(),
         [Kind::Text]
      );
      assert_eq!(
         resolved[&2].before.iter().map(|row| row.kind).collect::<Vec<_>>(),
         [Kind::Forum]
      );
      assert!(!resolved.contains_key(&7));
   }

   #[test]
   fn caps_the_rows_merged_at_one_anchor() {
      let mut rows = Rows {
         before: vec![Row { kind: Kind::Text, people: Vec::new() }; MAX_ROWS],
         after: vec![Row { kind: Kind::Voice, people: Vec::new() }; MAX_ROWS],
         fallback: vec![],
      };
      rows.cap();
      assert_eq!(rows.len(), MAX_ROWS);
      assert_eq!(rows.before.len(), MAX_ROWS);
      assert_eq!(rows.after, Vec::new());
   }
}
