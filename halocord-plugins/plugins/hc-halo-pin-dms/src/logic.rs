//! The pinned DMs list, how it is saved, and the `/pinned` answer, with no
//! Sunbird calls, so it tests on the host.

/// The storage key for `account`'s pins.
#[must_use]
pub fn key(account: u64) -> String {
   format!("pins:{account}")
}

#[must_use]
pub fn dm_key(channel: u64) -> String {
   format!("{:020}:{channel:020}", 0)
}

/// Pinned DM channel ids from saved JSON, an array of id strings or numbers, in pin order,
/// without repeats. Anything else reads as no pins.
#[must_use]
pub fn parse_pins(json: &str) -> Vec<u64> {
   let inner = json.trim().strip_prefix('[').and_then(|rest| rest.strip_suffix(']')).unwrap_or("");
   let mut pins = Vec::new();
   for item in inner.split(',') {
      let item = item.trim().trim_matches('"');
      if let Ok(id) = item.parse::<u64>()
         && id > 0
         && !pins.contains(&id)
      {
         pins.push(id);
      }
   }
   pins
}

/// `pins` as saved JSON: an array of id strings, as Discord writes ids.
#[must_use]
pub fn pins_json(pins: &[u64]) -> String {
   let items: Vec<String> = pins.iter().map(|id| format!("\"{id}\"")).collect();
   format!("[{}]", items.join(","))
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pins {
   pub uncategorised: Vec<u64>,
   pub categories: Vec<Category>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Category {
   pub name: String,
   pub pins: Vec<u64>,
   pub collapsed: bool,
}

/// Each registration gets a fresh tag. A delayed click must never be resolved
/// against another account's groups or a reordered list.
#[derive(Default)]
pub struct Destinations {
   pub tag: u32,
   pub names: Vec<String>,
   account: Option<u64>,
}

impl Destinations {
   pub fn rebuild(&mut self, account: Option<u64>, pins: &Pins) {
      self.tag = self.tag.wrapping_add(1).max(100);
      self.account = account;
      self.names.clear();
      if account.is_some() && !pins.categories.is_empty() {
         self.names.extend(pins.categories.iter().map(|group| group.name.clone()));
         self.names.push("Uncategorised".to_owned());
      }
   }

   #[must_use]
   pub fn resolve(&self, tag: u32, account: u64, index: u32) -> Option<&str> {
      if tag != self.tag || self.account != Some(account) {
         return None;
      }
      self.names.get(index as usize).map(String::as_str)
   }
}

impl Pins {
   #[must_use]
   pub fn to_json(&self) -> String {
      let categories = self.categories.iter().map(|category| {
         // Names admitted by Pins contain no control characters.
         let name = category.name.replace('\\', "\\\\").replace('"', "\\\"");
         format!(
            r#"{{"name":"{name}","collapsed":{},"pins":{}}}"#,
            category.collapsed, pins_json(&category.pins),
         )
      }).collect::<Vec<_>>().join(",");
      format!(r#"{{"uncategorised":{},"categories":[{categories}]}}"#, pins_json(&self.uncategorised))
   }

   #[must_use]
   pub fn category(&self, name: &str) -> Option<usize> {
      let name = name.trim().to_lowercase();
      self.categories.iter().position(|category| category.name.to_lowercase() == name)
   }

   #[must_use]
   pub fn group(&self, channel: u64) -> Option<&[u64]> {
      if self.uncategorised.contains(&channel) {
         return Some(&self.uncategorised);
      }
      self.categories.iter().find(|group| group.pins.contains(&channel))
         .map(|group| group.pins.as_slice())
   }

   pub fn change(&mut self, channel: u64, action: PinAction) -> bool {
      if let Some(group) = self.categories.iter_mut().find(|group| group.pins.contains(&channel)) {
         return action.apply(&mut group.pins, channel);
      }
      action.apply(&mut self.uncategorised, channel)
   }

   /// An existing pin moves to its new category, while an unpinned DM is added there.
   pub fn assign(&mut self, channel: u64, category: Option<usize>) -> bool {
      let target = match category {
         Some(index) => match self.categories.get(index) {
            Some(category) => &category.pins,
            None => return false,
         },
         None => &self.uncategorised,
      };
      if target.contains(&channel) {
         return false;
      }
      self.change(channel, PinAction::Unpin);
      match category {
         Some(index) => self.categories[index].pins.push(channel),
         None => self.uncategorised.push(channel),
      }
      true
   }

   pub fn add_category(&mut self, name: &str) -> Result<(), &'static str> {
      let name = self.new_name(name)?;
      self.categories.push(Category { name, pins: Vec::new(), collapsed: false });
      Ok(())
   }

   pub fn rename_category(&mut self, index: usize, name: &str) -> Result<(), &'static str> {
      let name = if self.category(name) == Some(index) {
         name.trim().to_owned()
      } else {
         self.new_name(name)?
      };
      self.categories[index].name = name;
      Ok(())
   }

   fn new_name(&self, name: &str) -> Result<String, &'static str> {
      let name = name.trim();
      if name.is_empty() || name.chars().count() > 50 || name.chars().any(char::is_control) {
         return Err("Use a category name with 1 to 50 characters on one line.");
      }
      if self.category(name).is_some() || name.eq_ignore_ascii_case("Uncategorised") {
         return Err("That category name is already in use.");
      }
      Ok(name.to_owned())
   }
}

