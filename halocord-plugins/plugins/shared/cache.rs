//! Lookups in what Discord already has on this computer, so a plugin can name a person without
//! asking Discord. Include it with `#[path = "../../shared/cache.rs"] mod cache;`. The plugin needs
//! the `gateway` grant.
#![allow(dead_code, reason = "each plugin uses its own share of these")]

use crate::sunbird::plugin::{
   json::Value,
   stores::{
      Cell,
      sql,
   },
};

/// The first row `query` finds for `key`.
pub async fn first_row(query: &str, key: String) -> Option<Vec<Cell>> {
   sql(query.to_owned(), vec![key]).await.ok()?.rows.into_iter().next()
}

/// The text in a cell, when it holds some.
pub fn text(cell: Option<&Cell>) -> Option<String> {
   match cell {
      Some(Cell::Text(text)) if !text.is_empty() => Some(text.clone()),
      _ => None,
   }
}

/// A person's account, as Discord sent it.
pub async fn account(user: u64) -> Option<Value> {
   let query = "SELECT CAST(v AS TEXT) FROM users WHERE k = ? LIMIT 1";
   let row = first_row(query, format!("{user:020}")).await?;
   Value::parse(&text(row.first())?)
}

/// A person's username, or "Someone" when this computer has not met them.
pub async fn username(user: u64) -> String {
   let account = account(user).await;
   account
      .and_then(|account| account.get("username")?.text())
      .unwrap_or_else(|| "Someone".to_owned())
}
