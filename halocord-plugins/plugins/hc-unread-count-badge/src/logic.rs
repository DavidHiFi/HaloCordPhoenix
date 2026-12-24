use std::collections::{
   HashMap,
   HashSet,
};

/// How many unread messages a channel has, as far as the plugin knows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Count {
   /// `more` when a read stopped at its limit, so there are at least `n`.
   Known { n: u32, more: bool },
   /// Unread from before Discord started, with a read on the way.
   Asked,
   /// Unread from before Discord started, not counted yet.
   Unknown,
}

/// Read markers and the newest message per channel, which Discord's
/// ReadStateStore keeps.
#[derive(Default)]
pub struct Unread {
   read:   HashMap<u64, u64>,
   latest: HashMap<u64, u64>,
   counts: HashMap<u64, Count>,
}

impl Unread {
   pub fn clear(&mut self) {
      self.read.clear();
      self.latest.clear();
      self.counts.clear();
   }

   /// Where you have read `channel` up to.
   pub fn mark_read(&mut self, channel: u64, message: u64) {
      let latest = self.latest.get(&channel).copied().unwrap_or(0);
      self.read.insert(channel, message);
      if message >= latest {
         self.counts.insert(channel, Count::Known {
            n:    0,
            more: false,
         });
      } else {
         self.counts.insert(channel, Count::Unknown);
      }
   }

   /// The newest message `channel` had when the plugin learnt of it.
   pub fn seen_latest(&mut self, channel: u64, message: u64) {
      let latest = self.latest.entry(channel).or_insert(0);
      if message <= *latest {
         return;
      }
      *latest = message;
      // A channel with no read marker has never been opened, which Discord
      // shows as read.
      let state = match self.read.get(&channel) {
         Some(&read) if read < message => Count::Unknown,
         _ => {
            Count::Known {
               n:    0,
               more: false,
            }
         },
      };
      if self.counts.get(&channel) != Some(&Count::Asked) {
         self.counts.insert(channel, state);
      }
   }

   /// A message from someone else arrived in `channel`.
   pub fn arrived(&mut self, channel: u64, message: u64) {
      let latest = self.latest.entry(channel).or_insert(0);
      if message <= *latest {
         return;
      }
      *latest = message;
      match self.counts.entry(channel).or_insert(Count::Known {
         n:    0,
         more: false,
      }) {
         Count::Known { n, .. } => *n = n.saturating_add(1),
         Count::Asked | Count::Unknown => {},
      }
   }

   /// A message you sent, which Discord marks read.
   pub fn sent(&mut self, channel: u64, message: u64) {
      self.latest.insert(
         channel,
         message.max(self.latest.get(&channel).copied().unwrap_or(0)),
      );
      self.mark_read(channel, message);
   }

   pub fn deleted(&mut self, channel: u64, message: u64) {
      let read = self.read.get(&channel).copied().unwrap_or(0);
      if message <= read {
         return;
      }
      if let Some(Count::Known { n, more: false }) = self.counts.get_mut(&channel) {
         *n = n.saturating_sub(1);
      }
   }

   /// The channel is open on screen, so Discord counts it read up to its newest
   /// message.
   pub fn opened(&mut self, channel: u64) -> bool {
      let latest = self.latest.get(&channel).copied().unwrap_or(0);
      let changed = self.counts.get(&channel)
         != Some(&Count::Known {
            n:    0,
            more: false,
         });
      self.read.insert(
         channel,
         latest.max(self.read.get(&channel).copied().unwrap_or(0)),
      );
      self.counts.insert(channel, Count::Known {
         n:    0,
         more: false,
      });
      changed
   }

   pub fn count(&self, channel: u64) -> Option<Count> {
      self.counts.get(&channel).copied()
   }

   /// The read marker to count from, when `channel` still needs counting. Marks
   /// it asked.
   pub fn ask(&mut self, channel: u64) -> Option<u64> {
      let count = self.counts.get_mut(&channel)?;
      if *count != Count::Unknown {
         return None;
      }
      *count = Count::Asked;
      Some(self.read.get(&channel).copied().unwrap_or(0))
   }

   /// What a read of up to `limit` messages after the marker found. `others`
   /// leaves out yours.
   pub fn counted(&mut self, channel: u64, others: u32, fetched: usize, limit: usize) {
      if self.counts.get(&channel) == Some(&Count::Asked) {
         let more = fetched >= limit;
         self
            .counts
            .insert(channel, Count::Known { n: others, more });
      }
   }

   /// A failed read, to try again next time the row draws.
   pub fn failed(&mut self, channel: u64) {
      if self.counts.get(&channel) == Some(&Count::Asked) {
         self.counts.insert(channel, Count::Unknown);
      }
   }

   pub fn len(&self) -> usize {
      self.counts.len()
   }
}

/// Muted channels and threads, which the original reads from
/// UserGuildSettingsStore and JoinedThreadsStore.
#[derive(Default)]
pub struct Mutes {
   /// Channel overrides, with when the mute ends in ms, if it does.
   pub channels: HashMap<u64, Option<u64>>,
   pub threads:  HashSet<u64>,
}

