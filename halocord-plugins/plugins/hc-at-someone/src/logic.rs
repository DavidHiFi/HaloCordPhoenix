//! What AtSomeone decides, kept apart from Sunbird so the host tests can run it.

/// A small xorshift generator, seeded from the clock, for picking someone.
pub struct Rng(u64);

impl Rng {
   /// A generator seeded with `seed`, never stuck at zero.
   #[must_use]
   pub const fn new(seed: u64) -> Self {
      Self(if seed == 0 { 0x9E37_79B9_7F4A_7C15 } else { seed })
   }

   /// The next number, scrambled with xorshift64*.
   pub const fn next(&mut self) -> u64 {
      let mut x = self.0;
      x ^= x >> 12;
      x ^= x << 25;
      x ^= x >> 27;
      self.0 = x;
      x.wrapping_mul(0x2545_F491_4F6C_DD1D)
   }

   /// An index below `len`, or none when `len` is 0.
   pub fn below(&mut self, len: usize) -> Option<usize> {
      (len > 0).then(|| (self.next() % len as u64) as usize)
   }
}

/// `text` with every `word` swapped for a mention of someone from `pool`, each picked anew,
/// or none when `text` has no `word` or `pool` is empty.
#[must_use]
pub fn replace(text: &str, word: &str, pool: &[u64], rng: &mut Rng) -> Option<String> {
   if word.is_empty() || !text.contains(word) || pool.is_empty() {
      return None;
   }
   let mut out = String::with_capacity(text.len() + 24);
   let mut rest = text;
   while let Some(at) = rest.find(word) {
      out.push_str(&rest[..at]);
      let index = rng.below(pool.len()).unwrap_or(0);
      out.push_str(&format!("<@{}>", pool[index]));
      rest = &rest[at + word.len()..];
   }
   out.push_str(rest);
   Some(out)
}

/// Whether `text` asks for someone at all.
#[must_use]
pub fn wants(text: &str, word: &str) -> bool {
   !word.is_empty() && text.contains(word)
}

/// The user id in a member key, `guild:user` with both parts padded to 20 digits.
#[must_use]
pub fn member_user(key: &str) -> Option<u64> {
   key.split_once(':')?.1.parse().ok()
}

/// The pool to pick from: `ids` without duplicates, without `me` unless `with_me`, capped at
/// `cap`.
#[must_use]
pub fn pool(ids: impl IntoIterator<Item = u64>, me: Option<u64>, with_me: bool, cap: usize) -> Vec<u64> {
   let mut out: Vec<u64> = Vec::new();
   for id in ids {
      if out.len() >= cap {
         break;
      }
      if (!with_me && Some(id) == me) || out.contains(&id) {
         continue;
      }
      out.push(id);
   }
   out
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn swaps_each_word_for_a_mention() {
      let mut rng = Rng::new(7);
      let pool = [111, 222, 333];
      let out = replace("hi @someone and @someone", "@someone", &pool, &mut rng).unwrap();
      assert!(!out.contains("@someone"));
      assert_eq!(out.matches("<@").count(), 2);
      assert!(out.starts_with("hi <@"));
   }

   #[test]
   fn leaves_plain_text_alone() {
      let mut rng = Rng::new(7);
      assert_eq!(replace("hello", "@someone", &[1], &mut rng), None);
      assert_eq!(replace("@someone", "@someone", &[], &mut rng), None);
      assert_eq!(replace("@someone", "", &[1], &mut rng), None);
      assert!(wants("ping @someone", "@someone"));
      assert!(!wants("ping", "@someone"));
   }

   #[test]
   fn picks_spread_over_the_pool() {
      let mut rng = Rng::new(42);
      let mut seen = [0_u32; 4];
      for _ in 0..400 {
         seen[rng.below(4).unwrap()] += 1;
      }
      assert!(seen.iter().all(|count| *count > 50));
      assert_eq!(Rng::new(0).below(0), None);
   }

   #[test]
   fn reads_member_keys() {
      assert_eq!(member_user("00000000000000000001:00000000000000000042"), Some(42));
      assert_eq!(member_user("nonsense"), None);
   }

   #[test]
   fn pool_drops_me_and_duplicates() {
      assert_eq!(pool([1, 2, 2, 3], Some(3), false, 10), vec![1, 2]);
      assert_eq!(pool([1, 2, 3], Some(3), true, 10), vec![1, 2, 3]);
      assert_eq!(pool(1..100, None, true, 5).len(), 5);
   }
}