pub fn move_item<T>(items: &mut [T], index: usize, direction: isize) -> bool {
   let Some(next) = index.checked_add_signed(direction).filter(|&next| next < items.len()) else {
      return false;
   };
   items.swap(index, next);
   true
}

#[must_use]
pub fn ordered(pins: &[u64], recent: bool, last_message: impl Fn(u64) -> Option<u64>) -> Vec<u64> {
   let mut pins = pins.to_vec();
   if recent {
      pins.sort_by_cached_key(|&channel| std::cmp::Reverse(last_message(channel)));
   }
   pins
}

/// Adds `channel` at the end of `pins`. False when it was pinned already.
pub fn pin(pins: &mut Vec<u64>, channel: u64) -> bool {
   if pins.contains(&channel) {
      return false;
   }
   pins.push(channel);
   true
}

/// Takes `channel` out of `pins`. False when it was not pinned.
pub fn unpin(pins: &mut Vec<u64>, channel: u64) -> bool {
   let before = pins.len();
   pins.retain(|pinned| *pinned != channel);
   pins.len() != before
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PinAction {
   Pin,
   Unpin,
   Up,
   Down,
}

impl PinAction {
   #[must_use]
   pub fn parse(action: &str) -> Option<Self> {
      match action.trim().to_ascii_lowercase().as_str() {
         "pin" => Some(Self::Pin),
         "unpin" => Some(Self::Unpin),
         "up" => Some(Self::Up),
         "down" => Some(Self::Down),
         _ => None,
      }
   }

   #[must_use]
   pub fn available(self, pins: &[u64], channel: u64) -> bool {
      let index = pins.iter().position(|&id| id == channel);
      match self {
         Self::Pin => index.is_none(),
         Self::Unpin => index.is_some(),
         Self::Up => index.is_some_and(|index| index > 0),
         Self::Down => index.is_some_and(|index| index + 1 < pins.len()),
      }
   }

   pub fn apply(self, pins: &mut Vec<u64>, channel: u64) -> bool {
      let direction = match self {
         Self::Pin => return pin(pins, channel),
         Self::Unpin => return unpin(pins, channel),
         Self::Up => -1,
         Self::Down => 1,
      };
      let Some(index) = pins.iter().position(|&id| id == channel) else { return false };
      move_item(pins, index, direction)
   }
}

#[must_use]
pub fn is_dm(kind: Option<u64>) -> bool {
   matches!(kind, Some(1 | 3))
}

/// What `/pinned` knows of one pinned DM.
#[derive(Clone)]
pub struct Entry {
   pub channel: u64,
   /// The other person in a one-to-one DM.
   pub user:    Option<u64>,
   /// A group DM's name, when it has one.
   pub name:    Option<String>,
   pub last_message: Option<u64>,
}

impl Entry {
   #[must_use]
   pub fn label(&self) -> &str {
      self.name.as_deref().map(str::trim).filter(|name| !name.is_empty())
         .unwrap_or(if self.user.is_some() { "Direct message" } else { "Group DM" })
   }
}

pub struct Group<'a> {
   pub name: &'a str,
   pub collapsed: bool,
   pub entries: Vec<&'a Entry>,
}