impl Mutes {
   pub fn muted(&self, channel: u64, now: u64) -> bool {
      if self.threads.contains(&channel) {
         return true;
      }
      match self.channels.get(&channel) {
         Some(None) => true,
         Some(Some(end)) => *end > now,
         None => false,
      }
   }
}

/// The badge text: "+99" past 99 when `limit` is on, as the original did.
pub fn label(n: u32, more: bool, limit: bool) -> String {
   if limit && (n > 99 || more && n >= 99) {
      "+99".to_owned()
   } else if more {
      format!("{n}+")
   } else {
      n.to_string()
   }
}

/// 3 by 5 pixel digits, each row's lit columns as bits from the left.
const DIGITS: [[u8; 5]; 11] = [
   [0b111, 0b101, 0b101, 0b101, 0b111],
   [0b010, 0b110, 0b010, 0b010, 0b111],
   [0b111, 0b001, 0b111, 0b100, 0b111],
   [0b111, 0b001, 0b111, 0b001, 0b111],
   [0b101, 0b101, 0b111, 0b001, 0b001],
   [0b111, 0b100, 0b111, 0b001, 0b111],
   [0b111, 0b100, 0b111, 0b101, 0b111],
   [0b111, 0b001, 0b001, 0b001, 0b001],
   [0b111, 0b101, 0b111, 0b101, 0b111],
   [0b111, 0b101, 0b111, 0b001, 0b111],
   [0b000, 0b010, 0b111, 0b010, 0b000],
];

const PIXEL: u32 = 2;
const GAP: u32 = 2;
const HEIGHT: u32 = 16;

/// The original's 16 px pill with the count cut out of it. Decorations fill a
/// glyph with one colour, so the digits show the row through them in place of
/// white text.
pub fn pill(text: &str) -> String {
   let glyphs: Vec<usize> = text
      .chars()
      .filter_map(|c| {
         match c {
            '+' => Some(10),
            _ => c.to_digit(10).map(|d| d as usize),
         }
      })
      .collect();
   let count = glyphs.len() as u32;
   let inner = count * 3 * PIXEL + count.saturating_sub(1) * GAP;
   let width = (inner + 8).max(HEIGHT);
   let mut x = (width - inner) / 2;
   let top = (HEIGHT - 5 * PIXEL) / 2;
   let mut cut = String::new();
   for glyph in glyphs {
      for (row, bits) in DIGITS[glyph].iter().enumerate() {
         for col in 0..3 {
            if bits & (0b100 >> col) != 0 {
               let (px, py) = (x + col * PIXEL, top + row as u32 * PIXEL);
               cut.push_str(&format!("M{px} {py}h{PIXEL}v{PIXEL}h-{PIXEL}z"));
            }
         }
      }
      x += 3 * PIXEL + GAP;
   }
   format!(
      concat!(
         r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {w} {h}" width="{w}" "#,
         r##"height="{h}"><mask id="c"><rect width="{w}" height="{h}" rx="8" fill="#fff"/>"##,
         r##"<path d="{cut}" fill="#000"/></mask><rect width="{w}" height="{h}" rx="8" "##,
         r##"mask="url(#c)"/></svg>"##,
      ),
      w = width,
      h = HEIGHT,
      cut = cut,
   )
}

/// `#5865f2` and the like as 0xAARRGGBB.
pub fn color(text: &str) -> Option<u32> {
   let hex = text.trim().trim_start_matches('#');
   let value = u32::from_str_radix(hex, 16).ok()?;
   match hex.len() {
      3 => {
         let (r, g, b) = ((value >> 8) & 0xF, (value >> 4) & 0xF, value & 0xF);
         Some(0xFF00_0000 | ((r * 0x11) << 16) | ((g * 0x11) << 8) | (b * 0x11))
      },
      6 => Some(0xFF00_0000 | value),
      8 => Some(value),
      _ => None,
   }
}

/// Days from 1970-01-01 to a civil date, after Howard Hinnant's
/// days_from_civil.
fn days(year: i64, month: i64, day: i64) -> i64 {
   let year = if month <= 2 { year - 1 } else { year };
   let era = year.div_euclid(400);
   let yoe = year - era * 400;
   let doy = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
   let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
   era * 146_097 + doe - 719_468
}

