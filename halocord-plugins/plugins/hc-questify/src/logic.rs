//! Sorting, status and text rules, free of the client so they can be tested.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
   Unclaimed,
   Claimed,
   Ignored,
   Expired,
}

impl Status {
   const ALL: [Self; 4] = [Self::Unclaimed, Self::Claimed, Self::Ignored, Self::Expired];

   const fn name(self) -> &'static str {
      match self {
         Self::Unclaimed => "unclaimed",
         Self::Claimed => "claimed",
         Self::Ignored => "ignored",
         Self::Expired => "expired",
      }
   }
}

/// What sorting needs to know of a quest. Times are Discord's own text, all in
/// UTC and one format, so their first 19 letters compare in time order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Card {
   pub id:        u64,
   pub starts:    String,
   pub expires:   String,
   pub claimed:   Option<String>,
   pub completed: bool,
}

/// `YYYY-MM-DDTHH:MM:SS` of a Discord time, dropping the fraction and zone.
fn moment(time: &str) -> &str {
   time.get(..19).unwrap_or(time)
}

#[must_use]
pub fn status(card: &Card, ignored: &[u64], now: &str) -> Status {
   let expired = moment(&card.expires) < moment(now);
   if card.claimed.is_some() {
      Status::Claimed
   } else if ignored.contains(&card.id) && (!expired || card.completed) {
      Status::Ignored
   } else if card.completed || !expired {
      Status::Unclaimed
   } else {
      Status::Expired
   }
}

/// The groups in the order typed, with any left out added at the end.
#[must_use]
pub fn order(text: &str) -> Vec<Status> {
   let mut order = Vec::with_capacity(4);
   let typed = text
      .split([',', ' ', '\n'])
      .filter_map(|word| Status::ALL.into_iter().find(|status| status.name().eq_ignore_ascii_case(word)));
   for status in typed.chain(Status::ALL) {
      if !order.contains(&status) {
         order.push(status);
      }
   }
   order
}

/// Compares two quests by one of the original's choices, like `Expiring ASC`.
fn compare(choice: &str, a: &Card, b: &Card) -> std::cmp::Ordering {
   let (field, way) = choice.split_once(' ').unwrap_or((choice, "ASC"));
   let key = |card: &Card| -> String {
      let time = match field {
         "Recent" => card.starts.as_str(),
         "Claimed" => card.claimed.as_deref().unwrap_or(""),
         _ => card.expires.as_str(),
      };
      moment(time).to_owned()
   };
   let found = key(a).cmp(&key(b));
   if way == "DESC" { found.reverse() } else { found }
}

/// How each group sorts, in `Status::ALL` order.
pub struct Sorts {
   pub unclaimed: String,
   pub claimed:   String,
   pub ignored:   String,
   pub expired:   String,
}

impl Sorts {
   fn of(&self, status: Status) -> &str {
      match status {
         Status::Unclaimed => &self.unclaimed,
         Status::Claimed => &self.claimed,
         Status::Ignored => &self.ignored,
         Status::Expired => &self.expired,
      }
   }
}

/// The places of the quests to show, in the order to show them.
#[must_use]
pub fn arrange(cards: &[(Card, Status)], order: &[Status], hidden: &[Status], sorts: &Sorts) -> Vec<usize> {
   let mut shown = Vec::with_capacity(cards.len());
   for &group in order.iter().filter(|group| !hidden.contains(group)) {
      let mut places: Vec<usize> = (0..cards.len()).filter(|&at| cards[at].1 == group).collect();
      places.sort_by(|&a, &b| {
         let (a, b) = (&cards[a].0, &cards[b].0);
         // Quests ready to claim come after the ones still to do.
         let done = if group == Status::Unclaimed { a.completed.cmp(&b.completed) } else { std::cmp::Ordering::Equal };
         done.then_with(|| compare(sorts.of(group), a, b))
      });
      shown.extend(places);
   }
   shown
}

/// Ids typed or saved as a list, in any separator.
#[must_use]
pub fn ids(text: &str) -> Vec<u64> {
   text.split(|letter: char| !letter.is_ascii_digit()).filter_map(|id| id.parse().ok()).collect()
}

#[must_use]
pub fn id_text(ids: &[u64]) -> String {
   ids.iter().map(u64::to_string).collect::<Vec<_>>().join(", ")
}

/// `#RRGGBB` as `(red, green, blue)`. None for anything else, which leaves the
/// tile in Discord's own colours.
#[must_use]
pub fn colour(text: &str) -> Option<(u8, u8, u8)> {
   let hex = text.trim().trim_start_matches('#');
   if hex.len() != 6 {
      return None;
   }
   let all = u32::from_str_radix(hex, 16).ok()?;
   let [_, red, green, blue] = all.to_be_bytes();
   Some((red, green, blue))
}

