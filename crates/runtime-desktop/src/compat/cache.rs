//! Commands answered from Phoenix's cache of the account
//! (`<files>/store/<account>/cache.sqlite`), in the shapes libdiscord gave:
//! the server list, unread channels, server mutes, friends and server emoji.
//! Rows are JSON in BLOBs, keyed by 20-digit ids (`<server>:<id>` inside a
//! server).

use std::{
   collections::{
      BTreeMap,
      HashSet,
   },
   path::PathBuf,
};

use phoenix_runtime::store::{
   self,
   Rows,
};
use serde_json::{
   Value,
   json,
};

/// The cache of `user`, read only.
pub fn database(user: u64) -> Result<PathBuf, String> {
   let state = phoenix_runtime::state().ok_or("Sunbird has not started")?;
   let path = state
      .files_dir()
      .join("store")
      .join(user.to_string())
      .join("cache.sqlite");
   if path.is_file() {
      Ok(path)
   } else {
      Err("no cache for that account yet (not signed in, or not synced)".to_owned())
   }
}

pub fn rows(user: u64, sql: &str, args: &[String]) -> Result<Rows, String> {
   store::query(&database(user)?, sql, args).map_err(|err| err.to_string())
}

/// Each row's columns as JSON values parsed from their text.
fn json_rows(rows: &Rows) -> impl Iterator<Item = Vec<Option<Value>>> + '_ {
   rows.rows.iter().map(|row| {
      row.iter()
         .map(|cell| cell.text().and_then(|text| serde_json::from_str::<Value>(text).ok()))
         .collect()
   })
}

fn key(id: u64) -> String {
   format!("{id:020}")
}

/// An id inside a JSON value, a string or a number.
fn id_of(value: Option<&Value>) -> Option<u64> {
   match value? {
      Value::String(id) => id.parse().ok(),
      Value::Number(id) => id.as_u64(),
      _ => None,
   }
}

/// Channels with messages past their read state or a mention in them, with
/// their read state.
const UNREAD: &str = "SELECT c.v, r.v FROM channels c JOIN read_states r ON r.k = substr(c.k, -20) WHERE \
                      CAST(json_extract(CAST(c.v AS TEXT), '$.last_message_id') AS INTEGER) > \
                      CAST(coalesce(json_extract(CAST(r.v AS TEXT), '$.ack_message_id'), '0') AS \
                      INTEGER) OR json_extract(CAST(r.v AS TEXT), '$.mention_count') > 0";

struct Unread {
   channel:  u64,
   guild:    Option<u64>,
   mentions: u64,
}

fn unread(user: u64) -> Result<Vec<Unread>, String> {
   let found = rows(user, UNREAD, &[])?;
   Ok(json_rows(&found)
      .filter_map(|row| {
         let [Some(channel), read] = &row[..] else {
            return None;
         };
         Some(Unread {
            channel:  id_of(channel.get("id"))?,
            guild:    id_of(channel.get("guild_id")),
            mentions: read
               .as_ref()
               .and_then(|read| read.get("mention_count")?.as_u64())
               .unwrap_or(0),
         })
      })
      .collect())
}

/// Whether a `user_guild_settings` row says muted, and whether that mute has
/// run out (its end time passed).
fn mute_of(settings: &Value) -> (bool, bool) {
   let muted = settings.get("muted").and_then(Value::as_bool) == Some(true);
   let ends = settings
      .get("mute_config")
      .and_then(|config| config.get("end_time"))
      .and_then(Value::as_str);
   let expired = ends.is_some_and(|ends| ends < now_iso().as_str());
   (muted, expired)
}

/// Now as `YYYY-MM-DDTHH:MM:SS` in UTC, which compares with Discord's end
/// times as text.
fn now_iso() -> String {
   let secs = std::time::SystemTime::now()
      .duration_since(std::time::UNIX_EPOCH)
      .map_or(0, |since| since.as_secs());
   let days = i64::try_from(secs / 86_400).unwrap_or(0);
   let rest = secs % 86_400;
   // Howard Hinnant's days-to-civil.
   let z = days + 719_468;
   let era = z.div_euclid(146_097);
   let doe = z - era * 146_097;
   let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
   let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
   let mp = (5 * doy + 2) / 153;
   let day = doy - (153 * mp + 2) / 5 + 1;
   let month = if mp < 10 { mp + 3 } else { mp - 9 };
   let year = yoe + era * 400 + i64::from(month <= 2);
   format!(
      "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}",
      rest / 3600,
      rest % 3600 / 60,
      rest % 60
   )
}

/// Servers muted now: for good, or until a time still to come.
fn muted_guilds(user: u64) -> Result<HashSet<u64>, String> {
   let found = rows(user, "SELECT k, v FROM user_guild_settings", &[])?;
   Ok(found
      .rows
      .iter()
      .filter_map(|row| {
         let guild = row.first()?.text()?.parse::<u64>().ok()?;
         let settings = serde_json::from_str::<Value>(row.get(1)?.text()?).ok()?;
         let (muted, expired) = mute_of(&settings);
         (muted && !expired).then_some(guild)
      })
      .collect())
}

