//! Voice channels across every server, and the search over them.

use std::collections::HashMap;

pub struct Room {
   pub guild: u64,
   pub name:  String,
   pub stage: bool,
}

#[derive(Default)]
pub struct Rooms {
   rooms:  HashMap<u64, Room>,
   guilds: HashMap<u64, String>,
   /// (server, person) to the channel they sit in.
   seats:  HashMap<(u64, u64), u64>,
}

pub struct Hit<'a> {
   pub channel: u64,
   pub name:    &'a str,
   pub server:  &'a str,
   pub people:  usize,
   pub stage:   bool,
}

impl Rooms {
   pub fn clear(&mut self) {
      *self = Self::default();
   }

   pub fn name_guild(&mut self, guild: u64, name: String) {
      self.guilds.insert(guild, name);
   }

   pub fn forget_guild(&mut self, guild: u64) {
      self.guilds.remove(&guild);
      self.rooms.retain(|_, room| room.guild != guild);
      self.seats.retain(|&(server, _), _| server != guild);
   }

   pub fn clear_seats(&mut self, guild: u64) {
      self.seats.retain(|&(server, _), _| server != guild);
   }

   pub fn put(&mut self, channel: u64, room: Option<Room>) {
      match room {
         Some(room) => self.rooms.insert(channel, room),
         None => self.rooms.remove(&channel),
      };
   }

   pub fn sit(&mut self, guild: u64, user: u64, channel: Option<u64>) {
      match channel {
         Some(channel) => self.seats.insert((guild, user), channel),
         None => self.seats.remove(&(guild, user)),
      };
   }

   pub fn people(&self, channel: u64) -> usize {
      self.seats.values().filter(|&&seat| seat == channel).count()
   }

   /// Channels whose name or server name holds every word of `query`, busiest first.
   pub fn search(&self, query: &str, empty: bool) -> Vec<Hit<'_>> {
      let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
      let mut hits: Vec<Hit<'_>> = self
         .rooms
         .iter()
         .filter_map(|(&channel, room)| {
            let server = self.guilds.get(&room.guild).map_or("", String::as_str);
            let haystack = format!("{} {}", room.name, server).to_lowercase();
            if !words.iter().all(|word| haystack.contains(word.as_str())) {
               return None;
            }
            let people = self.people(channel);
            (empty || people > 0).then_some(Hit {
               channel,
               name: &room.name,
               server,
               people,
               stage: room.stage,
            })
         })
         .collect();
      hits.sort_by(|a, b| {
         b.people
            .cmp(&a.people)
            .then_with(|| a.server.to_lowercase().cmp(&b.server.to_lowercase()))
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
      });
      hits
   }
}

/// The reply: one line per channel as a clickable mention, then how many were left out.
pub fn report(query: &str, hits: &[Hit<'_>], most: usize) -> String {
   let query = query.trim();
   if hits.is_empty() {
      return if query.is_empty() {
         "No voice channels found yet. They show up once your servers have loaded.".to_owned()
      } else {
         format!("No voice channels match \"{query}\".")
      };
   }
   let mut lines = Vec::new();
   for hit in hits.iter().take(most) {
      let kind = if hit.stage { "stage" } else { "voice" };
      let people = match hit.people {
         0 => "empty".to_owned(),
         1 => "1 person".to_owned(),
         count => format!("{count} people"),
      };
      let server = if hit.server.is_empty() { "a server" } else { hit.server };
      lines.push(format!("- <#{}> ({kind}) in {server}, {people}", hit.channel));
   }
   if hits.len() > most {
      lines.push(format!("...and {} more. Add words to narrow it down.", hits.len() - most));
   }
   lines.join("\n")
}

/// One row of the list Discord shows while the name is typed.
pub fn suggestion(hit: &Hit<'_>) -> String {
   let server = if hit.server.is_empty() { "a server" } else { hit.server };
   let label = format!("{} in {server} ({})", hit.name, hit.people);
   label.chars().take(100).collect()
}

#[cfg(test)]
mod tests {
   use super::*;

   fn sample() -> Rooms {
      let mut rooms = Rooms::default();
      rooms.name_guild(1, "Game Night".to_owned());
      rooms.name_guild(2, "Study Hall".to_owned());
      let room = |guild, name: &str, stage| Some(Room { guild, name: name.to_owned(), stage });
      rooms.put(10, room(1, "General", false));
      rooms.put(11, room(1, "Lounge", false));
      rooms.put(20, room(2, "General", false));
      rooms.put(21, room(2, "Talks", true));
      rooms.sit(1, 100, Some(11));
      rooms.sit(1, 101, Some(11));
      rooms.sit(2, 102, Some(20));
      rooms
   }

   #[test]
   fn busiest_first_and_every_word_must_match() {
      let rooms = sample();
      let hits = rooms.search("", true);
      let order: Vec<u64> = hits.iter().map(|hit| hit.channel).collect();
      assert_eq!(order, vec![11, 20, 10, 21]);
      let hits = rooms.search("general study", true);
      assert_eq!(hits.len(), 1);
      assert_eq!(hits[0].channel, 20);
   }

   #[test]
   fn empty_rooms_can_be_hidden() {
      let rooms = sample();
      let order: Vec<u64> = rooms.search("", false).iter().map(|hit| hit.channel).collect();
      assert_eq!(order, vec![11, 20]);
   }

   #[test]
   fn moving_and_leaving_servers() {
      let mut rooms = sample();
      rooms.sit(1, 100, Some(10));
      assert_eq!(rooms.people(10), 1);
      assert_eq!(rooms.people(11), 1);
      rooms.sit(1, 101, None);
      assert_eq!(rooms.people(11), 0);
      rooms.forget_guild(1);
      assert!(rooms.search("lounge", true).is_empty());
   }

   #[test]
   fn report_lines() {
      let rooms = sample();
      let hits = rooms.search("", true);
      let text = report("", &hits, 2);
      assert_eq!(
         text,
         "- <#11> (voice) in Game Night, 2 people\n- <#20> (voice) in Study Hall, 1 person\n\
          ...and 2 more. Add words to narrow it down."
      );
      assert_eq!(report("zzz", &[], 5), "No voice channels match \"zzz\".");
   }
}