/// A mute's ISO end time, like `2026-12-11T10:00:00.000000+00:00`, as ms since
/// 1970.
pub fn parse_iso(text: &str) -> Option<u64> {
   let text = text.trim();
   let number = |range: std::ops::Range<usize>| text.get(range)?.parse::<i64>().ok();
   let (year, month, day) = (number(0..4)?, number(5..7)?, number(8..10)?);
   let (hour, minute, second) = (number(11..13)?, number(14..16)?, number(17..19)?);
   let rest = text.get(19..)?;
   let (fraction, zone) = match rest.strip_prefix('.') {
      Some(rest) => {
         let end = rest
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(rest.len());
         let digits = &rest[..end];
         let ms = format!("{digits:0<3}").get(..3)?.parse::<i64>().ok()?;
         (ms, &rest[end..])
      },
      None => (0, rest),
   };
   let offset = match zone {
      "" | "Z" => 0,
      _ => {
         let sign = match zone.as_bytes()[0] {
            b'+' => 1,
            b'-' => -1,
            _ => return None,
         };
         let hours = zone.get(1..3)?.parse::<i64>().ok()?;
         let minutes = zone
            .get(4..6)
            .and_then(|m| m.parse::<i64>().ok())
            .unwrap_or(0);
         sign * (hours * 60 + minutes) * 60_000
      },
   };
   let seconds = days(year, month, day) * 86_400 + hour * 3_600 + minute * 60 + second;
   u64::try_from(seconds * 1_000 + fraction - offset).ok()
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn counts_new_messages_until_read() {
      let mut unread = Unread::default();
      unread.mark_read(1, 100);
      unread.seen_latest(1, 100);
      assert_eq!(
         unread.count(1),
         Some(Count::Known {
            n:    0,
            more: false,
         })
      );
      unread.arrived(1, 101);
      unread.arrived(1, 102);
      unread.arrived(1, 102);
      assert_eq!(
         unread.count(1),
         Some(Count::Known {
            n:    2,
            more: false,
         })
      );
      unread.deleted(1, 102);
      assert_eq!(
         unread.count(1),
         Some(Count::Known {
            n:    1,
            more: false,
         })
      );
      unread.mark_read(1, 102);
      assert_eq!(
         unread.count(1),
         Some(Count::Known {
            n:    0,
            more: false,
         })
      );
      unread.arrived(1, 103);
      unread.sent(1, 104);
      assert_eq!(
         unread.count(1),
         Some(Count::Known {
            n:    0,
            more: false,
         })
      );
   }

   #[test]
   fn asks_once_for_old_unreads() {
      let mut unread = Unread::default();
      unread.mark_read(2, 50);
      unread.seen_latest(2, 80);
      assert_eq!(unread.count(2), Some(Count::Unknown));
      assert_eq!(unread.ask(2), Some(50));
      assert_eq!(unread.ask(2), None);
      unread.arrived(2, 90);
      assert_eq!(unread.count(2), Some(Count::Asked));
      unread.counted(2, 7, 8, 100);
      assert_eq!(
         unread.count(2),
         Some(Count::Known {
            n:    7,
            more: false,
         })
      );
      unread.mark_read(3, 10);
      unread.seen_latest(3, 20);
      unread.ask(3);
      unread.failed(3);
      assert_eq!(unread.ask(3), Some(10));
      unread.counted(3, 100, 100, 100);
      assert_eq!(
         unread.count(3),
         Some(Count::Known {
            n:    100,
            more: true,
         })
      );
      unread.seen_latest(4, 5);
      assert_eq!(
         unread.count(4),
         Some(Count::Known {
            n:    0,
            more: false,
         })
      );
   }

   #[test]
   fn reads_mutes() {
      let mutes = Mutes {
         channels: HashMap::from([(1, None), (2, Some(500)), (3, Some(100))]),
         threads:  HashSet::from([9]),
      };
      assert!(mutes.muted(1, 200));
      assert!(mutes.muted(2, 200));
      assert!(!mutes.muted(3, 200));
      assert!(mutes.muted(9, 200));
      assert!(!mutes.muted(4, 200));
   }

   #[test]
   fn writes_labels_like_the_original() {
      assert_eq!(label(5, false, false), "5");
      assert_eq!(label(150, false, false), "150");
      assert_eq!(label(150, false, true), "+99");
      assert_eq!(label(99, false, true), "99");
      assert_eq!(label(100, true, false), "100+");
      assert_eq!(label(100, true, true), "+99");
   }

   #[test]
   fn draws_pills() {
      let one = pill("7");
      assert!(one.contains(r#"viewBox="0 0 16 16""#));
      assert_eq!(one.matches('M').count(), 7);
      let three = pill("+99");
      assert!(three.contains(r#"viewBox="0 0 30 16""#));
      assert_eq!(color("#5865f2"), Some(0xFF58_65F2));
      assert_eq!(color("nope"), None);
   }

   #[test]
   fn reads_mute_end_times() {
      assert_eq!(parse_iso("1970-01-01T00:00:01+00:00"), Some(1_000));
      assert_eq!(
         parse_iso("2026-12-11T10:00:00.250000+00:00"),
         Some(1_796_983_200_250)
      );
      assert_eq!(parse_iso("2026-12-11T11:00:00Z"), Some(1_796_986_800_000));
      assert_eq!(
         parse_iso("2026-12-11T20:00:00+10:00"),
         Some(1_796_983_200_000)
      );
      assert_eq!(parse_iso("soon"), None);
   }

   #[test]
   fn opening_reads_to_the_newest() {
      let mut unread = Unread::default();
      unread.seen_latest(3, 90);
      unread.arrived(3, 95);
      assert!(unread.opened(3));
      assert!(!unread.opened(3));
      unread.arrived(3, 99);
      unread.deleted(3, 99);
      assert_eq!(
         unread.count(3),
         Some(Count::Known {
            n:    0,
            more: false,
         })
      );
   }
}
