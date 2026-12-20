//! The composer's Nitro gift button, which `phoenix.ui.hide("composer.gift")`
//! leaves out, and `phoenix.ui.addComposerButton`'s buttons, drawn ahead of
//! the chat bar's own through a detour on the bar's render. The same buttons
//! go in the account row too, for `phoenix.ui.addAccountButton`.

use std::sync::{
   Mutex,
   OnceLock,
   PoisonError,
   atomic::{
      AtomicU8,
      Ordering,
   },
};

use phoenix_sigs::locate::{
   CodePatch,
   apply_all,
   composer::composer_gift,
};

mod account_fit;
#[cfg(any(x86_desktop, arm64_desktop))] pub mod input;

static GIFT: OnceLock<CodePatch> = OnceLock::new();
/// Plugins holding the gift button hidden.
static HIDERS: Mutex<usize> = Mutex::new(0);

/// Finds the gift button's branch from [`crate::prepare`], while the locator
/// indexes are built.
pub fn install(ix: &crate::located::LazyIndex<'_>) {
   match crate::located::get("composer::composer_gift", || composer_gift(ix)) {
      Ok(patch) => {
         let _ = GIFT.set(patch);
      },
      Err(err) => log::warn!("composer gift: {err}, the gift button stays"),
   }
}

/// Hides the gift button until the matching `hide_gift(false)`. False when
/// this build's button was not found.
pub fn hide_gift(hide: bool) -> bool {
   let (Some(patch), Some(state)) = (GIFT.get(), phoenix_runtime::state()) else {
      return false;
   };
   let mut hiders = HIDERS.lock().unwrap_or_else(PoisonError::into_inner);
   let next = if hide {
      *hiders + 1
   } else {
      hiders.saturating_sub(1)
   };
   if (*hiders > 0) != (next > 0) {
      // SAFETY: all patch bytes lie in one aligned word, which the locator
      // checked, so a thread at the branch reads the old or the new opcode
      // whole.
      let written = unsafe { apply_all(&state.image, std::slice::from_ref(patch), hide) };
      if let Err(err) = written {
         log::error!("composer gift: {err}");
         return false;
      }
   }
   *hiders = next;
   true
}

/// DM sidebar rows `phoenix.ui.hide` takes by name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
   Nitro,
   Shop,
   Quests,
}

impl Row {
   const ALL: [Self; 3] = [Self::Nitro, Self::Shop, Self::Quests];

   pub fn named(name: &str) -> Option<Self> {
      match name {
         "dm.nitro" => Some(Self::Nitro),
         "dm.shop" => Some(Self::Shop),
         "dm.quests" => Some(Self::Quests),
         _ => None,
      }
   }

   /// The `Div::id`s that draw the row.
   const fn ids(self) -> &'static [&'static [u8]] {
      match self {
         Self::Nitro => &[b"dm-nitro-row"],
         Self::Shop => &[b"dm-shop-row", b"dm-shop-row-item"],
         Self::Quests => &[b"dm-quests"],
      }
   }

   const fn bit(self) -> u8 {
      1 << self as u8
   }
}

/// The [`Row`]s plugins hold hidden, one bit each.
static HIDDEN_ROWS: AtomicU8 = AtomicU8::new(0);

/// Hides exactly `rows`, redrawing when that changes what shows.
pub fn hide_rows(rows: impl Iterator<Item = Row>) {
   let bits = rows.fold(0, |bits, row| bits | row.bit());
   if HIDDEN_ROWS.swap(bits, Ordering::AcqRel) != bits {
      crate::accessories::invalidate_discord_windows();
   }
}

fn row_hidden(id: &[u8]) -> bool {
   let bits = HIDDEN_ROWS.load(Ordering::Acquire);
   bits != 0
      && Row::ALL
         .into_iter()
         .any(|row| bits & row.bit() != 0 && row.ids().contains(&id))
}

#[cfg(any(x86_desktop, target_os = "macos"))]
pub fn active_view() -> Option<crate::redraw::EntityId> {
   ACTIVE_VIEW.get()
}

#[cfg(any(x86_desktop, target_os = "macos"))]
thread_local! {
   static ACTIVE_VIEW: std::cell::Cell<Option<crate::redraw::EntityId>> =
      const { std::cell::Cell::new(None) };
}

pub mod buttons {
   use std::{
      cell::Cell,
      ffi::c_void,
      panic::{
         self,
         AssertUnwindSafe,
      },
      ptr,
      sync::{
         LazyLock,
         Mutex,
         OnceLock,
         PoisonError,
         atomic::Ordering,
         mpsc,
      },
   };

   use phoenix_hook::image::Image;
   use phoenix_runtime::{
      AccountLayoutSpec,
      wasm::{
         OWNED,
         imports,
      },
   };
   use phoenix_sigs::locate::{
      clickable,
      composer,
   };

   use super::account_fit::InlineSpace;
   use crate::{
      gpui,
      gpui::{
         BtnSize,
         BtnVariant,
         RawAnyElement,
         RawDiv,
         RcFnVtbl,
         W_FULL,
         build_raw_button,
         flex,
         gpui_px,
         gpui_rems,
         h_row,
         push_any,
         push_div,
         push_raw_button,
         raw_div,
         str_to_any,
         style_div,
         svg_any,
         write_any,
      },
      js,
      modal,
   };

   /// A plugin button as the render draws it: its icon, else its label, in
   /// its `tint` while it has one.
   #[derive(PartialEq, Eq)]
   pub struct Button {
      pub id:         u64,
      pub tag:        u32,
      pub disabled:   bool,
      /// The plugin that drew it, which places it in the account row.
      pub owner:      String,
      pub label:      String,
      /// The plugin's ARGB tint.
      pub tint:       Option<u32>,
      /// An ARGB box behind the icon, like the account row's muted mic.
      pub background: Option<u32>,
      /// The SVG the plugin passed as its icon, registered for drawing.
      pub icon:       Option<&'static str>,
      /// Whether the plugin says the button is on.
      pub active:     bool,
   }

   impl Button {
      fn drawer(&self) -> bool {
         self.owner == "hc-panel-layout" && self.tag == 2
      }

      fn layout_key(&self) -> Option<&str> {
         let key = self.action().unwrap_or(&self.owner);
         (!self.drawer() && halocord_paths::panel::valid_plugin_id(key)).then_some(key)
      }

      // Rebuild only when a layout or mount changes, never during painting.
      fn set_drawer_face(&mut self, closed: bool) {
         let (label, svg) = if closed {
            (
               "Show plugins",
               r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" width="24" height="24"><path d="m5 15 7-7 7 7" fill="none" stroke="white" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round"/></svg>"#,
            )
         } else {
            (
               "Hide plugins",
               r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" width="24" height="24"><path d="m5 9 7 7 7-7" fill="none" stroke="white" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round"/></svg>"#,
            )
         };
         label.clone_into(&mut self.label);
         self.icon = crate::icons::register(svg);
      }

      /// A tooltip changes with state and language. Use the plugin's stable
      /// event tags.
      fn action(&self) -> Option<&'static str> {
         if self.owner == "hc-halo-stream" {
            return match self.tag {
               17 => Some("hc-halo-stream.settings"),
               19 => Some("hc-halo-stream.preview"),
               _ => None,
            };
         }
         if self.owner == "hc-halo-clips" {
            return match self.tag {
               1 => Some("hc-halo-clips.clip"),
               2 => Some("hc-halo-clips.record"),
               _ => None,
            };
         }
         if self.owner == "hc-better-user-tools" {
            return match self.tag {
               1 => Some("hc-better-user-tools.mic"),
               2 => Some("hc-better-user-tools.radar"),
               _ => None,
            };
         }
         if self.owner != "hc-fake-voice" {
            return None;
         }
         match self.tag {
            1 => Some("hc-fake-voice.mute"),
            2 => Some("hc-fake-voice.deafen"),
            3 => Some("hc-fake-voice.camera"),
            4 => Some("hc-fake-voice.stream"),
            5 => Some("hc-fake-voice.game"),
            6 => Some("hc-fake-voice.menu"),
            _ => None,
         }
      }

      fn listed(&self, choices: &[String]) -> bool {
         let action = self.action();
         choices
            .iter()
            .any(|item| item == &self.owner || Some(item.as_str()) == action)
      }

