mod logic;

use std::cell::RefCell;

use sunbird::plugin::{
   commands::{
      Argument,
      Command,
      Outcome,
      declare,
   },
   host::{
      defer,
      now,
      sleep,
   },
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
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "sendHeartbeats",
      title = "Send heartbeats",
      description = "Tell WakaTime you are using Discord, with your own key below",
      default = false
   )]
   send:     bool,
   #[setting(
      key = "apiKey",
      title = "WakaTime key",
      description = "Your own WakaTime key, starting with waka_. Nothing is sent while it is empty",
      default = "",
      secret
   )]
   key:      String,
   #[setting(
      key = "machineName",
      title = "Machine name",
      description = "The machine name WakaTime shows",
      default = "Discord"
   )]
   machine:  String,
   #[setting(
      key = "projectName",
      title = "Project name",
      description = "The project WakaTime counts Discord time under",
      default = "Discord"
   )]
   project:  String,
   #[setting(
      key = "intervalMinutes",
      title = "Minutes between heartbeats",
      description = "How often to tell WakaTime Discord is open, 1 to 15",
      default = 2.0
   )]
   interval: f64,
   #[setting(
      key = "debug",
      title = "Debug logging",
      description = "Write a line to Sunbird's log for every heartbeat sent",
      default = false
   )]
   debug:    bool,
}

#[derive(Default)]
struct State {
   command: Option<Command>,
   sent:    u32,
   last:    Option<(u64, String)>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

async fn heartbeat(options: &Options) -> String {
   let key = options.key.trim();
   if !logic::valid_key(key) {
      return "the key does not start with waka_".to_owned();
   }
   let mut headers = vec![
      ("Authorization".to_owned(), logic::authorization(key)),
      ("Content-Type".to_owned(), "application/json".to_owned()),
   ];
   headers.push(("X-Machine-Name".to_owned(), logic::clean_name(&options.machine, "Discord")));
   let project = logic::clean_name(&options.project, "Discord");
   let request = Request {
      method: Method::Post,
      url: logic::URL.to_owned(),
      headers,
      body: Some(logic::body(now(), &project).into_bytes()),
   };
   match fetch(request).await {
      Ok(response) if (200..300).contains(&response.status) => "sent".to_owned(),
      Ok(response) => format!("WakaTime answered {}", response.status),
      Err(err) => format!("no answer ({err:?})"),
   }
}

fn status() -> String {
   let options = Options::load();
   let state = if !options.send {
      "Heartbeats are off. Turn on Send heartbeats in the plugin's settings."
   } else if options.key.trim().is_empty() {
      "Heartbeats are on but no key is set, so nothing is sent."
   } else {
      "Heartbeats are on."
   };
   STATE.with_borrow(|stats| match &stats.last {
      None => format!("{state} None sent yet."),
      Some((at, result)) => {
         let ago = now().saturating_sub(*at) / 60_000;
         format!("{state} {} sent so far. The last try, {ago} min ago: {result}.", stats.sent)
      },
   })
}

struct Wakatime;

#[sunbird_sdk::plugin(
   platform: "desktop",
   settings: Options,
   grants: [http],
   description: "Counts your Discord time in WakaTime, with your own WakaTime key",
   version: "0.2.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for Wakatime {
   async fn init() -> Result<(), String> {
      let about = "Show whether WakaTime heartbeats are going out";
      let command = declare(0, "wakatime", about, None, &[]).map_err(|err| format!("{err:?}"))?;
      STATE.with_borrow_mut(|state| state.command = Some(command));
      defer(0, 0);
      Ok(())
   }

   async fn deferred(_tag: u32, _id: u64) {
      loop {
         let options = Options::load();
         if options.send && !options.key.trim().is_empty() {
            let result = heartbeat(&options).await;
            if result != "sent" {
               write(Level::Warn, &format!("wakatime: heartbeat failed: {result}"));
            } else if options.debug {
               write(Level::Info, "wakatime: heartbeat sent");
            }
            STATE.with_borrow_mut(|state| {
               if result == "sent" {
                  state.sent += 1;
               }
               state.last = Some((now(), result));
            });
         }
         let minutes = options.interval.clamp(1.0, 15.0);
         sleep((minutes * 60_000.0) as u32).await;
      }
   }

   async fn command_with(_tag: u32, _arguments: Vec<Argument>, _place: Place) -> Outcome {
      Outcome::Reply(status())
   }
}
