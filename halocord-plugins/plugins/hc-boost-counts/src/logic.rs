//! Counting boosts per person, kept free of host calls so it tests on the host.

/// One person and how many boosts they put on the server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Booster {
   pub id:     u64,
   pub name:   String,
   pub avatar: Option<String>,
   pub count:  u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
   Most,
   Name,
}

/// Folds one row per boost into one row per person, in `order`.
pub fn tally(boosts: impl IntoIterator<Item = (u64, String, Option<String>)>, order: Order) -> Vec<Booster> {
   let mut people: Vec<Booster> = Vec::new();
   for (id, name, avatar) in boosts {
      match people.iter_mut().find(|person| person.id == id) {
         Some(person) => person.count += 1,
         None => people.push(Booster { id, name, avatar, count: 1 }),
      }
   }
   match order {
      Order::Most => people.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| folded(a).cmp(&folded(b)))),
      Order::Name => people.sort_by_key(folded),
   }
   people
}

fn folded(person: &Booster) -> String {
   person.name.to_lowercase()
}

pub fn total(people: &[Booster]) -> u32 {
   people.iter().map(|person| person.count).sum()
}

/// "3 boosts from 2 people".
pub fn summary(people: &[Booster]) -> String {
   let boosts = total(people);
   let s = |n: u32| if n == 1 { "" } else { "s" };
   let who = people.len() as u32;
   let noun = if who == 1 { "person" } else { "people" };
   format!("{boosts} boost{} from {who} {noun}", s(boosts))
}

pub fn line(person: &Booster) -> String {
   format!("{}×  {}", person.count, person.name)
}

/// Discord's avatar address, or the default one for people without a picture.
pub fn avatar_url(id: u64, hash: Option<&str>, size: u32) -> String {
   let size = size.clamp(16, 4096).next_power_of_two();
   match hash {
      Some(hash) if !hash.is_empty() => {
         let ext = if hash.starts_with("a_") { "gif" } else { "png" };
         format!("https://cdn.discordapp.com/avatars/{id}/{hash}.{ext}?size={size}")
      },
      _ => format!("https://cdn.discordapp.com/embed/avatars/{}.png", (id >> 22) % 6),
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   fn boost(id: u64, name: &str) -> (u64, String, Option<String>) {
      (id, name.to_owned(), None)
   }

   #[test]
   fn counts_per_person_most_first() {
      let people = tally([boost(1, "bea"), boost(2, "Al"), boost(1, "bea"), boost(3, "cy")], Order::Most);
      let shown: Vec<_> = people.iter().map(|p| (p.id, p.count)).collect();
      assert_eq!(shown, [(1, 2), (2, 1), (3, 1)]);
      assert_eq!(total(&people), 4);
      assert_eq!(summary(&people), "4 boosts from 3 people");
      assert_eq!(line(&people[0]), "2×  bea");
   }

   #[test]
   fn sorts_by_name_ignoring_case() {
      let people = tally([boost(1, "bea"), boost(2, "Al"), boost(1, "bea")], Order::Name);
      assert_eq!(people[0].name, "Al");
   }

   #[test]
   fn one_boost_reads_singular() {
      let people = tally([boost(9, "x")], Order::Most);
      assert_eq!(summary(&people), "1 boost from 1 person");
      assert!(summary(&tally([], Order::Most)).starts_with("0 boosts"));
   }

   #[test]
   fn avatar_addresses() {
      assert_eq!(
         avatar_url(5, Some("a_ff"), 40),
         "https://cdn.discordapp.com/avatars/5/a_ff.gif?size=64"
      );
      assert_eq!(avatar_url(5, Some("ab"), 32), "https://cdn.discordapp.com/avatars/5/ab.png?size=32");
      assert_eq!(
         avatar_url(175928847299117063, None, 32),
         format!("https://cdn.discordapp.com/embed/avatars/{}.png", (175928847299117063u64 >> 22) % 6)
      );
   }
}
