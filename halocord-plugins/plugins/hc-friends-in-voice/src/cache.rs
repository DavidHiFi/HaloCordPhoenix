//! Names and permissions out of Discord's own store.

use std::collections::HashMap;

use hcs_logic::permissions::{
   Member,
   Overwrite,
   effective,
};

use crate::sunbird::plugin::{
   host::current_user,
   json::Value,
   stores::{
      Cell,
      sql,
   },
};

#[derive(Clone)]
pub struct Person {
   pub name: String,
}

async fn rows(query: &str, args: Vec<String>) -> Vec<Vec<Cell>> {
   sql(query.to_owned(), args)
      .await
      .map(|found| found.rows)
      .unwrap_or_default()
}

fn text(cell: Option<&Cell>) -> Option<String> {
   match cell? {
      Cell::Text(text) => Some(text.clone()),
      Cell::Integer(number) => Some(number.to_string()),
      _ => None,
   }
}

fn number(cell: Option<&Cell>) -> Option<u64> {
   text(cell)?.parse().ok()
}

fn snowflake(value: &Value) -> Option<u64> {
   value
      .text()
      .and_then(|text| text.parse().ok())
      .or_else(|| value.unsigned())
}

fn field(value: &Value, key: &str) -> Option<u64> {
   value.get(key).as_ref().and_then(snowflake)
}

/// `query` with its `?` grown to one per id.
fn within(query: &str, ids: &[u64]) -> (String, Vec<String>) {
   let marks = vec!["?"; ids.len()].join(",");
   (query.replace('?', &marks), ids.iter().map(|id| format!("{id:020}")).collect())
}

pub async fn people(ids: &[u64]) -> HashMap<u64, Person> {
   let mut out = HashMap::new();
   for ids in ids.chunks(200) {
      let (query, args) = within(
         "SELECT k, COALESCE(json_extract(CAST(v AS TEXT), '$.global_name'), json_extract(CAST(v AS TEXT), '$.username')) FROM users WHERE k IN (?)",
         ids,
      );
      for row in rows(&query, args).await {
         if let (Some(id), Some(name)) = (number(row.first()), text(row.get(1))) {
            out.insert(id, Person { name });
         }
      }
   }
   out
}

pub async fn guilds(ids: &[u64]) -> HashMap<u64, String> {
   let mut out = HashMap::new();
   for ids in ids.chunks(200) {
      let (query, args) = within(
         "SELECT k, json_extract(CAST(v AS TEXT), '$.properties.name') FROM guilds WHERE k IN (?)",
         ids,
      );
      for row in rows(&query, args).await {
         if let (Some(id), Some(name)) = (number(row.first()), text(row.get(1))) {
            out.insert(id, name);
         }
      }
   }
   out
}

pub async fn friends() -> Vec<u64> {
   rows("SELECT k FROM relationships WHERE json_extract(CAST(v AS TEXT), '$.type') = 1", Vec::new())
      .await
      .iter()
      .filter_map(|row| number(row.first()))
      .collect()
}

/// What you may do in a server's channel, or none while the store lacks a part of it.
pub async fn permissions(guild: u64, channel: u64) -> Option<u64> {
   let me = current_user()?;
   let found = rows(
      "SELECT json_extract(CAST(v AS TEXT), '$.permission_overwrites') FROM channels WHERE k = ?",
      vec![format!("{guild:020}:{channel:020}")],
   )
   .await;
   let overwrites: Vec<Overwrite> = text(found.first()?.first())
      .and_then(|text| Value::parse(&text))
      .map(|list| list.items())
      .unwrap_or_default()
      .iter()
      .filter_map(|over| {
         Some(Overwrite {
            id:     field(over, "id")?,
            member: field(over, "type") == Some(1),
            allow:  field(over, "allow").unwrap_or(0),
            deny:   field(over, "deny").unwrap_or(0),
         })
      })
      .collect();
   let found = rows(
      "SELECT json_extract(CAST(v AS TEXT), '$.properties.owner_id'), json_extract(CAST(v AS TEXT), '$.roles') FROM guilds WHERE k = ?",
      vec![format!("{guild:020}")],
   )
   .await;
   let server = found.first()?;
   let roles: Vec<(u64, u64)> = Value::parse(&text(server.get(1))?)?
      .items()
      .iter()
      .filter_map(|role| Some((field(role, "id")?, field(role, "permissions").unwrap_or(0))))
      .collect();
   let found = rows(
      "SELECT json_extract(CAST(v AS TEXT), '$.roles') FROM members WHERE k = ?",
      vec![format!("{guild:020}:{me:020}")],
   )
   .await;
   let member = Member {
      user:  me,
      owner: number(server.first()) == Some(me),
      roles: Value::parse(&text(found.first()?.first())?)?.items().iter().filter_map(snowflake).collect(),
   };
   Some(effective(&member, guild, &roles, &overwrites))
}
