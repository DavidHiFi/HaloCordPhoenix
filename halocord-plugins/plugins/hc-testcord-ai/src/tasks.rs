//! Doing what you asked in Discord: sending a friend a message or joining a voice channel. Off
//! until its setting is on, only for what you typed yourself, and always asks you first.

use hcs_logic::json;

use crate::{
   Options,
   cache::text,
   complete,
   logic::{
      self,
      Friend,
      Task,
      Turn,
   },
   sunbird::plugin::{
      discord_write::{
         Write,
         WriteMethod,
         send,
      },
      json::Value,
      stores::sql,
      ui::{
         Choice,
         choose,
      },
      voice,
   },
};

const FRIENDS: &str = "SELECT ltrim(r.k, '0'),
   json_extract(CAST(u.v AS TEXT), '$.username'),
   json_extract(CAST(u.v AS TEXT), '$.global_name')
   FROM relationships r JOIN users u ON u.k = r.k
   WHERE json_extract(CAST(r.v AS TEXT), '$.type') = 1";

const VOICE_CHANNELS: &str = "SELECT k, json_extract(CAST(v AS TEXT), '$.name')
   FROM channels WHERE json_extract(CAST(v AS TEXT), '$.type') = 2";

async fn friends() -> Vec<Friend> {
   let Ok(found) = sql(FRIENDS.to_owned(), Vec::new()).await else {
      return Vec::new();
   };
   found
      .rows
      .iter()
      .filter_map(|row| {
         Some(Friend {
            id:       text(row.first())?.parse().ok()?,
            username: text(row.get(1))?,
            display:  text(row.get(2)),
         })
      })
      .collect()
}

async fn sure(title: String, message: String, yes: &str) -> bool {
   let row = |label: &str| Choice { label: label.to_owned(), icon: None, danger: false };
   choose(Some(title), Some(message), vec![row(yes), row("Cancel")]).await == Some(0)
}

async fn post(path: String, body: String) -> Result<Value, String> {
   let request = Write { method: WriteMethod::Post, path, body: Some(body) };
   let response =
      send(request).await.map_err(|err| format!("Discord couldn't be reached ({})", err.name()))?;
   if !(200..300).contains(&response.status) {
      return Err(format!("Discord refused it ({})", response.status));
   }
   Value::parse(&response.body).ok_or_else(|| "Discord's answer made no sense".to_owned())
}

async fn message(friend: &Friend, text: &str) -> Result<(), String> {
   let person = json::object([("recipient_id", json::string(&friend.id.to_string()))]);
   let channel = post("/users/@me/channels".to_owned(), person)
      .await?
      .get("id")
      .and_then(|id| id.unsigned().or_else(|| id.text()?.parse().ok()))
      .ok_or_else(|| "Discord gave no DM to write in".to_owned())?;
   let body = json::object([("content", json::string(text))]);
   post(format!("/channels/{channel}/messages"), body).await.map(drop)
}

async fn join(asked: &str) -> String {
   let rows = sql(VOICE_CHANNELS.to_owned(), Vec::new()).await.map(|found| found.rows);
   let found = rows.unwrap_or_default().iter().find_map(|row| {
      let name = text(row.get(1)).filter(|name| logic::is_channel(name, asked))?;
      let key = text(row.first())?;
      let (guild, channel) = key.split_once(':')?;
      Some((guild.parse::<u64>().ok()?, channel.parse::<u64>().ok()?, name))
   });
   let Some((guild, channel, name)) = found else {
      return format!("I couldn't find a voice channel called \"{asked}\".");
   };
   if !sure(format!("Join {name}?"), "Everyone in it will see you.".to_owned(), "Join").await {
      return "Okay, I didn't join.".to_owned();
   }
   match voice::join(Some(guild), channel).await {
      Ok(()) => format!("Joined {name}."),
      Err(err) => format!("I couldn't join {name} ({}).", err.name()),
   }
}

async fn act(task: Task, friends: &[Friend]) -> String {
   let missing = |name: &str| format!("I couldn't find \"{name}\" in your friends list.");
   match task {
      Task::Join { channel } => join(&channel).await,
      Task::Call { to } => logic::find_friend(friends, &to).map_or_else(
         || missing(&to),
         |friend| format!("I can't start calls. Open your DM with {} to call them.", friend.name()),
      ),
      Task::Message { to, text } => {
         let Some(friend) = logic::find_friend(friends, &to) else {
            return missing(&to);
         };
         let name = friend.name();
         if !sure(format!("Send this to {name}?"), text.clone(), "Send").await {
            return "Okay, I didn't send it.".to_owned();
         }
         match message(friend, &text).await {
            Ok(()) => format!("Message sent to {name}."),
            Err(err) => format!("I couldn't message {name}: {err}."),
         }
      },
   }
}

/// Does what `asked` wants done in Discord and says how it went, or none when it is a question.
pub async fn run(options: &Options, asked: &str) -> Option<String> {
   if !logic::may_be_task(asked) {
      return None;
   }
   let friends = friends().await;
   let names: Vec<&str> = friends.iter().map(Friend::name).collect();
   let turn = Turn { mine: true, text: asked.to_owned(), pictures: Vec::new() };
   let prompt = logic::task_prompt(&names.join(", "));
   let answer = complete(options, &prompt, 0.0, &[turn], Some(200)).await.ok()?;
   let json = Value::parse(logic::bare_json(&answer))?;
   let field = |key: &str| json.get(key).and_then(|value| value.text()).unwrap_or_default();
   let task = Task::new(&field("type"), &field("target"), &field("message"))?;
   Some(act(task, &friends).await)
}
