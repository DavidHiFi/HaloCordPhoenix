//! Reads gateway voice states and channels into `hcs_logic::voice::Seats`. Each
//! voice plugin carries the same copy of this file, since a wasm plugin cannot
//! share Sunbird calls.
#![allow(
   dead_code,
   reason = "each plugin reads a different part of the shared copy"
)]

use std::collections::HashMap;

use hcs_logic::voice::{
   Seat,
   Seats,
};
use sunbird_sdk::Event;

use crate::sunbird::plugin::json::{
   Kind,
   Value,
};

/// Voice and stage channel types.
pub const VOICE_TYPES: [u64; 2] = [2, 13];

/// The gateway events the tracker reads, in the order `Tracker::read` expects.
pub const EVENTS: [&str; 9] = [
   Event::Ready.name(),
   Event::ReadySupplemental.name(),
   Event::GuildCreate.name(),
   Event::GuildDelete.name(),
   Event::VoiceStateUpdate.name(),
   Event::PassiveUpdateV2.name(),
   Event::ChannelCreate.name(),
   Event::ChannelUpdate.name(),
   Event::ChannelDelete.name(),
];

/// A voice or stage channel.
#[derive(Clone, Debug)]
pub struct Room {
   pub guild:      u64,
   pub name:       String,
   pub position:   i64,
   /// How many people the channel holds, or 0 when it holds everyone.
   pub user_limit: u64,
}

/// One person's seat changing: who, in which server, from what to what.
#[derive(Clone, Copy, Debug)]
pub struct Moved {
   pub guild: u64,
   pub user:  u64,
   pub old:   Option<Seat>,
   pub new:   Option<Seat>,
}

#[derive(Default)]
pub struct Tracker {
   pub seats: Seats,
   pub rooms: HashMap<u64, Room>,
}

/// An id that Discord sends as a string, or now and then as a number.
pub fn id(json: &Value, key: &str) -> Option<u64> {
   let value = json.get(key)?;
   value
      .text()
      .and_then(|text| text.parse().ok())
      .or_else(|| value.unsigned())
}

fn flag(json: &Value, key: &str) -> bool {
   json
      .get(key)
      .and_then(|value| value.boolean())
      .unwrap_or(false)
}

fn list(json: &Value, key: &str) -> Vec<Value> {
   json
      .get(key)
      .filter(|list| list.kind() == Kind::Array)
      .map(|list| list.items())
      .unwrap_or_default()
}

/// The seat a voice state describes, or none when it left voice.
pub fn seat(state: &Value) -> Option<Seat> {
   Some(Seat {
      channel:   id(state, "channel_id")?,
      mute:      flag(state, "mute"),
      deaf:      flag(state, "deaf"),
      self_mute: flag(state, "self_mute"),
      self_deaf: flag(state, "self_deaf"),
      video:     flag(state, "self_video"),
      stream:    flag(state, "self_stream"),
   })
}

impl Tracker {
   /// Reads event `index` of `EVENTS` and returns the seats that changed.
   pub fn read(&mut self, index: usize, json: &Value) -> Vec<Moved> {
      let mut moved = Vec::new();
      match index {
         0 => {
            self.seats.clear();
            self.rooms.clear();
            self.guilds(json, &mut moved);
            moved.clear();
         },
         1 => self.guilds(json, &mut moved),
         2 => self.guild(json, &mut moved),
         3 => {
            if let Some(guild) = id(json, "id") {
               for (user, seat) in self.seats.clear_guild(guild) {
                  moved.push(Moved {
                     guild,
                     user,
                     old: Some(seat),
                     new: None,
                  });
               }
               self.rooms.retain(|_, room| room.guild != guild);
            }
         },
         4 => self.state(json, 0, &mut moved),
         5 => self.passive(json, &mut moved),
         6 | 7 => self.channel(json, 0),
         8 => {
            if let Some(channel) = id(json, "id") {
               self.rooms.remove(&channel);
            }
         },
         _ => {},
      }
      moved
   }

   fn state(&mut self, state: &Value, guild: u64, moved: &mut Vec<Moved>) {
      let Some(user) = id(state, "user_id") else {
         return;
      };
      let guild = id(state, "guild_id").unwrap_or(guild);
      let new = seat(state);
      let old = self.seats.set(guild, user, new);
      if old != new {
         moved.push(Moved {
            guild,
            user,
            old,
            new,
         });
      }
   }

   fn channel(&mut self, channel: &Value, guild: u64) {
      let Some(channel_id) = id(channel, "id") else {
         return;
      };
      let voice = channel
         .get("type")
         .and_then(|kind| kind.unsigned())
         .is_some_and(|kind| VOICE_TYPES.contains(&kind));
      if !voice {
         self.rooms.remove(&channel_id);
         return;
      }
      self.rooms.insert(channel_id, Room {
         guild:    id(channel, "guild_id").unwrap_or(guild),
         name:     channel
            .get("name")
            .and_then(|name| name.text())
            .unwrap_or_default(),
         position: channel
            .get("position")
            .and_then(|at| at.integer())
            .unwrap_or(0),
         user_limit: channel
            .get("user_limit")
            .and_then(|limit| limit.unsigned())
            .unwrap_or(0),
      });
   }

   fn guild(&mut self, guild: &Value, moved: &mut Vec<Moved>) {
      let Some(guild_id) = id(guild, "id") else {
         return;
      };
      if guild.get("voice_states").is_some() {
         for (user, seat) in self.seats.clear_guild(guild_id) {
            moved.push(Moved {
               guild: guild_id,
               user,
               old: Some(seat),
               new: None,
            });
         }
         for state in list(guild, "voice_states") {
            self.state(&state, guild_id, moved);
         }
      }
      for channel in list(guild, "channels") {
         self.channel(&channel, guild_id);
      }
   }

   fn guilds(&mut self, json: &Value, moved: &mut Vec<Moved>) {
      for guild in list(json, "guilds") {
         self.guild(&guild, moved);
      }
   }

   fn passive(&mut self, json: &Value, moved: &mut Vec<Moved>) {
      let guild = id(json, "guild_id").unwrap_or(0);
      for state in list(json, "updated_voice_states") {
         self.state(&state, guild, moved);
      }
      for user in list(json, "removed_voice_states") {
         let user = user
            .text()
            .and_then(|text| text.parse().ok())
            .or_else(|| user.unsigned());
         if let Some(user) = user {
            let old = self.seats.set(guild, user, None);
            if old.is_some() {
               moved.push(Moved {
                  guild,
                  user,
                  old,
                  new: None,
               });
            }
         }
      }
      for channel in list(json, "updated_channels") {
         self.channel(&channel, guild);
      }
   }

   /// The other voice channels in `room`'s server, in channel-list order.
   pub fn siblings(&self, room: u64) -> Vec<(u64, String)> {
      let Some(guild) = self.rooms.get(&room).map(|room| room.guild) else {
         return Vec::new();
      };
      let mut rooms: Vec<(&u64, &Room)> = self
         .rooms
         .iter()
         .filter(|(id, other)| other.guild == guild && **id != room)
         .collect();
      rooms.sort_by_key(|(id, other)| (other.position, **id));
      rooms
         .into_iter()
         .map(|(id, other)| (*id, other.name.clone()))
         .collect()
   }
}
