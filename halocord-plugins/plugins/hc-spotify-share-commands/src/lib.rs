mod logic;

use std::cell::RefCell;

use logic::Track;
use sunbird::plugin::{
   commands::{
      Argument,
      Command,
      Outcome,
      Parameter,
      ParameterKind,
      Value as CommandValue,
      declare,
   },
   discord::get,
   http::{
      Method,
      Request,
      fetch,
   },
   json::Value,
   log::{
      Level,
      write,
   },
   types::Place,
};

#[derive(Default)]
struct State {
   commands: Vec<Command>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

async fn discord_json(path: String) -> Result<Value, String> {
   let response = get(path).await.map_err(|err| err.name().to_owned())?;
   if !(200..300).contains(&response.status) {
      return Err(format!("Discord answered {}", response.status));
   }
   Value::parse(&response.body).ok_or_else(|| "Discord sent something unreadable".to_owned())
}

/// What is playing on the Spotify account linked to Discord, read with the
/// token Discord keeps for it, as Discord's own Spotify player does. The token
/// lives only for this call.
async fn playing() -> Result<Option<Track>, String> {
   let connections = discord_json("/users/@me/connections".to_owned()).await?;
   let account = connections
      .items()
      .into_iter()
      .find(|each| each.get("type").and_then(|kind| kind.text()).as_deref() == Some("spotify"))
      .and_then(|each| each.get("id")?.text());
   let Some(account) = account else {
      return Ok(None);
   };
   let token = discord_json(format!(
      "/users/@me/connections/spotify/{account}/access-token"
   ))
   .await?
   .get("access_token")
   .and_then(|token| token.text())
   .ok_or_else(|| "Discord gave no Spotify access".to_owned())?;
   let response = fetch(Request {
      method:  Method::Get,
      url:     "https://api.spotify.com/v1/me/player/currently-playing".to_owned(),
      headers: vec![("Authorization".to_owned(), format!("Bearer {token}"))],
      body:    None,
   })
   .await
   .map_err(|err| format!("{err:?}"))?;
   if response.status == 204 {
      return Ok(None);
   }
   if !(200..300).contains(&response.status) {
      return Err(format!("Spotify answered {}", response.status));
   }
   let Some(item) =
      Value::parse(&String::from_utf8_lossy(&response.body)).and_then(|body| body.get("item"))
   else {
      return Ok(None);
   };
   let local = item
      .get("is_local")
      .and_then(|local| local.boolean())
      .unwrap_or(false);
   let artist_url = item
      .get("artists")
      .and_then(|artists| artists.items().into_iter().next())
      .and_then(|artist| artist.get("external_urls")?.get("spotify")?.text());
   Ok(Some(Track {
      id: item.get("id").and_then(|id| id.text()).filter(|_| !local),
      album: item.get("album").and_then(|album| album.get("id")?.text()),
      artist_url,
   }))
}

struct SpotifyShareCommands;

#[sunbird_sdk::plugin(
   grants: [discord_read, http],
   enabled: false,
   warning: "Sends a message as you, and reads what is playing from Spotify through the Spotify \
             account linked to your Discord",
   description: "Share your current Spotify track, album or artist via slash command (/track, \
                 /album, /artist)",
   version: "0.1.0",
   author: "DavidHiFi",
)]
impl Plugin for SpotifyShareCommands {
   async fn init() -> Result<(), String> {
      let mut commands = Vec::new();
      for (tag, name) in (0u32..).zip(logic::NAMES) {
         let parameter = Parameter {
            name:        "message".to_owned(),
            description: "Add a message".to_owned(),
            kind:        ParameterKind::Text,
            required:    false,
         };
         match declare(tag, name, &logic::description(name), None, &[parameter]) {
            Ok(command) => commands.push(command),
            Err(err) => write(Level::Warn, &format!("/{name}: {err:?}")),
         }
      }
      STATE.with_borrow_mut(|state| state.commands = commands);
      Ok(())
   }

   async fn command_with(tag: u32, arguments: Vec<Argument>, _place: Place) -> Outcome {
      let Some(name) = logic::NAMES.get(tag as usize) else {
         return Outcome::None;
      };
      let message = arguments.into_iter().find_map(|argument| {
         match argument.value {
            CommandValue::Text(text) if argument.name == "message" => Some(text),
            _ => None,
         }
      });
      let track = match playing().await {
         Ok(track) => track,
         Err(err) => {
            write(Level::Warn, &format!("spotify: {err}"));
            return Outcome::Reply(format!("Could not reach Spotify ({err})"));
         },
      };
      match logic::link(name, track.as_ref()) {
         Ok(link) => Outcome::Send(logic::compose(message.as_deref(), &link)),
         Err(reply) => Outcome::Reply(reply.to_owned()),
      }
   }
}