/// `list_unread_channels`: `[{channel_id, guild_id, mention_count}]`,
/// leaving out muted servers as libdiscord did (DMs have `guild_id` null).
pub fn list_unread_channels(user: u64) -> Result<Value, String> {
   let muted = muted_guilds(user)?;
   Ok(unread(user)?
      .into_iter()
      .filter(|entry| entry.guild.is_none_or(|guild| !muted.contains(&guild)))
      .map(|entry| {
         json!({
            "channel_id": entry.channel.to_string(),
            "guild_id": entry.guild.map(|guild| guild.to_string()),
            "mention_count": entry.mentions,
         })
      })
      .collect())
}

/// `list_guilds`: `[{id, name, unread, mentions}]`.
pub fn list_guilds(user: u64) -> Result<Value, String> {
   let mut counts = BTreeMap::<u64, (bool, u64)>::new();
   for entry in unread(user)? {
      if let Some(guild) = entry.guild {
         let count = counts.entry(guild).or_default();
         count.0 = true;
         count.1 += entry.mentions;
      }
   }
   let found = rows(user, "SELECT v FROM guilds", &[])?;
   Ok(json_rows(&found)
      .filter_map(|row| {
         let guild = row.into_iter().next()??;
         let properties = guild.get("properties").unwrap_or(&guild);
         let id = id_of(properties.get("id"))?;
         let (unread, mentions) = counts.get(&id).copied().unwrap_or_default();
         Some(json!({
            "id": id.to_string(),
            "name": properties.get("name"),
            "unread": unread,
            "mentions": mentions,
         }))
      })
      .collect())
}

/// `guild_mute_settings`: `{guild_id, state: {muted, expired}}`.
pub fn guild_mute_settings(user: u64, guild: u64) -> Result<Value, String> {
   let found = rows(user, "SELECT v FROM user_guild_settings WHERE k = ?", &[key(guild)])?;
   let (muted, expired) = json_rows(&found)
      .next()
      .and_then(|row| row.into_iter().next().flatten())
      .map_or((false, false), |settings| mute_of(&settings));
   Ok(json!({
      "guild_id": guild.to_string(),
      "state": { "muted": muted, "expired": expired },
   }))
}

/// `list_relationships`: `[{id, type, online}]`, `filter` one of `all` (or
/// none), `friends`, `online`, `blocked`, `incoming` and `outgoing`.
/// `online` is from the friend presences the gateway sent, `null` when
/// unknown, and only with one account signed in (`known_statuses`): the
/// runtime keeps the statuses of whichever account's READY came last.
pub fn list_relationships(user: u64, filter: Option<&str>, known_statuses: bool) -> Result<Value, String> {
   let wanted = match filter.unwrap_or("all") {
      "all" => None,
      "friends" | "online" => Some(1),
      "blocked" => Some(2),
      "incoming" | "pending" => Some(3),
      "outgoing" => Some(4),
      other => return Err(format!("unknown filter {other}")),
   };
   let only_online = filter == Some("online");
   if only_online && !known_statuses {
      return Err("friends' statuses are not known per account with several signed in".to_owned());
   }
   let found = rows(user, "SELECT v FROM relationships", &[])?;
   Ok(json_rows(&found)
      .filter_map(|row| {
         let relationship = row.into_iter().next()??;
         let id = id_of(relationship.get("id"))?;
         let kind = relationship.get("type")?.as_u64()?;
         if wanted.is_some_and(|wanted| wanted != kind) {
            return None;
         }
         let online = (kind == 1 && known_statuses)
            .then(|| phoenix_runtime::presence::friend_online(id))
            .flatten();
         if only_online && online != Some(true) {
            return None;
         }
         Some(json!({ "id": id.to_string(), "type": kind, "online": online }))
      })
      .collect())
}

/// `guild_emojis`: the server's emoji as the cache keeps them.
pub fn guild_emojis(user: u64, guild: u64) -> Result<Value, String> {
   let found = rows(
      user,
      "SELECT v FROM guild_emojis WHERE k >= ? AND k < ?",
      &[format!("{}:", key(guild)), format!("{};", key(guild))],
   )?;
   Ok(json_rows(&found)
      .filter_map(|row| row.into_iter().next().flatten())
      .collect())
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn mutes_end() {
      let forever = json!({"muted": true, "mute_config": null});
      assert_eq!(mute_of(&forever), (true, false));
      let past = json!({"muted": true, "mute_config": {"end_time": "2001-01-01T00:00:00+00:00"}});
      assert_eq!(mute_of(&past), (true, true));
      let future = json!({"muted": true, "mute_config": {"end_time": "2999-01-01T00:00:00+00:00"}});
      assert_eq!(mute_of(&future), (true, false));
      assert_eq!(mute_of(&json!({})), (false, false));
   }

   #[test]
   fn now_reads_as_a_date() {
      let now = now_iso();
      assert_eq!(now.len(), 19);
      assert!(now.as_str() > "2026-01-01T00:00:00");
      assert_eq!(&now[10..11], "T");
   }
}
