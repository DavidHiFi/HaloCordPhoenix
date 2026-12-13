//! Commands answered through Discord's API with the account's own session:
//! opening a DM and reading the account's signed-in devices.

use serde_json::{
   Value,
   json,
};

fn send(account: Option<&str>, method: &str, path: &str, body: Option<&Value>) -> Result<Value, String> {
   let (headers, body) = body.map_or_else(
      || (Vec::new(), Vec::new()),
      |body| {
         (
            vec![("content-type".to_owned(), "application/json".to_owned())],
            body.to_string().into_bytes(),
         )
      },
   );
   let sent = match account {
      Some(account) => crate::discord::send_as(account, method, path, headers, body),
      None => crate::discord::send(method, path, headers, body),
   }
   .map_err(|err| err.to_string())?;
   if !(200..300).contains(&sent.status) {
      return Err(format!("Discord answered {}", sent.status));
   }
   serde_json::from_slice(&sent.body).map_err(|_| "Discord's answer is not JSON".to_owned())
}

/// The DM channel with `person`, opened (or made) the way Discord's Message
/// button does: `{channel_id}`.
pub fn open_dm(account: Option<&str>, person: u64) -> Result<String, String> {
   let channel = send(
      account,
      "POST",
      "/users/@me/channels",
      Some(&json!({ "recipients": [person.to_string()] })),
   )?;
   match channel.get("id") {
      Some(Value::String(id)) if !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit()) => {
         Ok(id.clone())
      },
      _ => Err("Discord's answer has no channel id".to_owned()),
   }
}

/// `auth_sessions_view`: the account's signed-in devices as Discord lists
/// them (`GET /auth/sessions`).
pub fn auth_sessions(account: Option<&str>) -> Result<Value, String> {
   send(account, "GET", "/auth/sessions", None)
}
