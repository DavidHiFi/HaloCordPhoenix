mod logic;

use std::cell::{
   Cell,
   RefCell,
};

use logic::{
   Server,
   Servers,
   Tally,
};
use sunbird::plugin::{
   commands::{
      Command,
      Outcome,
      register,
   },
   discord::get,
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   gateway::{
      Filter,
      GatewayError,
      Payload,
      Subscription,
      subscribe,
   },
   host::{
      current_user,
      now,
      sleep,
   },
   json::{
      Kind,
      Value,
   },
   types::Place,
   ui::{
      Action,
      Choice,
      MenuAction,
      MenuTarget,
      add_menu_action,
      choose,
      notify,
      toast,
   },
};
use sunbird_sdk::Event;

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "command",
      title = "Command name",
      description = "The name you type after the slash",
      default = "prune"
   )]
   name:    String,
   #[setting(
      key = "menuRow",
      title = "Server menu row",
      description = "Add \"Prune servers from here\" to the right-click menu on a server",
      default = true
   )]
   menu:    bool,
   #[setting(
      key = "counts",
      title = "Count your messages",
      description = "Ask Discord's search how many messages you sent in each server, in total and this week",
      default = true
   )]
   counts:  bool,
   #[setting(
      key = "confirm",
      title = "Ask before leaving",
      description = "Ask once more before leaving each server. Getting back in needs a new invite",
      default = true
   )]
   confirm: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, sunbird_sdk::Tag)]
enum Hook {
   Prune,
   Menu,
   Ready,
   Guild,
   GuildGone,
}

#[derive(Default)]
struct State {
   servers: Servers,
   hooks:   Vec<Subscription>,
   command: Option<Command>,
   row:     Option<Action>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::default();
   static RUNNING: Cell<bool> = const { Cell::new(false) };
}

fn id(json: &Value, key: &str) -> Option<u64> {
   json.get(key)?.unsigned()
}

fn field(guild: &Value, key: &str) -> Option<Value> {
   guild.get("properties").and_then(|inner| inner.get(key)).or_else(|| guild.get(key))
}

fn remember(state: &mut State, guild: &Value) {
   let Some(guild_id) = id(guild, "id") else {
      return;
   };
   if guild.get("unavailable").and_then(|flag| flag.boolean()) == Some(true) {
      return;
   }
   let name = field(guild, "name").and_then(|name| name.text()).unwrap_or_default();
   let owner = field(guild, "owner_id").and_then(|owner| owner.unsigned());
   let members = guild.get("member_count").and_then(|count| count.unsigned());
   state.servers.put(guild_id, Server { name, owner, members });
}

fn choice(label: &str, danger: bool) -> Choice {
   Choice { label: label.to_owned(), icon: None, danger }
}

/// How many messages Discord's search finds, or none when it would not say.
async fn search(path: String) -> Option<u64> {
   for _ in 0..2 {
      let response = get(path.clone()).await.ok()?;
      let body = Value::parse(&response.body);
      match response.status {
         200 => return body?.get("total_results")?.unsigned(),
         429 => {
            let wait = body
               .and_then(|body| body.get("retry_after"))
               .and_then(|after| after.number())
               .unwrap_or(2.0);
            #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped")]
            sleep((wait.clamp(0.5, 30.0) * 1000.0) as u32).await;
         },
         _ => return None,
      }
   }
   None
}