/// The tile's two colours for one status colour: the colour, and the darker end
/// its gradient runs to.
#[must_use]
pub fn gradient(colour: (u8, u8, u8), style: &str) -> (String, String) {
   let shade = |part: u8, percent: u16| u8::try_from(u16::from(part) * percent / 100).unwrap_or(u8::MAX);
   let hex = |percent: u16| {
      let (red, green, blue) = colour;
      format!("#{:02X}{:02X}{:02X}", shade(red, percent), shade(green, percent), shade(blue, percent))
   };
   let end = match style {
      "black" => "#000000".to_owned(),
      "hide" => hex(100),
      "default" => hex(70),
      _ => hex(40),
   };
   (hex(100), end)
}

#[cfg(test)]
mod tests {
   use super::*;

   const NOW: &str = "2026-12-18T06:00:00.000000+00:00";

   fn card(id: u64, expires: &str) -> Card {
      Card {
         id,
         starts: format!("2026-12-0{id}T00:00:00+00:00"),
         expires: expires.to_owned(),
         claimed: None,
         completed: false,
      }
   }

   #[test]
   fn status_follows_the_original() {
      let live = card(1, "2026-12-20T00:00:00+00:00");
      let gone = card(2, "2026-12-10T00:00:00+00:00");
      assert_eq!(status(&live, &[], NOW), Status::Unclaimed);
      assert_eq!(status(&live, &[1], NOW), Status::Ignored);
      assert_eq!(status(&gone, &[], NOW), Status::Expired);
      assert_eq!(status(&gone, &[2], NOW), Status::Expired);
      let done = Card { completed: true, ..gone };
      assert_eq!(status(&done, &[], NOW), Status::Unclaimed);
      assert_eq!(status(&done, &[2], NOW), Status::Ignored);
      let claimed = Card { claimed: Some(NOW.to_owned()), ..done };
      assert_eq!(status(&claimed, &[2], NOW), Status::Claimed);
   }

   #[test]
   fn order_keeps_every_group() {
      assert_eq!(order(""), Status::ALL);
      assert_eq!(order("EXPIRED, claimed, nonsense, expired"), [
         Status::Expired,
         Status::Claimed,
         Status::Unclaimed,
         Status::Ignored
      ]);
   }

   #[test]
   fn arranges_groups_and_sorts_inside_them() {
      let soon = card(1, "2026-12-19T00:00:00+00:00");
      let later = card(2, "2026-12-30T00:00:00+00:00");
      let ready = Card { completed: true, ..card(3, "2026-12-18T12:00:00+00:00") };
      let old = card(4, "2026-12-01T00:00:00+00:00");
      let cards = [
         (old, Status::Expired),
         (ready, Status::Unclaimed),
         (later, Status::Unclaimed),
         (soon, Status::Unclaimed),
      ];
      let mut sorts = Sorts {
         unclaimed: "Expiring ASC".to_owned(),
         claimed:   "Claimed DESC".to_owned(),
         ignored:   "Recent DESC".to_owned(),
         expired:   "Expiring DESC".to_owned(),
      };
      assert_eq!(arrange(&cards, &order(""), &[], &sorts), [3, 2, 1, 0]);
      assert_eq!(arrange(&cards, &order("expired"), &[], &sorts), [0, 3, 2, 1]);
      assert_eq!(arrange(&cards, &order(""), &[Status::Expired], &sorts), [3, 2, 1]);
      sorts.unclaimed = "Recent DESC".to_owned();
      assert_eq!(arrange(&cards, &order(""), &[], &sorts), [2, 3, 1, 0]);
   }

   #[test]
   fn id_lists_read_back() {
      assert_eq!(ids("12, 34\n56"), [12, 34, 56]);
      assert_eq!(ids(&id_text(&[7, 8])), [7, 8]);
      assert!(ids("").is_empty());
   }

   #[test]
   fn colours() {
      assert_eq!(colour("#2B5E7F"), Some((0x2B, 0x5E, 0x7F)));
      assert_eq!(colour(""), None);
      assert_eq!(colour("blue"), None);
      assert_eq!(gradient((100, 200, 50), "intense"), ("#64C832".to_owned(), "#285014".to_owned()));
      assert_eq!(gradient((100, 200, 50), "black").1, "#000000");
      assert_eq!(gradient((100, 200, 50), "hide").1, "#64C832");
   }
}