impl Group<'_> {
   pub fn visible(&self, selected: Option<u64>) -> impl Iterator<Item = &Entry> {
      self.entries.iter().copied().filter(move |entry| !self.collapsed || selected == Some(entry.channel))
   }
}

/// The `/pinned` answer: a heading per category and a link per visible pin.
#[must_use]
pub fn reply(groups: &[Group<'_>]) -> String {
   if groups.is_empty() {
      return "No pinned DMs yet. Right-click someone you have a DM with and pick Pin DM.".to_owned();
   }
   let mut lines = vec!["📌 Pinned DMs".to_owned()];
   for group in groups {
      let suffix = if group.collapsed { ", collapsed" } else { "" };
      lines.push(format!("{} ({}{suffix})", group.name, group.entries.len()));
      for entry in group.visible(None) {
         let who = entry.user.map_or_else(|| entry.label().to_owned(), |user| format!("<@{user}>"));
         lines.push(format!("{who}: https://discord.com/channels/@me/{}", entry.channel));
      }
   }
   lines.join("\n")
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn a_category_click_belongs_to_one_account_and_one_menu() {
      let mut pins = Pins::default();
      let mut menu = Destinations::default();
      menu.rebuild(Some(10), &pins);
      assert!(menu.names.is_empty());
      pins.add_category("Games").unwrap();
      pins.add_category("Work").unwrap();
      menu.rebuild(Some(10), &pins);
      let old = menu.tag;
      assert_eq!(menu.resolve(old, 10, 0), Some("Games"));
      assert_eq!(menu.resolve(old, 10, 2), Some("Uncategorised"));
      assert_eq!(menu.resolve(old, 10, 3), None);
      assert_eq!(menu.resolve(old, 11, 0), None);
      pins.categories.swap(0, 1);
      menu.rebuild(Some(10), &pins);
      assert_eq!(menu.resolve(old, 10, 0), None);
      assert_eq!(menu.resolve(menu.tag, 10, 0), Some("Work"));
      menu.rebuild(None, &pins);
      assert!(menu.names.is_empty());
   }

   #[test]
   fn saved_pins_round_trip() {
      let pins = vec![30, 10, 20];
      assert_eq!(pins_json(&pins), r#"["30","10","20"]"#);
      assert_eq!(parse_pins(&pins_json(&pins)), pins);
      assert_eq!(parse_pins(r#"[ "5", 6, "5", "x", 0 ]"#), vec![5, 6]);
      assert!(parse_pins("null").is_empty());
      assert!(parse_pins("[]").is_empty());
      assert_eq!(key(7), "pins:7");
      assert_eq!(dm_key(22), "00000000000000000000:00000000000000000022");
   }

   #[test]
   fn pin_and_unpin_keep_order() {
      let mut pins = vec![1, 2];
      assert!(pin(&mut pins, 3));
      assert!(!pin(&mut pins, 2));
      assert_eq!(pins, vec![1, 2, 3]);
      assert!(unpin(&mut pins, 2));
      assert!(!unpin(&mut pins, 9));
      assert_eq!(pins, vec![1, 3]);
   }

   #[test]
   fn manual_order_moves_one_place_and_persists() {
      let mut pins = vec![11, 22, 33];
      assert!(!PinAction::Up.available(&pins, 11));
      assert!(!PinAction::Up.apply(&mut pins, 11));
      assert!(!PinAction::Down.available(&pins, 33));
      assert!(!PinAction::Down.apply(&mut pins, 33));
      assert!(!PinAction::Up.apply(&mut pins, 44));
      assert!(PinAction::Up.available(&pins, 22));
      assert!(PinAction::Up.apply(&mut pins, 22));
      assert_eq!(pins, vec![22, 11, 33]);
      assert!(PinAction::Down.available(&pins, 11));
      assert!(PinAction::Down.apply(&mut pins, 11));
      assert_eq!(parse_pins(&pins_json(&pins)), vec![22, 33, 11]);
   }

   #[test]
   fn command_can_pin_and_unpin_a_group_dm() {
      assert!(is_dm(Some(1)));
      assert!(is_dm(Some(3)));
      assert!(!is_dm(Some(0)));
      assert!(!is_dm(Some(2)));
      assert!(!is_dm(None));

      let mut pins = vec![11];
      let pin_group = PinAction::parse(" Pin ").unwrap();
      assert!(pin_group.available(&pins, 22));
      assert!(pin_group.apply(&mut pins, 22));
      assert!(!pin_group.available(&pins, 22));
      assert!(!pin_group.apply(&mut pins, 22));
      let unpin_group = PinAction::parse("unpin").unwrap();
      assert!(unpin_group.available(&pins, 22));
      assert!(unpin_group.apply(&mut pins, 22));
      assert_eq!(pins, vec![11]);
      assert!(PinAction::parse("remove").is_none());
   }

   #[test]
   fn reply_lists_links() {
      let entries = [
         Entry { channel: 11, user: Some(5), name: None, last_message: None },
         Entry { channel: 12, user: None, name: Some("Squad".to_owned()), last_message: None },
         Entry { channel: 13, user: None, name: None, last_message: None },
      ];
      let groups = [
         Group { name: "Friends", collapsed: false, entries: entries[..2].iter().collect() },
         Group { name: "Other", collapsed: true, entries: vec![&entries[2]] },
      ];
      assert_eq!(
         reply(&groups),
         "📌 Pinned DMs\nFriends (2)\n<@5>: https://discord.com/channels/@me/11\nSquad: https://discord.com/channels/@me/12\nOther (1, collapsed)"
      );
      assert!(groups[1].visible(None).next().is_none());
      assert_eq!(groups[1].visible(Some(13)).next().map(|entry| entry.channel), Some(13));
      assert!(reply(&[]).starts_with("No pinned DMs"));
   }

   #[test]
   fn category_storage_escapes_names_and_keeps_order_and_collapse_state() {
      let mut pins = Pins { uncategorised: vec![5], ..Pins::default() };
      pins.add_category(r#"The "team" \ mates"#).unwrap();
      pins.assign(7, Some(0));
      pins.assign(6, Some(0));
      pins.categories[0].collapsed = true;
      assert_eq!(
         pins.to_json(),
         r#"{"uncategorised":["5"],"categories":[{"name":"The \"team\" \\ mates","collapsed":true,"pins":["7","6"]}]}"#,
      );
   }

   #[test]
   fn category_assignment_moves_pins_without_duplicates() {
      let mut pins = Pins { uncategorised: vec![7, 13], ..Pins::default() };
      pins.add_category("Friends").unwrap();
      pins.add_category("Games").unwrap();
      assert!(pins.assign(13, Some(0)));
      assert!(pins.assign(29, Some(0)));
      assert!(!pins.assign(13, Some(0)));
      assert!(!pins.assign(13, Some(8)));
      assert!(pins.change(29, PinAction::Up));
      assert!(!pins.change(29, PinAction::Up));
      assert_eq!(pins.group(13), Some(&[29, 13][..]));
      assert!(pins.assign(13, Some(1)));
      assert_eq!(pins.categories[0].pins, vec![29]);
      assert!(pins.assign(13, None));
      assert_eq!(pins.uncategorised, vec![7, 13]);
      assert!(pins.categories[1].pins.is_empty());
      assert!(pins.change(29, PinAction::Unpin));
      assert!(pins.group(29).is_none());
   }

   #[test]
   fn category_names_and_order_are_independent_of_pin_order() {
      let mut pins = Pins::default();
      pins.add_category("Friends").unwrap();
      pins.add_category("Games").unwrap();
      assert!(pins.add_category(" Friends ").is_err());
      assert!(pins.add_category("Uncategorised").is_err());
      assert!(pins.add_category("Line\nbreak").is_err());
      assert!(pins.rename_category(0, "games").is_err());
      pins.rename_category(0, "FRIENDS").unwrap();
      assert_eq!(pins.category(" friends "), Some(0));
      pins.assign(7, Some(0));
      assert!(!move_item(&mut pins.categories, 0, -1));
      assert!(move_item(&mut pins.categories, 0, 1));
      assert_eq!(pins.categories[1].name, "FRIENDS");
      assert_eq!(pins.categories[1].pins, vec![7]);
   }

   #[test]
   fn recent_sort_preserves_custom_order_for_ties_and_missing_channels() {
      let pins = [5, 2, 4, 8, 10];
      let last_message = |id| match id {
         2 | 8 => Some(2),
         4 => Some(10),
         _ => None,
      };
      assert_eq!(ordered(&pins, true, last_message), [4, 2, 8, 5, 10]);
      assert_eq!(ordered(&pins, false, last_message), pins);
   }
}