async fn leave(guild: u64) -> bool {
   let request = Write {
      method: WriteMethod::Delete,
      path:   format!("/users/@me/guilds/{guild}"),
      body:   Some(r#"{"lurking":false}"#.to_owned()),
   };
   send(request).await.is_ok_and(|response| (200..300).contains(&response.status))
}

/// Walks the servers one card at a time. Returns the summary.
async fn review(first: Option<u64>) -> String {
   let Some(me) = current_user() else {
      return "Server Pruner: Discord has not said who you are yet. Try again soon.".to_owned();
   };
   if RUNNING.replace(true) {
      return "Server Pruner is already open.".to_owned();
   }
   let queue = STATE.with_borrow(|state| state.servers.queue(me, first));
   let mut tally = Tally::default();
   let mut stopped = false;
   let total = queue.len();
   for (at, (guild, name, members)) in queue.into_iter().enumerate() {
      let options = Options::load();
      let (sent, recent) = if options.counts {
         let mine = format!("/guilds/{guild}/messages/search?author_id={me}");
         let week = format!("{mine}&min_id={}", logic::week_ago(now()));
         (search(mine).await, search(week).await)
      } else {
         (None, None)
      };
      let title = format!("{name} ({}/{total})", at + 1);
      let body = logic::card(members, sent, recent);
      let buttons = vec![choice("Keep", false), choice("Leave", true), choice("Stop", false)];
      match choose(Some(title), Some(body), buttons).await {
         Some(0) => tally.kept += 1,
         Some(1) => {
            let sure = !options.confirm || {
               let ask = format!("Leave {name}? You need a new invite to get back in.");
               let buttons = vec![choice("Leave", true), choice("Keep it", false)];
               choose(Some("Leave this server?".to_owned()), Some(ask), buttons).await == Some(0)
            };
            if !sure {
               tally.kept += 1;
            } else if leave(guild).await {
               tally.left.push(name);
            } else {
               tally.failed.push(name);
            }
         },
         _ => {
            stopped = at + 1 < total;
            break;
         },
      }
   }
   RUNNING.set(false);
   if total == 0 {
      return "Server Pruner: no servers to go through. Servers you own are skipped.".to_owned();
   }
   tally.summary(stopped)
}

fn place_command(name: &str) {
   STATE.with_borrow_mut(|state| state.command = None);
   let name: String = name
      .trim()
      .trim_start_matches('/')
      .chars()
      .filter(|letter| letter.is_ascii_alphanumeric() || matches!(letter, '-' | '_'))
      .collect::<String>()
      .to_ascii_lowercase();
   let name = if name.is_empty() { "prune".to_owned() } else { name };
   let about = "Go through your servers one by one and pick which to leave";
   match register(Hook::Prune.into(), &name, about, None) {
      Ok(command) => STATE.with_borrow_mut(|state| state.command = Some(command)),
      Err(err) => toast(&format!("Server Pruner: /{name} is unavailable ({err:?})")),
   }
}

fn place_row(on: bool) {
   STATE.with_borrow_mut(|state| state.row = None);
   if !on {
      return;
   }
   let row = MenuAction {
      row:         choice("Prune servers from here", false),
      priority:    0,
      conditional: false,
      children:    Vec::new(),
   };
   // Phones have no server menu, so the command is the way in there.
   if let Ok(action) = add_menu_action(Hook::Menu.into(), MenuTarget::Guild, &row) {
      STATE.with_borrow_mut(|state| state.row = Some(action));
   }
}

struct ServerPruner;

#[sunbird_sdk::plugin(
   settings: Options,
   tags: Hook,
   grants: [gateway, discord_read, discord_write],
   description: "Goes through your servers one at a time, with your message counts, to keep or leave",
   version: "0.1.0",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for ServerPruner {
   async fn init() -> Result<(), String> {
      let all = || Filter { channel: None, guild: None, author: None };
      let gateway = |err: GatewayError| err.name().to_owned();
      let hooks = vec![
         subscribe(Hook::Ready.into(), Event::Ready.name(), all()).map_err(gateway)?,
         subscribe(Hook::Guild.into(), Event::GuildCreate.name(), all()).map_err(gateway)?,
         subscribe(Hook::Guild.into(), "GUILD_UPDATE", all()).map_err(gateway)?,
         subscribe(Hook::GuildGone.into(), Event::GuildDelete.name(), all()).map_err(gateway)?,
      ];
      STATE.with_borrow_mut(|state| state.hooks = hooks);
      let options = Options::load();
      place_command(&options.name);
      place_row(options.menu);
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, options: Options) {
      match key {
         OptionsKey::Name => place_command(&options.name),
         OptionsKey::Menu => place_row(options.menu),
         _ => {},
      }
   }

   async fn gateway_event(tag: Hook, payload: &Payload) {
      let json = payload.json();
      STATE.with_borrow_mut(|state| match tag {
         Hook::Ready => {
            state.servers.clear();
            if let Some(guilds) = json.get("guilds").filter(|list| list.kind() == Kind::Array) {
               for guild in guilds.items() {
                  remember(state, &guild);
               }
            }
         },
         Hook::Guild => remember(state, &json),
         Hook::GuildGone => {
            if let Some(guild) = id(&json, "id") {
               state.servers.forget(guild);
            }
         },
         Hook::Prune | Hook::Menu => {},
      });
   }

   async fn command(_tag: Hook, _args: String, _place: Place) -> Outcome {
      Outcome::Reply(review(None).await)
   }

   async fn menu_action(_tag: Hook, _child: Option<u32>, _target: MenuTarget, id: u64) {
      let summary = review(Some(id)).await;
      notify("Server Pruner", Some(&summary), false);
   }
}