      fn priority(&self, order: &[String]) -> usize {
         self
            .action()
            .and_then(|action| order.iter().position(|key| key == action))
            .unwrap_or_else(|| rank(order, &self.owner))
      }
   }

   type Colours = std::collections::BTreeMap<String, u32>;

   fn colours(text: &str) -> Colours {
      halocord_paths::panel::button_colours(text)
         .unwrap_or_default()
         .into_iter()
         .map(|(id, _, argb)| (id.to_owned(), argb))
         .collect()
   }

   fn override_fill(button: &Button, values: &Colours) -> Option<u32> {
      button
         .action()
         .and_then(|id| values.get(id))
         .or_else(|| values.get(&button.owner))
         .copied()
   }

   #[derive(Default)]
   struct Account {
      buttons:          Vec<Button>,
      /// Indices in display order, with the ones that prefer the inline row
      /// marked. Rebuilt when membership or layout changes.
      visible:          Vec<(usize, bool)>,
      layout:           AccountLayoutSpec,
      layout_id:        Option<u64>,
      file_above:       bool,
      file_chevrons:    bool,
      file_order:       Vec<String>,
      file_inline:      Vec<String>,
      explicit_inline:  bool,
      split_positions:  std::collections::HashMap<String, bool>,
      active_colours:   Colours,
      inactive_colours: Colours,
      #[cfg(all(windows, x86_desktop))]
      chords:           std::collections::BTreeMap<String, String>,
   }

   impl Account {
      fn apply(&mut self, layout: AccountLayoutSpec) {
         self.split_positions =
            halocord_paths::panel::split_positions(&layout.inline_buttons, &layout.above_buttons);
         self.active_colours = colours(&layout.active_colours);
         self.inactive_colours = colours(&layout.inactive_colours);
         #[cfg(all(windows, x86_desktop))]
         {
            self.chords =
               halocord_paths::panel_chord::bindings(&layout.button_shortcuts).unwrap_or_default();
         }
         self.layout = layout;
         self.refresh();
      }

      fn look(&self, button: &Button, radius: f32) -> Look {
         let custom = if button.active {
            override_fill(button, &self.active_colours)
         } else {
            override_fill(button, &self.inactive_colours)
         };
         Look {
            radius,
            custom,
            fill: self.layout.fill,
            active_fill: self
               .layout
               .active_fill
               .filter(|_| button.listed(&self.layout.colorful)),
            hover: self.layout.hover,
         }
      }

      fn refresh(&mut self) {
         let mode = self.layout.position.as_deref();
         let above = self.layout.above.unwrap_or(self.file_above);
         self.visible.clear();
         self
            .visible
            .extend(self.buttons.iter().enumerate().filter_map(|(i, button)| {
               if button.drawer() || mode == Some("hidden") || button.listed(&self.layout.hidden) {
                  return None;
               }
               let inline = match mode {
                  Some("default") => true,
                  Some("all_top" | "vertical" | "grid2" | "grid3") => false,
                  Some("split_grid2" | "split_grid3" | "split_grid4" | "split_row") => {
                     button.action()
                        .and_then(|key| self.split_positions.get(key))
                        .or_else(|| self.split_positions.get(&button.owner))
                        .copied()
                        .unwrap_or_else(|| self.explicit_inline && button.listed(&self.file_inline))
                  },
                  _ => !above || button.listed(&self.file_inline),
               };
               Some((i, inline))
            }));
         // Mount order may change on a state toggle. Keep siblings beside the
         // owner's first slot and use their event tag as a stable tie break.
         let mut first = std::collections::HashMap::new();
         for (i, button) in self.buttons.iter().enumerate() {
            if button.action().is_some() {
               first.entry(button.owner.as_str()).or_insert(i);
            }
         }
         self.visible.sort_by_key(|&(i, _)| {
            let button = &self.buttons[i];
            let position = button.priority(&self.layout.order);
            let file = if position == self.layout.order.len() {
               button.priority(&self.file_order)
            } else {
               0
            };
            let group = first.get(button.owner.as_str()).copied().unwrap_or(i);
            (position, file, group, button.action().map(|_| button.tag))
         });
         // The toggle has its own slot, ahead of any user-ordered buttons.
         // It can never be hidden by the row it toggles. During reload only
         // the newest live mount owns that slot.
         if matches!(
            mode,
            Some("split_grid2" | "split_grid3" | "split_grid4" | "split_row")
         ) && let Some(i) = self.buttons.iter().rposition(|b| b.drawer() && !b.disabled)
         {
            self.buttons[i].set_drawer_face(self.layout.plugins_collapsed);
            self.visible.insert(0, (i, true));
         }
         #[cfg(x86_desktop)]
         CHEVRONS_HIDDEN.store(self.hide_chevrons(), Ordering::Release);
         #[cfg(all(windows, x86_desktop))]
         crate::shortcuts::set_panel(self.shortcut_buttons());
      }

      // As in TestCord, hiding a button only changes its position on screen.
      // A disabled or ambiguous action never receives a shortcut.
      #[cfg(all(windows, x86_desktop))]
      fn shortcut_buttons(&self) -> impl Iterator<Item = (&str, &str, u64)> {
         self.chords.iter().filter_map(|(target, chord)| {
            let mut matches = self
               .buttons
               .iter()
               .filter(|button| button.layout_key() == Some(target.as_str()));
            let button = matches.next()?;
            (!button.disabled && matches.next().is_none()).then_some((chord.as_str(), target.as_str(), button.id))
         })
      }

      fn hide_chevrons(&self) -> bool {
         self.layout.hide_chevrons.unwrap_or(self.file_chevrons)
      }

      // List positioned actions first, then hidden actions so they can be
      // brought back. The drawer is a layout control, never an editable slot.
      fn button_ids(&self) -> Vec<String> {
         let mut used = vec![false; self.buttons.len()];
         let mut keys = Vec::new();
         for index in self
            .visible
            .iter()
            .map(|&(i, _)| i)
            .chain(0..self.buttons.len())
         {
            if std::mem::replace(&mut used[index], true) {
               continue;
            }
            if let Some(key) = self.buttons[index].layout_key() {
               keys.push(key.to_owned());
            }
         }
         keys
      }

      fn owners(&self) -> Vec<String> {
         self
            .buttons
            .iter()
            .filter(|button| button.layout_key().is_some())
            .map(|button| button.owner.clone())
            .collect()
      }

      fn rows(&self, mut space: InlineSpace) -> impl Iterator<Item = (AccountRow, &Button)> {
         let drawer = self
            .visible
            .first()
            .map(|&(i, _)| i)
            .filter(|&i| self.buttons[i].drawer());
         let closed = self.layout.plugins_collapsed && drawer.is_some();
         self.visible.iter().filter_map(move |&(i, inline)| {
            let button = &self.buttons[i];
            // Text labels can be wider than an icon slot, so they use the
            // wrapping row, where their hit areas have room.
            let row = if inline && button.icon.is_some() && space.place() {
               AccountRow::Inline
            } else {
               AccountRow::Above
            };
            (!closed || row == AccountRow::Inline || drawer == Some(i)).then_some((row, button))
         })
      }

      fn inline_space(&self, sizes: &AccountSizes) -> InlineSpace {
         InlineSpace::new(
            crate::sidebar::sidebar_width(),
            crate::sidebar::inset(),
            sizes.side(),
            sizes.gap,
            sizes.native_side(),
            self.hide_chevrons() && cfg!(x86_desktop),
         )
      }
   }

   static ACCOUNT: LazyLock<Mutex<Account>> = LazyLock::new(Mutex::default);
   // Div::id can be called while our buttons are being built under ACCOUNT.
   #[cfg(x86_desktop)]
   static CHEVRONS_HIDDEN: std::sync::atomic::AtomicBool =
      std::sync::atomic::AtomicBool::new(false);

   /// Lays the account row out as `layout` says, as layout `id`.
   pub fn set_layout(id: u64, layout: AccountLayoutSpec) {
      let mut account = ACCOUNT.lock().unwrap_or_else(PoisonError::into_inner);
      account.layout_id = Some(id);
      if account.layout == layout {
         return;
      }
      account.apply(layout);
      drop(account);
      log::info!("account buttons: a plugin set the layout");
      crate::user_panel::redraw();
   }

   /// Brings the file's layout back if layout `id` is the one showing.
   pub fn clear_layout(id: u64) {
      let mut account = ACCOUNT.lock().unwrap_or_else(PoisonError::into_inner);
      if account.layout_id == Some(id) {
         account.layout_id = None;
         account.apply(AccountLayoutSpec::default());
         drop(account);
         log::info!("account buttons: back to the file's layout");
         crate::user_panel::redraw();
      }
   }

   /// Where a plugin button goes.
   #[derive(Clone, Copy, PartialEq, Eq)]
   pub enum Place {
      /// The chat bar, ahead of the emoji button.
      Composer,
      /// The account row at the foot of the channel list, ahead of Mute.
      Account,
   }

   static BUTTONS: Mutex<Vec<Button>> = Mutex::new(Vec::new());

   pub(crate) fn account_button_ids() -> Vec<String> {
      ACCOUNT
         .lock()
         .unwrap_or_else(PoisonError::into_inner)
         .button_ids()
   }

   /// One owner per registered button, including ones the layout hides.
   pub(crate) fn account_owners() -> Vec<String> {
      ACCOUNT
         .lock()
         .unwrap_or_else(PoisonError::into_inner)
         .owners()
   }

   type RenderFn = unsafe extern "C" fn(usize, usize, usize, usize, usize) -> RawAnyElement;

   static ORIG: OnceLock<RenderFn> = OnceLock::new();

   /// Adds or replaces the button with `button.id` in `place` and redraws if
   /// it changed.
   pub fn set(place: Place, button: Button) {
      match place {
         Place::Composer => {
            let mut buttons = BUTTONS.lock().unwrap_or_else(PoisonError::into_inner);
            if upsert(&mut buttons, button).is_some() {
               drop(buttons);
               invalidate_composers();
            }
         },
         Place::Account => {
            let mut account = ACCOUNT.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(membership_changed) = upsert(&mut account.buttons, button) {
               if membership_changed {
                  account.refresh();
               }
               drop(account);
               crate::user_panel::redraw();
            }
         },
      }
   }

   /// None if unchanged, otherwise whether the owner's place may have changed.
   fn upsert(buttons: &mut Vec<Button>, button: Button) -> Option<bool> {
      match buttons.iter_mut().find(|known| known.id == button.id) {
         Some(known) if *known == button => None,
         Some(known) => {
            let owner_changed =
               known.owner != button.owner || known.tag != button.tag || known.disabled != button.disabled || button.drawer();
            *known = button;
            Some(owner_changed)
         },
         None => {
            buttons.push(button);
            Some(true)
         },
      }
   }

   /// Whether the chat bar's button row is hooked in this build.
   pub fn hooked() -> bool {
      ORIG.get().is_some()
   }

   /// Whether account row buttons are drawn in this build: the account row
   /// renders with the user panel, and its microphone pair is found through
   /// `Div::id`.
   pub fn account_hooked() -> bool {
      ORIG_ID.get().is_some() && crate::user_panel::hooked()
   }

   /// Where `owner`'s account buttons go: its place in `order`, else last.
   fn rank(order: &[String], owner: &str) -> usize {
      order
         .iter()
         .position(|name| name == owner)
         .unwrap_or(order.len())
   }

   /// The plugin names on the `order=` line of the layout file `text`.
   fn parse_order(text: &str) -> Vec<String> {
      layout_owners(text, "order=").unwrap_or_default()
   }

   /// An empty `inline=` explicitly puts every extra button above the row
   /// when that layout is selected.
   fn parse_inline(text: &str) -> Vec<String> {
      layout_owners(text, "inline=").unwrap_or_else(|| vec!["hc-fake-voice".to_owned()])
   }

   fn layout_owners(text: &str, key: &str) -> Option<Vec<String>> {
      let names = text
         .lines()
         .find_map(|line| line.trim().strip_prefix(key))?;
      let mut owners = Vec::new();
      for name in names
         .split(',')
         .map(str::trim)
         .filter(|name| !name.is_empty())
      {
         let name = match name {
            "hc-stereo-mode" => "hc-stereo-loader",
            owner => owner,
         };
         if !owners.contains(&name) {
            owners.push(name);
         }
      }
      Some(owners.into_iter().map(str::to_owned).collect())
   }

   /// The account button defaults in Sunbird's home.
   const LAYOUT_FILE: &str = "account-buttons.conf";

   /// Reads the account button preferences, from [`crate::prepare`].
   pub fn read_layout(home: &std::path::Path) {
      let text = std::fs::read_to_string(home.join(LAYOUT_FILE)).unwrap_or_default();
      let on = text.lines().any(|line| line.trim() == "above=1");
      let chevrons = text.lines().any(|line| line.trim() == "chevrons=hide");
      let mut account = ACCOUNT.lock().unwrap_or_else(PoisonError::into_inner);
      account.file_above = on;
      account.file_chevrons = chevrons;
      account.file_order = parse_order(&text);
      account.file_inline = parse_inline(&text);
      account.explicit_inline = text.lines().any(|line| line.trim().starts_with("inline="));
      account.refresh();
      drop(account);
      log::info!(
         "account buttons: {}{}",
         if on {
            "in a row above the account row"
         } else {
            "in the account row"
         },
         if chevrons {
            ", device chevrons hidden"
         } else {
            ""
         }
      );
   }

   /// Whether a button belongs in the row above the account, by preference
   /// or because the inline row ran out of room.
   pub fn above() -> bool {
      let account = ACCOUNT.lock().unwrap_or_else(PoisonError::into_inner);
      let above = account
         .rows(INLINE_DRAWN.get())
         .any(|(row, _)| row == AccountRow::Above);
      if !above {
         INLINE_DRAWN.set(InlineSpace::EMPTY);
      }
      above
   }

   #[derive(Clone, Copy, Debug, PartialEq, Eq)]
   enum AccountRow {
      Inline,
      Above,
   }

   impl AccountRow {
      fn trailing_gap(self, sizes: &AccountSizes) -> Option<u64> {
         (self == Self::Inline).then(|| sizes.gap_length())
      }
   }

   /// The colour behind the row of buttons above the account row, when a
   /// layout plugin set one.
   pub fn panel_background() -> Option<u32> {
      ACCOUNT
         .lock()
         .unwrap_or_else(PoisonError::into_inner)
         .layout
         .panel_background
   }

   /// Stops drawing the buttons `ids`, wherever they are.
   pub fn remove(ids: &[u64]) {
      let remove = |buttons: &mut Vec<Button>| {
         let before = buttons.len();
         buttons.retain(|button| !ids.contains(&button.id));
         buttons.len() != before
      };
      let composer_changed = remove(&mut BUTTONS.lock().unwrap_or_else(PoisonError::into_inner));
      let account_changed = {
         let mut account = ACCOUNT.lock().unwrap_or_else(PoisonError::into_inner);
         let changed = remove(&mut account.buttons);
         if changed {
            account.refresh();
         }
         changed
      };
      if account_changed {
         crate::user_panel::redraw();
      }
      if composer_changed {
         invalidate_composers();
      }
   }

   pub(super) fn invalidate_composers() {
      #[cfg(any(x86_desktop, target_os = "macos"))]
      crate::redraw::invalidate_composers_or_fallback();
      #[cfg(not(any(x86_desktop, target_os = "macos")))]
      crate::accessories::invalidate_discord_windows();
   }

   /// Hooks the chat bar's button row from [`crate::prepare`].
   pub fn install(image: &Image<'static>, ix: &crate::located::LazyIndex<'_>) {
      let func = match crate::located::get("composer::composer_buttons", || {
         composer::composer_buttons(ix)
      }) {
         Ok(func) => func,
         Err(err) => {
            log::warn!("composer buttons: {err}, plugin buttons stay off");
            return;
         },
      };
      // SAFETY: runs from `prepare` before Discord's threads, and `detour` has
      // the render's signature on every desktop, five arguments and an
      // `AnyElement` returned through the return slot.
      let Some(orig) = (unsafe {
         crate::hook::<RenderFn>(
            image,
            func,
            detour as *const () as usize,
            "composer buttons: hook failed",
         )
      }) else {
         return;
      };
      let _ = ORIG.set(orig);
      log::info!("composer buttons: hooked the button row @ {func:#x}");
      let emoji = crate::located::get("composer::composer_emoji", || {
         composer::composer_emoji(ix, func)
      });
      match emoji {
         Ok(Some(emoji)) => install_emoji(image, emoji),
         Ok(None) => {},
         Err(err) => log::warn!("composer buttons: {err}, plugin buttons stay off"),
      }
      install_ids(image);
      #[cfg(any(x86_desktop, arm64_desktop))]
      if ids_hooked() {
         super::input::install(image, ix);
      }
      install_tooltips(ix);
   }

   static ORIG_EMOJI: OnceLock<RenderFn> = OnceLock::new();

   /// Hooks the emoji button's own render, where the bar names its wrapper
   /// once the button is a component of its own.
   fn install_emoji(image: &Image<'static>, func: usize) {
      // SAFETY: runs from `prepare` before Discord's threads, and the emoji
      // button's render has the bar's signature.
      if let Some(orig) = unsafe {
         crate::hook::<RenderFn>(
            image,
            func,
            emoji_detour as *const () as usize,
            "composer buttons: emoji button hook failed",
         )
      } {
         let _ = ORIG_EMOJI.set(orig);
         log::info!("composer buttons: hooked the emoji button @ {func:#x}");
      }
   }

   unsafe extern "C" fn emoji_detour(
      a0: usize,
      a1: usize,
      a2: usize,
      a3: usize,
      a4: usize,
   ) -> RawAnyElement {
      let orig = *ORIG_EMOJI
         .get()
         .expect("the detour only runs once ORIG_EMOJI is set");
      let in_bar = IN_BAR.replace(true);
      // SAFETY: forwards every argument to the render.
      let out = unsafe { orig(a0, a1, a2, a3, a4) };
      IN_BAR.set(in_bar);
      out
   }

   type DivIdFn = unsafe extern "C" fn(*mut RawDiv, *mut RawDiv, *const u8, usize) -> *mut RawDiv;

   static ORIG_ID: OnceLock<DivIdFn> = OnceLock::new();

   thread_local! {
      /// Whether this thread is inside the chat bar's render.
      static IN_BAR: Cell<bool> = const { Cell::new(false) };
      /// The inline allocation used by this render. If the mic anchor was
      /// absent, the wrapping row draws every visible account action.
      static INLINE_DRAWN: Cell<InlineSpace> = const { Cell::new(InlineSpace::EMPTY) };
   }

   /// The emoji button's wrapper, which the plugin buttons join.
   const ANCHOR: &[u8] = b"emoji-tooltip";
   /// The account row's microphone button and its menu chevron, which the
   /// account buttons go ahead of.
   const ACCOUNT_ANCHOR: &[u8] = b"account-input-pair";
   /// The account row's buttons are 2rem boxes around 1.25rem icons.
   const ACCOUNT_SIDE_REMS: f32 = 2.0;
   const ACCOUNT_GAP_REMS: f32 = 0.5;
   /// The chat bar's icons sit 2.5rem apart, so they follow Discord's zoom:
   /// 1.25rem boxes with 1.25rem between ours, and less before the emoji
   /// button, whose element is wider than its icon.
   pub const ICON_REMS: f32 = 1.25;
   const GAP_REMS: f32 = 1.25;
   const EMOJI_GAP_REMS: f32 = 0.875;
   /// The bar puts less before the emoji button's wrapper than between its
   /// other buttons, measured 0.375rem short.
   const LEAD_REMS: f32 = 0.375;
   /// `CursorStyle::PointingHand`.
   const CURSOR_POINTING_HAND: u8 = 5;

   /// Hooks `Div::id`, where the chat bar names the emoji button's wrapper.
   /// arm64 returns the div through `x8`, which `hook_sret` adapts.
   fn install_ids(image: &Image<'static>) {
      let addr = crate::modal::DIV_ID.load(Ordering::Acquire);
      if addr == 0 {
         return;
      }
      // SAFETY: runs from `prepare` before Discord's threads, and `id_detour`
      // has `Div::id`'s signature with the return slot first.
      if let Some(orig) = unsafe {
         crate::hook_sret::<DivIdFn>(
            image,
            addr,
            id_detour as *const () as usize,
            "composer buttons: Div::id hook failed",
         )
      } {
         let _ = ORIG_ID.set(orig);
      }
   }

   unsafe extern "C" fn id_detour(
      out: *mut RawDiv,
      div: *mut RawDiv,
      id: *const u8,
      len: usize,
   ) -> *mut RawDiv {
      const DISPLAY_NONE: u8 = 3;
      let orig = *ORIG_ID
         .get()
         .expect("the detour only runs once ORIG_ID is set");
      // SAFETY: forwards `Div::id`'s own arguments.
      let out = unsafe { orig(out, div, id, len) };
      if out.is_null() || id.is_null() {
         return out;
      }
      // SAFETY: the id, `len` bytes.
      let id = unsafe { std::slice::from_raw_parts(id, len) };
      if super::row_hidden(id) {
         // SAFETY: `out` holds the div `Div::id` just returned.
         style_div(unsafe { &mut *out }, |s| s.set(s.at.display, DISPLAY_NONE));
      }
      #[cfg(x86_desktop)]
      crate::voice_panel::note(id, out);
      let in_bar = IN_BAR.get();
      let in_panel = crate::user_panel::inside();
      #[cfg(x86_desktop)]
      if in_panel {
         // SAFETY: `out` holds the div `Div::id` just returned.
         fit_account_control(id, unsafe { &mut *out });
      }
      #[cfg(any(x86_desktop, arm64_desktop))]
      let in_box = in_bar || super::input::in_field();
      #[cfg(any(x86_desktop, arm64_desktop))]
      if in_box && id == b"composer-field" {
         super::input::FIELD_DRAWN.set(true);
      }
      #[cfg(any(x86_desktop, target_os = "macos"))]
      if in_box && id == b"autocomplete-listbox" {
         super::input::LIST_DRAWN.set(true);
      }
      if in_bar && id == ANCHOR {
         let _ = panic::catch_unwind(AssertUnwindSafe(|| join(out)));
      } else if in_panel && id == crate::user_panel::ANCHOR {
         crate::user_panel::join(out);
      } else if in_panel && id == ACCOUNT_ANCHOR {
         let _ = panic::catch_unwind(AssertUnwindSafe(|| join_account(out)));
      }
      out
   }

   /// Whether the arrows beside Mute and Deafen stay hidden. `voice_panel`
   /// hooks the `Div::id` that names them.
   #[cfg(x86_desktop)]
   pub fn chevrons_hidden() -> bool {
      CHEVRONS_HIDDEN.load(Ordering::Acquire)
   }

   /// Whether `Div::id` is hooked, which `phoenix.ui.addUserPanel` draws
   /// through too.
   pub fn ids_hooked() -> bool {
      ORIG_ID.get().is_some()
   }

   /// Lays the emoji button's wrapper out as a row and puts the plugin buttons
   /// in it, ahead of the emoji button Discord adds next.
   fn join(wrapper: *mut RawDiv) {
      const ALIGN_CENTER: u8 = 4;
      let buttons = BUTTONS.lock().unwrap_or_else(PoisonError::into_inner);
      if buttons.is_empty() {
         return;
      }
      // SAFETY: `wrapper` holds the div `Div::id` just returned, and gets back
      // the div it becomes.
      let div = unsafe { ptr::read(wrapper) };
      let Some(mut div) = flex(div) else {
         return;
      };
      style_div(&mut div, |s| {
         s.lengths(&s.at.gap, gpui_rems(EMOJI_GAP_REMS));
         s.set(s.at.align_items, ALIGN_CENTER);
      });
      let Some(mut ours) = h_row(0.0, false) else {
         return;
      };
      style_div(&mut ours, |s| {
         s.lengths(&s.at.gap, gpui_rems(GAP_REMS));
         s.length(s.at.padding[3], gpui_rems(LEAD_REMS));
      });
      for button in buttons.iter() {
         if let Some(cell) = icon_button(button, gpui_rems(ICON_REMS), gpui_rems(0.0)) {
            ours = push_cell(ours, cell, button, "sunbird-composer");
         }
      }
      drop(buttons);
      div = push_div(div, ours);
      // SAFETY: as above.
      unsafe { ptr::write(wrapper, div) };
   }

   /// Puts the account buttons first in the microphone pair, so they sit
   /// ahead of Mute, in boxes the size of the row's own buttons.
   fn join_account(pair: *mut RawDiv) {
      let Some(ours) = draw_account_row(AccountRow::Inline) else {
         return;
      };
      // SAFETY: `pair` holds the div `Div::id` just returned, and gets back the
      // div it becomes.
      let div = unsafe { ptr::read(pair) };
      // SAFETY: as above.
      unsafe { ptr::write(pair, push_div(div, ours)) };
   }

   /// The account buttons in a row, apart from each other, in boxes the size
   /// of the account row's own buttons; none without any above the account.
   pub fn account_row() -> Option<RawDiv> {
      draw_account_row(AccountRow::Above)
   }

   fn draw_account_row(row: AccountRow) -> Option<RawDiv> {
      const FLEX_WRAP: u8 = 1;
      const CENTER: u8 = 4;
      const OVERFLOW_HIDDEN: u8 = 2;
      let account = ACCOUNT.lock().unwrap_or_else(PoisonError::into_inner);
      let layout = &account.layout;
      let sizes = AccountSizes::of(layout);
      if account.visible.is_empty() {
         return None;
      }
      let space = match row {
         AccountRow::Inline => account.inline_space(&sizes),
         AccountRow::Above => INLINE_DRAWN.replace(InlineSpace::EMPTY),
      };
      let mut shown = account
         .rows(space)
         .filter_map(|(place, button)| (place == row).then_some(button))
         .peekable();
      shown.peek()?;
      let gap = sizes.gap_length();
      let icon = gpui_rems(sizes.icon);
      let pad = gpui_rems(sizes.pad);
      let side = gpui_rems(sizes.side());
      let mut ours = h_row(0.0, false)?;
      style_div(&mut ours, |s| {
         s.lengths(&s.at.gap, gap);
         if let Some(trailing) = row.trailing_gap(&sizes) {
            // The gap to the native mic is the same as between plug-in
            // buttons, even when there is just one plug-in button.
            s.length(s.at.padding[1], trailing);
            s.float(s.at.flex_shrink, 0.0);
         } else {
            s.length(s.at.size[0], W_FULL);
            s.length(s.at.min_size[0], gpui_px(0.0));
            if let Some(width) = sizes.grid_width(layout.position.as_deref()) {
               s.length(s.at.max_size[0], gpui_rems(width));
            }
            s.set(s.at.flex_wrap, FLEX_WRAP);
         }
      });
      for button in shown {
         let look = account.look(button, sizes.radius);
         if let Some(mut cell) = icon_button_with(button, icon, pad, &look) {
            style_div(&mut cell, |s| {
               s.set(s.at.justify_content, CENTER);
               if button.icon.is_some() {
                  s.lengths(&s.at.size, side);
                  s.lengths(&s.at.min_size, side);
                  s.float(s.at.flex_shrink, 0.0);
               } else {
                  s.length(s.at.min_size[0], gpui_px(0.0));
                  s.length(s.at.min_size[1], side);
                  s.length(s.at.max_size[0], W_FULL);
                  s.set(s.at.overflow_x, OVERFLOW_HIDDEN);
               }
            });
            ours = push_cell(ours, cell, button, "sunbird-account");
         }
      }
      if row == AccountRow::Inline {
         INLINE_DRAWN.set(space);
      }
      Some(ours)
   }

   /// Applies the account row's dimensions to the native controls when
   /// the device menus are hidden. Called by both forms of `Div::id`.
   #[cfg(x86_desktop)]
   pub(crate) fn fit_account_control(id: &[u8], div: &mut RawDiv) {
      const CENTER: u8 = 4;
      let pair = matches!(id, ACCOUNT_ANCHOR | b"account-output-pair");
      if !pair
         && !matches!(
            id,
            b"user-panel-mute" | b"user-panel-deafen" | b"settings-button"
         )
      {
         return;
      }
      let account = ACCOUNT.lock().unwrap_or_else(PoisonError::into_inner);
      if !account.hide_chevrons() || account.visible.is_empty() {
         return;
      }
      let sizes = AccountSizes::of(&account.layout);
      let Some(side) = account.inline_space(&sizes).native_side().map(gpui_rems) else {
         return;
      };
      style_div(div, |s| {
         s.set(s.at.align_items, CENTER);
         s.float(s.at.flex_shrink, 0.0);
         if pair {
            // A pair grows around the inline buttons. Its own child gap is
            // zero because the inline row supplies the gap to Mute.
            s.lengths(&s.at.gap, gpui_rems(0.0));
            s.length(s.at.padding[1], sizes.gap_length());
            s.length(s.at.min_size[1], side);
         } else {
            s.lengths(&s.at.size, side);
            s.lengths(&s.at.min_size, side);
            s.lengths(&s.at.max_size, side);
            s.lengths(&s.at.padding, gpui_px(0.0));
            s.set(s.at.justify_content, CENTER);
         }
      });
   }

   /// The account row's sizes in rems, which follow Discord's zoom.
   #[derive(Debug, PartialEq)]
   struct AccountSizes {
      icon:   f32,
      pad:    f32,
      gap:    f32,
      radius: f32,
   }

   impl AccountSizes {
      /// The layout's px sizes at 100% zoom (16px a rem), else the account
      /// row's own: 1.25rem icons in 2rem boxes, 0.5rem apart.
      fn of(layout: &AccountLayoutSpec) -> Self {
         const PX_PER_REM: f32 = 16.0;
         let icon = layout.icon_size.map_or(ICON_REMS, |px| px / PX_PER_REM);
         let side = layout
            .button_size
            .map_or(ACCOUNT_SIDE_REMS, |px| px / PX_PER_REM);
         let pad = ((side - icon) / 2.0).max(0.0);
         Self {
            icon,
            pad,
            gap: layout.gap.map_or(ACCOUNT_GAP_REMS, |px| px / PX_PER_REM),
            radius: layout
               .radius
               .map_or(BUTTON_RADIUS_REMS, |px| px / PX_PER_REM),
         }
      }

      fn side(&self) -> f32 {
         self.pad.mul_add(2.0, self.icon)
      }

      // Cap the wrapping row, never widen a narrow sidebar to fit a grid.
      fn grid_width(&self, mode: Option<&str>) -> Option<f32> {
         let columns: f32 = match mode? {
            "vertical" => 1.0,
            "grid2" | "split_grid2" => 2.0,
            "grid3" | "split_grid3" => 3.0,
            "split_grid4" => 4.0,
            _ => return None,
         };
         Some(columns.mul_add(self.side(), (columns - 1.0) * self.gap))
      }

      fn native_side(&self) -> Option<f32> {
         let side = self.side();
         // A custom plug-in box can be smaller than the native glyph.
         (side >= ICON_REMS).then_some(side)
      }

      fn gap_length(&self) -> u64 {
         gpui_rems(self.gap)
      }
   }

   /// How a plugin button's box looks beyond its icon.
   struct Look {
      radius:      f32,
      custom:      Option<u32>,
      /// ARGB behind the button while it is off, unless the button has a
      /// background of its own.
      fill:        Option<u32>,
      /// ARGB behind the button while it is on, with a white icon.
      active_fill: Option<u32>,
      /// ARGB of the hover box, else the theme's.
      hover:       Option<u32>,
   }

   /// A sounding button's background is rounded 0.5rem.
   const BUTTON_RADIUS_REMS: f32 = 0.5;

   const PLAIN: Look = Look {
      radius:      BUTTON_RADIUS_REMS,
      custom:      None,
      fill:        None,
      active_fill: None,
      hover:       None,
   };

   /// `row` with `cell` added, inside a tooltip of `button`'s label when
   /// tooltips were found. `prefix` names the tooltip's element.
   fn push_cell(mut row: RawDiv, cell: RawDiv, button: &Button, prefix: &str) -> RawDiv {
      match CLICKABLE.get() {
         Some(found) => {
            push_any(
               &mut row,
               &mut tooltipped(cell, button, found, prefix, TOOLTIP_ABOVE),
            );
            row
         },
         None => push_div(row, cell),
      }
   }

   /// Mana's `Clickable`, which the buttons sit in for their tooltips.
   static CLICKABLE: OnceLock<clickable::Clickable> = OnceLock::new();
   /// Bytes a `Clickable` is built in.
   const CLICKABLE_CAP: usize = 0x400;
   /// `TooltipPlacement::Above` and `Below`.
   const TOOLTIP_ABOVE: u8 = 0;
   const TOOLTIP_BELOW: u8 = 1;

   fn install_tooltips(ix: &crate::located::LazyIndex<'_>) {
      let found = crate::located::get("clickable::clickable", || clickable::clickable(ix))
         .and_then(callable)
         .and_then(|found| {
            let div = gpui::layout().map(|layout| layout.div.size);
            if found.size > CLICKABLE_CAP
               || found.inner + found.inner_size > found.size
               || div != Some(found.inner_size)
            {
               return Err(format!(
                  "Clickable is {:#x} bytes with a {:#x}-byte Div, not {div:x?}",
                  found.size, found.inner_size
               ));
            }
            Ok(found)
         });
      match found {
         Ok(found) => {
            let _ = CLICKABLE.set(found);
         },
         Err(err) => log::warn!("composer buttons: {err}, buttons have no tooltips"),
      }
   }

   /// `found` with `new` and `into_any` callable with the return slot first,
   /// as arm64 takes it in `x8`.
   fn callable(found: clickable::Clickable) -> Result<clickable::Clickable, String> {
      if crate::X86_CODE {
         return Ok(found);
      }
      let thunk = |func: usize| {
         phoenix_hook::image::sret_caller(func)
            .ok_or_else(|| format!("no memory for a Clickable thunk to {func:#x}"))
      };
      Ok(clickable::Clickable {
         new: thunk(found.new)?,
         into_any: thunk(found.into_any)?,
         ..found
      })
   }

   /// `cell` inside a Mana `Clickable` labeled `button.label`, which shows the
   /// label as its tooltip on the `placement` side of the button.
   fn tooltipped(
      cell: RawDiv,
      button: &Button,
      found: &clickable::Clickable,
      prefix: &str,
      placement: u8,
   ) -> RawAnyElement {
      type NewFn =
         unsafe extern "C" fn(*mut u8, *const u8, usize, *mut gpui::SharedString) -> *mut u8;
      type IntoAnyFn = unsafe extern "C" fn(*mut RawAnyElement, *mut u8) -> *mut RawAnyElement;
      let mut inner = std::mem::MaybeUninit::<RawAnyElement>::uninit();
      write_any(cell, inner.as_mut_ptr());
      let id = gpui::intern_str(&format!("{prefix}-{}", button.id));
      let mut label = gpui::SharedString::from_str(&button.label);
      let mut built = gpui::Scratch::<CLICKABLE_CAP>::zeroed();
      let mut out = std::mem::MaybeUninit::<RawAnyElement>::uninit();
      // SAFETY: `found` was located and checked at install: `new` builds a
      // `found.size`-byte `Clickable`, which `built` holds, taking the label;
      // its `Div`, as large as ours, sits in it at `found.inner`, the
      // placement byte at `found.tooltip`; and `into_any` consumes it.
      unsafe {
         let mut inner = inner.assume_init();
         let new = std::mem::transmute::<usize, NewFn>(found.new);
         let into_any = std::mem::transmute::<usize, IntoAnyFn>(found.into_any);
         new(built.as_mut_ptr(), id.as_ptr(), id.len(), &raw mut label);
         // The inner `Div` need not sit aligned, so it moves out and back.
         let at = built.as_mut_ptr().add(found.inner);
         let mut div = RawDiv::zeroed();
         ptr::copy_nonoverlapping(at, div.as_mut_ptr(), found.inner_size);
         push_any(&mut div, &mut inner);
         ptr::copy_nonoverlapping(div.as_mut_ptr(), at, found.inner_size);
         built.put(found.tooltip, placement);
         into_any(out.as_mut_ptr(), built.as_mut_ptr());
         out.assume_init()
      }
   }
   /// `button` drawn like the chat bar's own, with its label as a tooltip
   /// where Mana's `Clickable` was found.
   pub fn element(button: &Button) -> Option<RawAnyElement> {
      let cell = icon_button(button, gpui_rems(ICON_REMS), gpui_rems(0.0))?;
      match CLICKABLE.get() {
         Some(found) => {
            Some(tooltipped(
               cell,
               button,
               found,
               "sunbird-gif",
               TOOLTIP_ABOVE,
            ))
         },
         None => gpui::div_any(cell),
      }
   }

   /// `button` for the title bar row: its icon `icon_px` wide with `pad_px`
   /// around it, and its tooltip below, as nothing shows above the row.
   pub fn title_cell(button: &Button, icon_px: f32, pad_px: f32) -> Option<RawAnyElement> {
      let cell = icon_button(button, gpui_px(icon_px), gpui_px(pad_px))?;
      match CLICKABLE.get() {
         Some(found) => {
            Some(tooltipped(
               cell,
               button,
               found,
               "sunbird-title-bar",
               TOOLTIP_BELOW,
            ))
         },
         None => gpui::div_any(cell),
      }
   }

   /// Whether button tooltips were found in this build.
   pub fn tooltips_ready() -> bool {
      CLICKABLE.get().is_some()
   }

   /// `cell` in a tooltip labeled `label`, where Mana's `Clickable` was
   /// found, for buttons other modules draw themselves.
   pub fn wrap_tooltip(cell: RawDiv, id: u64, label: &str, prefix: &str) -> Option<RawAnyElement> {
      let found = CLICKABLE.get()?;
      let button = Button {
         id,
         tag: 0,
         disabled: false,
         owner: String::new(),
         label: label.to_owned(),
         tint: None,
         background: None,
         icon: None,
         active: false,
      };
      Some(tooltipped(cell, &button, found, prefix, TOOLTIP_ABOVE))
   }

   /// A button drawn like the chat bar's own: its icon in Discord's
   /// interactive icon color, or the plugin's tint while it has one, with
   /// `pad` around it.
   fn icon_button(button: &Button, icon_size: u64, pad: u64) -> Option<RawDiv> {
      icon_button_with(button, icon_size, pad, &PLAIN)
   }

   // Compare the WCAG contrast of black and white on an opaque override.
   // Linearise each possible byte once rather than on every button draw.
   fn contrasting_ink(fill: u32) -> u32 {
      static LINEAR: LazyLock<[f32; 256]> = LazyLock::new(|| {
         std::array::from_fn(|i| {
            let s = f32::from(u8::try_from(i).unwrap_or_default()) / 255.0;
            if s <= 0.04045 {
               s / 12.92
            } else {
               ((s + 0.055) / 1.055).powf(2.4)
            }
         })
      });
      let [_, r, g, b] = fill.to_be_bytes();
      let lum = 0.2126 * LINEAR[usize::from(r)]
         + 0.7152 * LINEAR[usize::from(g)]
         + 0.0722 * LINEAR[usize::from(b)];
      if (lum + 0.05).powi(2) > 0.0525 {
         0xFF00_0000
      } else {
         0xFFFF_FFFF
      }
   }

   fn icon_button_with(button: &Button, icon_size: u64, pad: u64, look: &Look) -> Option<RawDiv> {
      let active_fill = look.active_fill.filter(|_| button.active);
      let color = if let Some(fill) = look.custom.or(active_fill) {
         gpui::argb_to_hsla(contrasting_ink(fill))
      } else {
         button.tint.map_or_else(
            || crate::mana_theme::color_to_hsla(crate::mana_theme::sunbird_palette().icon, None),
            gpui::argb_to_hsla,
         )
      };
      let background = look
         .custom
         .or(active_fill)
         .or(button.background)
         .or(look.fill);
      let mut cell = h_row(0.0, false)?;
      style_div(&mut cell, |s| {
         if button.disabled {
            s.float(s.at.opacity, 0.5);
         } else {
            s.set(s.at.mouse_cursor, CURSOR_POINTING_HAND);
         }
         // The hover box is rounded like a sounding button's background.
         s.lengths(&s.at.corner_radii, gpui_rems(look.radius));
         s.lengths(&s.at.padding, pad);
         if let Some(background) = background {
            s.solid_background(gpui::argb_to_hsla(background));
         }
      });
      #[cfg(all(windows, x86_desktop))]
      if !button.disabled {
         let palette = crate::mana_theme::sunbird_palette();
         crate::gpui::hover_background(
            &mut cell,
            &format!("sunbird-icon-button-{}", button.id),
            look.hover.map_or_else(
               || {
                  crate::mana_theme::color_to_hsla(palette.bg_surface.mix(palette.text, 0.10), None)
               },
               gpui::argb_to_hsla,
            ),
         );
      }
      if let Some(mut icon) = button.icon.and_then(|path| svg_any(path, icon_size, color)) {
         push_any(&mut cell, &mut icon);
      } else {
         let mut label = raw_div()?;
         style_div(&mut label, |s| {
            s.length(s.at.font_size, gpui_px(13.0));
            s.length(s.at.line_height, gpui_px(18.0));
            s.hsla(s.at.text_color, color);
         });
         let mut text = str_to_any(&button.label)?;
         push_any(&mut label, &mut text);
         cell = push_div(cell, label);
      }
      // The id is never 0, so the data pointer is never null.
      if !button.disabled {
         modal::listen_mouse_down(&mut cell, button.id as *mut u8, &MOUSE_VTBL);
      }
      Some(cell)
   }

   /// A press on a plugin button. It is zero-sized, so the button's id rides in
   /// its data pointer, which GPUI never reads or frees.
   static MOUSE_VTBL: RcFnVtbl = RcFnVtbl {
      drop_in_place: noop_drop as *const c_void,
      size:          0,
      align:         1,
      call_once:     mouse_press as *const c_void,
      call_mut:      mouse_press as *const c_void,
      call:          mouse_press as *const c_void,
      extra:         ptr::null(),
   };

   const unsafe extern "C" fn noop_drop(_data: *mut u8) {}

   /// Rust ABI like the `Fn::call` slot it fills, see `modal::scrim_press`.
   unsafe fn mouse_press(
      data: *const u8,
      event: *mut u8,
      phase: u8,
      hitbox: *const c_void,
      window: *const c_void,
      _app: *mut u8,
   ) {
      let _ = panic::catch_unwind(|| {
         // SAFETY: GPUI hands this listener a live MouseDownEvent.
         if phase == modal::PHASE_BUBBLE
            && modal::hovered(hitbox, window)
            && unsafe { gpui::left_press(event) }
         {
            let id = data as u64;
            // GPUI draws the picker over the toast a press may raise, so it
            // closes through Discord's own Ctrl+G, as `gif_menu` does.
            #[cfg(any(x86_desktop, target_os = "macos"))]
            if crate::gif_picker::holds(id) {
               crate::gpui_shortcuts::press_after_input(b"g");
            }
            let _ = worker().send(id);
         }
      });
   }

   unsafe extern "C" fn detour(
      a0: usize,
      a1: usize,
      a2: usize,
      a3: usize,
      a4: usize,
   ) -> RawAnyElement {
      let orig = *ORIG.get().expect("the detour only runs once ORIG is set");
      // The emoji button's wrapper is named while the bar renders.
      let in_bar = IN_BAR.replace(true);
      #[cfg(any(x86_desktop, arm64_desktop))]
      let previous_field = super::input::FIELD_DRAWN.replace(false);
      #[cfg(any(x86_desktop, target_os = "macos"))]
      let previous_list = super::input::LIST_DRAWN.replace(false);
      #[cfg(any(x86_desktop, target_os = "macos"))]
      // SAFETY: these are the original arguments in the slots checked by view_notify.
      let previous_view = unsafe { scope_view([a0, a1, a2, a3, a4]) };
      // SAFETY: forwards every argument to the render.
      let mut out = unsafe { orig(a0, a1, a2, a3, a4) };
      #[cfg(any(x86_desktop, target_os = "macos"))]
      super::ACTIVE_VIEW.set(previous_view);
      IN_BAR.set(in_bar);
      #[cfg(any(x86_desktop, arm64_desktop))]
      if super::input::FIELD_DRAWN.replace(previous_field) && super::input::bar_draws_field() {
         // SAFETY: the render has released its child borrows. Its pane,
         // Window and Context stay live until this detour returns.
         unsafe { super::input::apply(a0, a1, a3, a4) };
      }
      #[cfg(any(x86_desktop, target_os = "macos"))]
      super::input::LIST_DRAWN.set(previous_list);
      let _ = panic::catch_unwind(AssertUnwindSafe(|| decorate(&raw mut out)));
      out
   }

   #[cfg(any(x86_desktop, target_os = "macos"))]
   unsafe fn scope_view(args: [usize; 5]) -> Option<crate::redraw::EntityId> {
      use crate::redraw;
      let Some((&window, &cx)) = redraw::composer_window()
         .and_then(|slot| Some((args.get(slot)?, args.get(slot + 1)?)))
         .filter(|&(_, &cx)| cx != 0)
      else {
         return super::ACTIVE_VIEW.replace(None);
      };
      // SAFETY: the locator verifies the hidden result slot, the Window,
      // and that this UI-thread render reads the App at the start of Context.
      let view = unsafe {
         let app = ptr::with_exposed_provenance::<*mut c_void>(cx).read();
         redraw::observe_app(app);
         redraw::read_current_view(ptr::with_exposed_provenance_mut::<c_void>(window))
      };
      super::ACTIVE_VIEW.replace(view)
   }

   /// Puts the plugin buttons in a row ahead of the element `sret` holds, on
   /// desktops without the `Div::id` hook.
   fn decorate(sret: *mut RawAnyElement) {
      // Where the buttons join the emoji button, the bar is left as is.
      if ORIG_ID.get().is_some() {
         return;
      }
      let buttons = BUTTONS.lock().unwrap_or_else(PoisonError::into_inner);
      if buttons.is_empty() {
         return;
      }
      let Some(mut row) = h_row(4.0, false) else {
         return;
      };
      for button in buttons.iter() {
         let variant = if button.tint.is_some() {
            BtnVariant::Primary
         } else {
            BtnVariant::Secondary
         };
         let id = format!("sunbird-composer-{}", button.id);
         if let Some(built) = build_raw_button(
            &id,
            &button.label,
            variant,
            BtnSize::Small,
            &raw const PRESS_VTBL,
            button.id,
         ) {
            row = push_raw_button(row, built);
         }
      }
      drop(buttons);
      let Some(mut bar) = raw_div() else {
         return;
      };
      // The bar fills its parent, so it shrinks to the width the buttons leave.
      style_div(&mut row, |style| style.length(style.at.size[0], W_FULL));
      style_div(&mut bar, |style| {
         style.length(style.at.size[0], W_FULL);
         style.length(style.at.min_size[0], gpui_px(0.0));
         style.float(style.at.flex_shrink, 1.0);
      });
      // SAFETY: moves the rendered element out of `sret`, which gets it back or
      // the row holding it.
      let mut orig = unsafe { ptr::read(sret) };
      if !push_any(&mut bar, &mut orig) {
         // SAFETY: puts back the element read above, which nothing took.
         unsafe { ptr::write(sret, orig) };
         return;
      }
      write_any(push_div(row, bar), sret);
   }

   static PRESS_VTBL: RcFnVtbl = RcFnVtbl {
      drop_in_place: ptr::null(),
      size:          size_of::<u64>(),
      align:         align_of::<u64>(),
      call_once:     press as *const c_void,
      call_mut:      press as *const c_void,
      call:          press as *const c_void,
      extra:         ptr::null(),
   };

   unsafe extern "C" fn press(
      id: *const u64,
      _event: *const c_void,
      _window: *mut c_void,
      _app: *mut c_void,
   ) {
      if id.is_null() {
         return;
      }
      // SAFETY: GPUI passes a pointer to the `u64` payload of the `Rc` that
      // `build_raw_button` allocated.
      let id = unsafe { *id };
      let _ = worker().send(id);
   }

   /// Both mouse presses and app-only shortcuts use this worker-side dispatch.
   pub(crate) fn activate(id: u64) {
      #[cfg(windows)]
      if crate::gpui::clients::handle_button(id) {
         return;
      }
      if id & OWNED != 0 {
         imports::pressed(id);
      } else if let Some(engine) = phoenix_runtime::engine() {
         js::ui::press_composer_button(&engine, id);
      }
   }

   fn worker() -> &'static mpsc::Sender<u64> {
      static WORKER: OnceLock<mpsc::Sender<u64>> = OnceLock::new();
      WORKER.get_or_init(|| {
         let (tx, rx) = mpsc::channel::<u64>();
         let _ = std::thread::Builder::new()
            .name("sunbird-composer".to_owned())
            .spawn(move || {
               while let Ok(id) = rx.recv() {
                  activate(id);
               }
            });
         tx
      })
   }

   #[cfg(test)]
   mod tests {
      use phoenix_runtime::AccountLayoutSpec;

      use super::{
         Account,
         AccountRow,
         AccountSizes,
         Button,
         InlineSpace,
         gpui_rems,
         parse_inline,
         parse_order,
         rank,
      };

      #[test]
      #[cfg(all(windows, x86_desktop))]
      fn panel_chords_only_target_distinct_enabled_actions_even_when_hidden() {
         let mut account = Account {
            buttons: vec![
               account_button(7, "hc-random-voice", true),
               account_button(8, "other", true),
            ],
            chords: halocord_paths::panel_chord::bindings("hc-random-voice=Alt+R,missing=Alt+T")
               .unwrap(),
            ..Default::default()
         };
         account.layout.hidden = vec!["hc-random-voice".into()];
         assert_eq!(account.shortcut_buttons().collect::<Vec<_>>(), [(
            "Alt+R", "hc-random-voice", 7
         )]);
         let mut revised = account_button(7, "hc-random-voice", true);
         revised.disabled = true;
         assert_eq!(super::upsert(&mut account.buttons, revised), Some(true));
         assert!(account.shortcut_buttons().next().is_none());
         account.buttons[0].disabled = false;
         account
            .buttons
            .push(account_button(9, "hc-random-voice", true));
         assert!(account.shortcut_buttons().next().is_none());
         account.buttons.retain(|button| button.id == 8);
         assert!(account.shortcut_buttons().next().is_none());
      }

      #[test]
      fn the_layout_orders_account_buttons() {
         let order = parse_order("above=1\norder=hc-random-voice, hc-solo-audio,\nchevrons=hide\n");
         assert_eq!(order, ["hc-random-voice", "hc-solo-audio"]);
         let mut row = ["other", "hc-solo-audio", "another", "hc-random-voice"];
         row.sort_by_key(|name| rank(&order, name));
         assert_eq!(row, [
            "hc-random-voice",
            "hc-solo-audio",
            "other",
            "another"
         ]);
      }

      #[test]
      fn panel_layout_sizes_turn_into_rems() {
         // Halo's old layout: 22px icons in 34px boxes, 10px apart.
         let layout = phoenix_runtime::AccountLayoutSpec {
            icon_size: Some(22.0),
            button_size: Some(34.0),
            gap: Some(10.0),
            radius: Some(8.0),
            ..Default::default()
         };
         let sizes = AccountSizes::of(&layout);
         assert_eq!(sizes, AccountSizes {
            icon:   1.375,
            pad:    0.375,
            gap:    0.625,
            radius: 0.5,
         });
         // A box smaller than its icon gets no padding, never a negative one.
         let small = phoenix_runtime::AccountLayoutSpec {
            icon_size: Some(28.0),
            button_size: Some(24.0),
            ..Default::default()
         };
         assert!(AccountSizes::of(&small).pad.abs() < f32::EPSILON);
         let plain = AccountSizes::of(&phoenix_runtime::AccountLayoutSpec::default());
         assert_eq!(plain, AccountSizes {
            icon:   1.25,
            pad:    0.375,
            gap:    0.5,
            radius: 0.5,
         });
      }

      #[test]
      fn no_order_line_keeps_the_mount_order() {
         assert!(parse_order("above=1\n").is_empty());
      }

      #[test]
      fn legacy_stereo_owner_preserves_the_first_position() {
         assert_eq!(
            parse_order("order=hc-stereo-mode, hc-fake-voice, hc-stereo-loader, hc-fake-voice"),
            ["hc-stereo-loader", "hc-fake-voice"]
         );
         assert_eq!(
            parse_inline("inline=hc-fake-voice, hc-stereo-loader, hc-stereo-mode"),
            ["hc-fake-voice", "hc-stereo-loader"]
         );
      }

      #[test]
      fn inline_selection_keeps_fake_voice_beside_mute_without_duplicate_buttons() {
         let inline = parse_inline("above=1\n");
         assert_eq!(inline, ["hc-fake-voice"]);
         let mut account = Account {
            buttons: vec![
               account_button(1, "hc-fake-voice", true),
               account_button(2, "hc-fake-voice", true),
               account_button(3, "other", true),
               account_button(4, "hidden", true),
            ],
            layout: AccountLayoutSpec {
               hidden: vec!["hidden".to_owned()],
               ..Default::default()
            },
            file_inline: inline,
            ..Default::default()
         };
         for split in [false, true] {
            account.file_above = split;
            account.refresh();
            let room = InlineSpace::new(Some(500.0), 0.0, 2.0, 0.5, Some(2.0), true);
            let rows: Vec<_> = account
               .rows(room)
               .map(|(row, button)| (row, button.id))
               .collect();
            let other = if split {
               AccountRow::Above
            } else {
               AccountRow::Inline
            };
            assert_eq!(rows, [
               (AccountRow::Inline, 1),
               (AccountRow::Inline, 2),
               (other, 3)
            ]);
         }
         assert!(parse_inline("above=1\ninline=\n").is_empty());
         assert_eq!(parse_inline("inline= hc-fake-voice, other ,"), [
            "hc-fake-voice",
            "other"
         ]);
      }

      fn account_button(id: u64, owner: &str, icon: bool) -> Button {
         Button {
            id,
            tag: 0,
            disabled: false,
            owner: owner.to_owned(),
            label: "Button".to_owned(),
            tint: None,
            background: None,
            icon: icon.then_some("icon"),
            active: false,
         }
      }

      #[test]
      fn individual_voice_actions_take_precedence_and_follow_tag_changes() {
         let mut account = Account {
            buttons: (1_u32..=6)
               .map(|tag| {
                  let mut b = account_button(u64::from(tag), "hc-fake-voice", true);
                  b.tag = tag;
                  b
               })
               .collect(),
            layout: AccountLayoutSpec {
               position: Some("all_top".into()),
               order: [
                  "hc-fake-voice.deafen",
                  "hc-fake-voice",
                  "hc-fake-voice.mute",
               ]
               .map(String::from)
               .to_vec(),
               hidden: vec!["hc-fake-voice.camera".into()],
               colorful: vec!["hc-fake-voice.mute".into()],
               ..Default::default()
            },
            file_inline: vec!["hc-fake-voice".into()],
            ..Default::default()
         };
         account.refresh();
         assert_eq!(account.visible, [
            (1, false),
            (3, false),
            (4, false),
            (5, false),
            (0, false)
         ]);
         assert!(account.buttons[0].listed(&account.layout.colorful));
         assert!(!account.buttons[1].listed(&account.layout.colorful));
         let mut peer = account_button(1, "hc-fake-voice", true);
         peer.tag = 3;
         assert_eq!(super::upsert(&mut account.buttons, peer), Some(true));
         account.refresh();
         assert_eq!(account.visible.len(), 4);
         account.layout.hidden = vec!["hc-fake-voice".into()];
         account.refresh();
         assert!(account.visible.is_empty());
      }

      #[test]
      fn a_reordered_mic_and_radar_keep_separate_colours_and_group_defaults() {
         let mut mic = account_button(5, "hc-better-user-tools", true);
         mic.tag = 1;
         let mut radar = account_button(1, "hc-better-user-tools", true);
         radar.tag = 2;
         let mut account = Account {
            buttons: vec![radar, account_button(8, "x", true), mic],
            file_order: vec!["hc-better-user-tools.radar".into()],
            ..Default::default()
         };
         account.apply(AccountLayoutSpec {
            order: vec!["hc-better-user-tools".into()],
            active_colours: "hc-better-user-tools=#FF0, hc-better-user-tools.mic=#123".into(),
            inactive_colours: "hc-better-user-tools.radar=#00AAFF".into(),
            ..Default::default()
         });
         assert_eq!(account.visible, [(2, true), (0, true), (1, true)]);
         assert_eq!(
            account.look(&account.buttons[0], 0.0).custom,
            Some(0xFF00_AAFF)
         );
         assert_eq!(account.look(&account.buttons[2], 0.0).custom, None);
         account.buttons[0].active = true;
         account.buttons[2].active = true;
         assert_eq!(
            account.look(&account.buttons[0], 0.0).custom,
            Some(0xFFFF_FF00)
         );
         assert_eq!(
            account.look(&account.buttons[2], 0.0).custom,
            Some(0xFF11_2233)
         );
         assert_eq!(super::contrasting_ink(0xFFFF_FF00), 0xFF00_0000);
         assert_eq!(super::contrasting_ink(0xFF11_2233), 0xFFFF_FFFF);
         account.apply(AccountLayoutSpec::default());
         assert_eq!(account.look(&account.buttons[2], 0.0).custom, None);
      }

      #[test]
      fn a_split_drawer_keeps_its_toggle_and_real_inline_buttons() {
         for mode in ["split_row", "split_grid2", "split_grid3", "split_grid4"] {
            let mut toggle = account_button(3, "hc-panel-layout", false);
            toggle.tag = 2;
            let mut account = Account {
               buttons: vec![
                  account_button(1, "inline", true),
                  account_button(2, "extra", true),
                  toggle,
                  account_button(4, "hc-panel-layout", true),
               ],
               file_inline: vec!["inline".into()],
               explicit_inline: true,
               ..Default::default()
            };
            let roomy = InlineSpace::new(Some(520.0), 0.0, 2.0, 0.5, Some(2.0), true);
            for closed in [false, true, false] {
               account.apply(AccountLayoutSpec {
                  position: Some(mode.into()),
                  hidden: vec!["hc-panel-layout".into()],
                  order: vec!["extra".into()],
                  plugins_collapsed: closed,
                  ..Default::default()
               });
               // The test process has no icon renderer. Supply its successful
               // result.
               account.buttons[2].icon = Some("chevron");
               let label = if closed {
                  "Show plugins"
               } else {
                  "Hide plugins"
               };
               assert_eq!(account.buttons[2].label, label);
               let cells = |space| {
                  account
                     .rows(space)
                     .map(|(r, b)| (r, b.id))
                     .collect::<Vec<_>>()
               };
               let mut expected = vec![(AccountRow::Inline, 3), (AccountRow::Inline, 1)];
               if !closed {
                  expected.insert(1, (AccountRow::Above, 2));
               }
               assert_eq!(cells(roomy), expected, "{mode}");
               let narrow = cells(InlineSpace::EMPTY);
               assert_eq!(narrow[0], (AccountRow::Above, 3));
               assert_eq!(narrow.len(), if closed { 1 } else { 3 });
            }
         }
      }

      #[test]
      fn an_unusable_or_removed_drawer_never_traps_the_user() {
         let mut toggle = account_button(2, "hc-panel-layout", false);
         toggle.tag = 2;
         let mut account = Account {
            buttons: vec![account_button(1, "other", true), toggle],
            ..Default::default()
         };
         let ids = |a: &Account| {
            a.rows(InlineSpace::EMPTY)
               .map(|(_, b)| b.id)
               .collect::<Vec<_>>()
         };
         for layout in ["default", "grid2", "all_top", "split_row"] {
            account.apply(AccountLayoutSpec {
               position: Some(layout.into()),
               plugins_collapsed: true,
               ..Default::default()
            });
            if layout == "split_row" {
               assert_eq!(ids(&account), [2]);
            } else {
               assert_eq!(ids(&account), [1]);
            }
         }
         account.buttons[1].disabled = true;
         account.refresh();
         assert_eq!(ids(&account), [1]);
         account.buttons.pop();
         account.refresh();
         assert_eq!(ids(&account), [1]);
      }

      #[test]
      fn split_positions_move_one_button_without_losing_legacy_file_defaults() {
         let mut mic = account_button(1, "hc-better-user-tools", true);
         mic.tag = 1;
         let mut radar = account_button(2, "hc-better-user-tools", true);
         radar.tag = 2;
         let mut account = Account {
            buttons: vec![mic, radar, account_button(3, "custom", true)],
            explicit_inline: true,
            file_inline: vec!["custom".into()],
            ..Default::default()
         };
         for mode in ["split_row", "split_grid2", "split_grid3", "split_grid4"] {
            account.apply(AccountLayoutSpec {
               position: Some(mode.into()),
               inline_buttons: "hc-better-user-tools".into(),
               above_buttons: "hc-better-user-tools.radar, custom".into(),
               ..Default::default()
            });
            assert_eq!(account.visible, [(0, true), (1, false), (2, false)]);
            account.apply(AccountLayoutSpec {
               position: Some(mode.into()),
               ..Default::default()
            });
            assert_eq!(account.visible, [(0, false), (1, false), (2, true)]);
         }
         account.apply(AccountLayoutSpec {
            position: Some("all_top".into()),
            inline_buttons: "hc-better-user-tools.mic".into(),
            ..Default::default()
         });
         assert!(account.visible.iter().all(|(_, inline)| !*inline));
      }

      #[test]
      fn explicit_split_beats_legacy_inline_default_but_honours_file_exceptions() {
         let mut account = Account {
            buttons: vec![account_button(1, "hc-fake-voice", true)],
            file_inline: parse_inline("above=1"),
            ..Default::default()
         };
         account.apply(AccountLayoutSpec {
            position: Some("split_grid2".into()),
            ..Default::default()
         });
         assert_eq!(account.visible, [(0, false)]);
         account.explicit_inline = true;
         account.refresh();
         assert_eq!(account.visible, [(0, true)]);
      }

      #[test]
      fn layouts_limit_width_and_leave_the_native_controls_alone() {
         let mut account = Account {
            explicit_inline: true,
            buttons: vec![
               account_button(1, "other", true),
               account_button(2, "hc-fake-voice", true),
            ],
            file_inline: vec!["hc-fake-voice".into()],
            ..Default::default()
         };
         let sizes = AccountSizes::of(&account.layout);
         for (mode, width) in [
            ("grid2", Some(4.5)),
            ("grid3", Some(7.0)),
            ("vertical", Some(2.0)),
            ("split_grid2", Some(4.5)),
            ("split_grid3", Some(7.0)),
            ("split_grid4", Some(9.5)),
            ("all_top", None),
            ("split_row", None),
            ("default", None),
            ("hidden", None),
         ] {
            account.layout.position = Some(mode.into());
            account.refresh();
            assert_eq!(sizes.grid_width(Some(mode)), width, "{mode}");
            match mode {
               "hidden" => assert!(account.visible.is_empty()),
               "default" => assert_eq!(account.visible, [(0, true), (1, true)]),
               _ if mode.starts_with("split_") => {
                  assert_eq!(account.visible, [(0, false), (1, true)])
               },
               _ => assert_eq!(account.visible, [(0, false), (1, false)]),
            }
         }
      }

      #[test]
      fn secondary_button_and_missing_mouse_events_are_ignored() {
         use crate::gpui::left_press;
         let mut event = [0_u8; 32];
         // SAFETY: the buffer covers the mouse button byte. Null is explicitly
         // accepted.
         unsafe {
            assert!(!left_press(std::ptr::null()));
            for byte in [0, 1, 3, 4, u8::MAX] {
               event[0x10] = byte;
               assert!(!left_press(event.as_ptr()));
            }
            event[0x10] = 2;
            assert!(left_press(event.as_ptr()));
         }
      }

      #[test]
      fn crowded_panel_wraps_every_extra_action_in_layout_order() {
         let mut account = Account {
            buttons: vec![
               account_button(1, "camera", true),
               account_button(2, "hc-fake-voice", true),
               account_button(3, "hc-fake-voice", true),
               account_button(4, "label-only", false),
            ],
            layout: AccountLayoutSpec {
               order: vec!["label-only".to_owned(), "hc-fake-voice".to_owned()],
               ..Default::default()
            },
            ..Default::default()
         };
         account
            .buttons
            .extend((5..=16).map(|id| account_button(id, "other", true)));
         account.refresh();

         let room = InlineSpace::new(Some(280.0), 0.0, 2.0, 0.5, Some(2.0), true);
         let (inline, above): (Vec<_>, Vec<_>) = account
            .rows(room)
            .partition(|(row, _)| *row == AccountRow::Inline);
         let ids =
            |rows: Vec<(_, &Button)>| rows.into_iter().map(|(_, b)| b.id).collect::<Vec<_>>();
         assert_eq!(ids(inline), [2, 3]);
         assert_eq!(
            ids(above),
            [4, 1].into_iter().chain(5..=16).collect::<Vec<_>>()
         );
      }

      #[test]
      fn panel_editor_lists_each_nonempty_owner_even_when_hidden() {
         let mut account = Account {
            buttons: vec![
               account_button(1, "hidden", true),
               account_button(2, "fake-voice", true),
               account_button(3, "fake-voice", true),
               account_button(4, "", true),
            ],
            layout: AccountLayoutSpec {
               hidden: vec!["hidden".to_owned()],
               ..Default::default()
            },
            ..Default::default()
         };
         account.refresh();
         assert_eq!(account.owners(), ["hidden", "fake-voice", "fake-voice"]);
         assert_eq!(account.button_ids(), ["fake-voice", "fake-voice", "hidden"]);
      }

      #[test]
      fn recording_and_clipping_are_independent_layout_actions() {
         let mut button = account_button(1, "hc-halo-clips", true);
         let hidden = ["hc-halo-clips.record".to_owned()];
         button.tag = 1;
         assert_eq!(button.layout_key(), Some("hc-halo-clips.clip"));
         assert!(!button.listed(&hidden));
         button.tag = 2;
         assert_eq!(button.layout_key(), Some("hc-halo-clips.record"));
         assert!(button.listed(&hidden));
         assert!(button.listed(&["hc-halo-clips".to_owned()]));
      }

      #[test]
      fn panel_inventory_uses_individual_action_keys_and_ignores_the_drawer() {
         let mut mute = account_button(1, "hc-fake-voice", true);
         mute.tag = 1;
         let mut deaf = account_button(2, "hc-fake-voice", true);
         deaf.tag = 2;
         let mut drawer = account_button(3, "hc-panel-layout", true);
         drawer.tag = 2;
         let mut account = Account {
            buttons: vec![
               mute,
               drawer,
               deaf,
               account_button(4, "untrusted\nbad", true),
            ],
            layout: AccountLayoutSpec {
               position: Some("split_row".to_owned()),
               hidden: vec!["hc-fake-voice.mute".to_owned()],
               ..Default::default()
            },
            ..Default::default()
         };
         account.refresh();
         assert_eq!(account.button_ids(), [
            "hc-fake-voice.deafen",
            "hc-fake-voice.mute"
         ]);
         assert_eq!(account.owners(), ["hc-fake-voice", "hc-fake-voice"]);
      }

      #[test]
      fn one_inline_icon_uses_the_voice_gap_even_without_a_sibling() {
         let sizes = AccountSizes::of(&AccountLayoutSpec {
            gap: Some(6.0),
            ..Default::default()
         });
         assert_eq!(sizes.native_side(), Some(2.0));
         assert_eq!(sizes.gap_length(), gpui_rems(0.375));
         assert_eq!(
            AccountRow::Inline.trailing_gap(&sizes),
            Some(sizes.gap_length())
         );
         assert_eq!(AccountRow::Above.trailing_gap(&sizes), None);
      }

      #[test]
      fn multiple_inline_icons_keep_even_pitch_at_fractional_dpi_and_zoom() {
         let sizes = AccountSizes::of(&AccountLayoutSpec {
            icon_size: Some(22.0),
            button_size: Some(34.0),
            gap: Some(10.0),
            ..Default::default()
         });
         for (dpi, discord_zoom) in [(1.0, 1.0), (1.25, 1.0), (1.5, 0.8), (1.5, 1.25), (2.0, 1.0)] {
            let rem = 16.0 * dpi * discord_zoom;
            let pixels = |length: u64| {
               assert_eq!(
                  length & 0xFFFF_FFFF,
                  1,
                  "GPUI must scale this length in rems"
               );
               f32::from_bits((length >> 32) as u32) * rem
            };
            let icon = pixels(gpui_rems(sizes.icon));
            let pad = pixels(gpui_rems(sizes.pad));
            let plugin_side = pad.mul_add(2.0, icon);
            let native_side = pixels(gpui_rems(sizes.native_side().unwrap()));
            let gap = pixels(sizes.gap_length());
            let leading_gap = pixels(AccountRow::Inline.trailing_gap(&sizes).unwrap());
            let fake_mute = plugin_side / 2.0;
            let fake_deafen = fake_mute + plugin_side + gap;
            let mute = 2.0 * plugin_side + gap + leading_gap + native_side / 2.0;
            let deafen = mute + native_side + gap;
            let expected = 44.0 * dpi * discord_zoom;
            for pitch in [fake_deafen - fake_mute, mute - fake_deafen, deafen - mute] {
               assert!((pitch - expected).abs() < 0.001);
            }
         }
      }

      #[test]
      fn a_tiny_plugin_box_does_not_clip_the_native_icons() {
         let sizes = AccountSizes::of(&AccountLayoutSpec {
            icon_size: Some(10.0),
            button_size: Some(14.0),
            ..Default::default()
         });
         assert_eq!(sizes.native_side(), None);
      }
   }
}
