mod logic;

use std::cell::RefCell;

use logic::Gif;
use sunbird::plugin::{
   commands::{
      Command,
      Outcome,
      register,
   },
   discord::get,
   http::{
      Method,
      Request,
      fetch,
   },
   log::{
      Level,
      write,
   },
   types::Place,
   ui::{
      copy,
      notify,
      toast,
   },
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "newestFirst",
      title = "Newest first",
      description = "List the GIFs you saved most recently at the top",
      default = false
   )]
   newest_first: bool,
   #[setting(
      key = "commands",
      title = "Add /savegifs and /saveworkinggifs",
      description = "The commands that copy your favourite GIF links",
      default = true
   )]
   commands:     bool,
}

#[derive(Clone, Copy, sunbird_sdk::Tag)]
enum Hook {
   All,
   Working,
}

#[derive(sunbird_sdk::FromJson)]
struct Proto {
   settings: Option<String>,
}

const TITLE: &str = "Save Favorite GIFs";
/// A toast every this many GIFs while testing them.
const PROGRESS_EVERY: usize = 50;

thread_local! {
   static COMMANDS: RefCell<Vec<Command>> = const { RefCell::new(Vec::new()) };
}

fn offer(wanted: bool) {
   COMMANDS.with_borrow_mut(|commands| {
      commands.clear();
      if !wanted {
         return;
      }
      let rows = [
         (Hook::All, "savegifs", "Copy all your favourite GIF links"),
         (
            Hook::Working,
            "saveworkinggifs",
            "Test your favourite GIFs and copy the links that still work",
         ),
      ];
      for (hook, name, description) in rows {
         match register(hook.into(), name, description, None) {
            Ok(command) => commands.push(command),
            Err(err) => write(Level::Info, &format!("no /{name}: {err:?}")),
         }
      }
   });
}

async fn favorites() -> Result<Vec<Gif>, &'static str> {
   let response = get("/users/@me/settings-proto/2".to_owned())
      .await
      .map_err(|_| "Could not reach Discord")?;
   if response.status != 200 {
      return Err("Discord did not send your GIF list");
   }
   let encoded = Proto::parse(&response.body)
      .and_then(|proto| proto.settings)
      .ok_or("Discord sent an unexpected answer")?;
   let bytes = logic::base64(&encoded).ok_or("Discord sent an unexpected answer")?;
   let gifs = logic::favorites(&bytes).ok_or("Discord sent an unexpected answer")?;
   Ok(logic::ordered(gifs, Options::load().newest_first))
}

async fn works(url: &str) -> bool {
   for method in [Method::Head, Method::Get] {
      let request = Request {
         method,
         url: url.to_owned(),
         headers: vec![],
         body: None,
      };
      match fetch(request).await {
         Ok(response) => return (200..300).contains(&response.status),
         Err(_) => continue,
      }
   }
   false
}

fn save(gifs: &[Gif]) {
   copy(&logic::listing(gifs));
}

async fn save_all() -> Outcome {
   match favorites().await {
      Ok(gifs) if gifs.is_empty() => Outcome::Reply("No favourite GIFs found".to_owned()),
      Ok(gifs) => {
         save(&gifs);
         Outcome::Reply(format!("Copied {} favourite GIF links, one per line", gifs.len()))
      },
      Err(why) => Outcome::Reply(why.to_owned()),
   }
}

async fn save_working() -> Outcome {
   let gifs = match favorites().await {
      Ok(gifs) if gifs.is_empty() => return Outcome::Reply("No favourite GIFs found".to_owned()),
      Ok(gifs) => gifs,
      Err(why) => return Outcome::Reply(why.to_owned()),
   };
   let total = gifs.len();
   toast(&format!("Testing {total} GIFs. This may take a moment"));
   let mut working = Vec::new();
   for (index, gif) in gifs.into_iter().enumerate() {
      if works(&gif.url).await {
         working.push(gif);
      }
      if (index + 1) % PROGRESS_EVERY == 0 && index + 1 < total {
         toast(&format!("Tested {} of {total} GIFs", index + 1));
      }
   }
   if working.is_empty() {
      return Outcome::Reply("None of your saved GIFs seem to work".to_owned());
   }
   save(&working);
   let broken = total - working.len();
   notify(
      TITLE,
      Some(&format!(
         "Left out {broken} possibly broken GIFs. Copied {} working GIF links",
         working.len()
      )),
      false,
   );
   Outcome::None
}

struct SaveFavoriteGifs;

#[sunbird_sdk::plugin(
   tags: Hook,
   settings: Options,
   grants: [discord_read, http],
   description: "Copy your favourite GIF links, or only the ones that still load",
   version: "0.1.0",
   author: "HaloCord (from Equicord's SaveFavoriteGIFs by thororen)",
   enabled: false,
)]
impl Plugin for SaveFavoriteGifs {
   async fn init() -> Result<(), String> {
      offer(Options::load().commands);
      Ok(())
   }

   async fn command(tag: Hook, _args: String, _place: Place) -> Outcome {
      match tag {
         Hook::All => save_all().await,
         Hook::Working => save_working().await,
      }
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      if let OptionsKey::Commands = key {
         offer(options.commands);
      }
   }
}
