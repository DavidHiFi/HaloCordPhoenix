/// Reaction counts in display order: most used first, or smallest first when
/// `ascending` is set. Equal counts keep the order Discord sent.
#[must_use]
pub fn ordered(counts: &[u64], ascending: bool) -> Vec<usize> {
   let mut order: Vec<usize> = (0..counts.len()).collect();
   if ascending {
      order.sort_by_key(|&index| counts[index]);
   } else {
      order.sort_by(|&a, &b| counts[b].cmp(&counts[a]));
   }
   order
}

/// A reaction's count from its JSON text fields, 0 when Discord sent none.
#[must_use]
pub fn count(value: Option<f64>, whole: Option<i64>) -> u64 {
   if let Some(whole) = whole.filter(|whole| *whole > 0) {
      #[expect(clippy::cast_sign_loss, reason = "checked positive first")]
      let count = whole as u64;
      return count;
   }
   match value {
      Some(number) if number.is_finite() && number > 0.0 => {
         #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped first")]
         let count = number.min(1_000_000_000.0) as u64;
         count
      },
      _ => 0,
   }
}

#[cfg(test)]
mod tests {
   use super::{count, ordered};

   #[test]
   fn most_used_first_by_default() {
      assert_eq!(ordered(&[2, 9, 9, 1], false), [1, 2, 0, 3]);
   }

   #[test]
   fn smallest_first_when_ascending() {
      assert_eq!(ordered(&[2, 9, 1], true), [2, 0, 1]);
   }

   #[test]
   fn ties_keep_discord_order() {
      assert_eq!(ordered(&[4, 4, 4], false), [0, 1, 2]);
      assert_eq!(ordered(&[4, 4, 4], true), [0, 1, 2]);
   }

   #[test]
   fn empty_stays_empty() {
      assert!(ordered(&[], false).is_empty());
   }

   #[test]
   fn counts_read_safely() {
      assert_eq!(count(Some(3.0), None), 3);
      assert_eq!(count(None, Some(7)), 7);
      assert_eq!(count(Some(-2.0), Some(-1)), 0);
      assert_eq!(count(None, None), 0);
   }
}
