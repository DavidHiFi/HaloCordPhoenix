mod logic;

use std::{
   cell::RefCell,
   collections::{
      HashMap,
      HashSet,
   },
};

use logic::{
   Cell as Square,
   Game,
   Kind,
   Move,
   Outcome,
   Payload,
   Phase,
   Pool,
   RPS_NAMES,
   SQUARES,
};
use sunbird::plugin::{
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   entities::Message,
   gateway::{
      Filter,
      Payload as Delivery,
      Subscription,
      subscribe,
   },
   host::{
      current_user,
      defer,
      now,
      sleep,
   },
   json::Value,
   storage,
   stores::{
      Cell,
      sql,
   },
   ui::{
      Action,
      Choice,
      Decorator,
      MenuAction,
      MenuTarget,
      MessageAction,
      Piece,
      Rendered,
      add_menu_action,
      add_message_action,
      choose,
      decorate,
      toast,
   },
};
use sunbird_sdk::{
   Decoration,
   Event,
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "menuLabel",
      title = "Person menu row",
      description = "The row on a person's right-click menu that starts a game with them",
      default = "Play a game"
   )]
   menu_label:   String,
   #[setting(
      key = "actionLabel",
      title = "Message menu row",
      description = "The row on a game message's menu that makes your move",
      default = "Play"
   )]
   action_label: String,
   #[setting(
      key = "autoReveal",
      title = "Reveal by itself",
      description = "In rock, paper, scissors, show your sealed move as soon as they pick, without pressing Play",
      default = true
   )]
   auto_reveal:  bool,
   #[setting(
      key = "tttText",
      title = "Tic-tac-toe invite text",
      description = "The visible text of a tic-tac-toe invite. The game itself rides along hidden",
      default = "Tic-tac-toe, play with me!"
   )]
   ttt_text:     String,
   #[setting(
      key = "rpsText",
      title = "Rock, paper, scissors invite text",
      description = "The visible text of a rock, paper, scissors invite",
      default = "Rock, paper, scissors, play with me!"
   )]
   rps_text:     String,
   #[setting(
      key = "moveText",
      title = "Move text",
      description = "The visible text of each move message",
      default = "(game move)"
   )]
   move_text:    String,
}

const BOARD: u32 = 0;
const PLAY: u32 = 1;
const START: u32 = 2;
const CREATED: u32 = 3;
const SCAN_GAP: u64 = 3_000;
const MARKER: &str = "\u{2063}\u{200d}\u{2063}";

#[derive(Default)]
struct State {
   /// Each game's messages, sorted by id.
   games:    HashMap<String, Vec<Move>>,
   channel:  HashMap<String, u64>,
   /// Every game message's game.
   owner:    HashMap<u64, String>,
   /// Messages already looked for in the cache.
   checked:  HashSet<u64>,
   /// A cache scan is waiting to run.
   queued:   bool,
   scanned:  u64,
   pool:     Option<Pool>,
   saved_at: Option<u64>,
   board:    Option<Decorator>,
   rows:     Vec<Action>,
   feed:     Option<Subscription>,
}

thread_local! {
   static STATE: RefCell<State> = RefCell::new(State::default());
}

fn choice(label: &str) -> Choice {
   Choice {
      label:  label.to_owned(),
      icon:   None,
      danger: false,
   }
}

fn redraw(id: Option<u64>) {
   STATE.with_borrow(|state| {
      if let Some(board) = &state.board {
         board.invalidate(id);
      }
   });
}

fn pool_mut<T>(at: u64, draw: bool, f: impl FnOnce(&mut Pool) -> T) -> T {
   STATE.with_borrow_mut(|state| {
      let pool = state.pool.get_or_insert_with(|| {
         storage::get("pool")
            .and_then(|text| Pool::from_hex(text.trim_matches('"')))
            .unwrap_or_else(|| Pool::new(format!("{}:{:?}", now(), current_user()).as_bytes()))
      });
      let out = f(pool);
      if logic::checkpoint_due(state.saved_at, at, draw)
         && storage::set("pool", &logic::quoted(&pool.to_hex())).is_ok()
      {
         state.saved_at = Some(at);
      }
      out
   })
}

/// Adds a message to its game. Returns the game's previous last message when the game changed.
fn add(channel: u64, mv: Move) -> Option<Option<u64>> {
   STATE.with_borrow_mut(|state| {
      let game = mv.payload.game.clone();
      let moves = state.games.entry(game.clone()).or_default();
      if moves.iter().any(|m| m.id == mv.id) {
         return None;
      }
      let before = moves.last().map(|m| m.id);
      state.owner.insert(mv.id, game.clone());
      moves.push(mv);
      moves.sort_by_key(|m| m.id);
      state.channel.insert(game, channel);
      Some(before)
   })
}

fn text(cell: Cell) -> Option<String> {
   match cell {
      Cell::Text(text) => Some(text),
      Cell::Blob(bytes) => String::from_utf8(bytes).ok(),
      Cell::Integer(number) => Some(number.to_string()),
      _ => None,
   }
}

/// Reads every game message in DMs from the cache. Keys are `channel:message`, 20 digits each.
async fn scan() {
   let query = "SELECT k, json_extract(CAST(v AS TEXT), '$.author.id'), json_extract(CAST(v AS TEXT), '$.content') \
                FROM messages WHERE json_extract(CAST(v AS TEXT), '$.guild_id') IS NULL \
                AND instr(json_extract(CAST(v AS TEXT), '$.content'), ?) > 0";
   let Ok(rows) = sql(query.to_owned(), vec![MARKER.to_owned()]).await else {
      return;
   };
   STATE.with_borrow_mut(|state| state.scanned = now());
   for row in rows.rows {
      let mut cells = row.into_iter().map(text);
      let (Some(Some(key)), Some(Some(author)), Some(Some(content))) = (cells.next(), cells.next(), cells.next()) else {
         continue;
      };
      let mut parts = key.split(':').map(str::parse::<u64>);
      let (Some(Ok(channel)), Some(Ok(id)), Ok(author), Some(payload)) =
         (parts.next(), parts.next(), author.trim_matches('"').parse::<u64>(), logic::decode(&content))
      else {
         continue;
      };
      add(channel, Move {
         id,
         author,
         payload,
      });
   }
}

/// Runs one cache scan soon, at most one every few seconds however many messages ask.
fn queue_scan(id: u64) {
   let start = STATE.with_borrow_mut(|state| {
      let fresh = state.checked.insert(id) && !state.owner.contains_key(&id);
      let start = fresh && !state.queued;
      state.queued |= start;
      start
   });
   if start {
      defer(BOARD, 0);
   }
}

/// The game a message is the latest move of.
fn latest(id: u64) -> Option<(String, Game)> {
   STATE.with_borrow(|state| {
      let name = state.owner.get(&id)?;
      let moves = state.games.get(name)?;
      if moves.last()?.id != id {
         return None;
      }
      Some((name.clone(), logic::derive(moves)?))
   })
}

fn pending(game: &str) -> Option<(u32, String)> {
   let value = Value::parse(&storage::get(&format!("p:{game}"))?)?;
   let mv = u32::try_from(value.get("m")?.unsigned()?).ok()?;
   Some((mv, value.get("x")?.text()?))
}

fn status(game: &Game, me: u64, name: &str) -> String {
   let who = |id: u64| if id == me { "you".to_owned() } else { format!("<@{id}>") };
   match game {
      Game::Ttt(t) => {
         let mut out = format!("**Tic-tac-toe** {} (X) against {} (O)\n{}\n", who(t.vs), who(t.starter), logic::board(&t.board));
         out.push_str(&match (t.valid, t.winner, t.draw, t.next) {
            (false, ..) => "This game got tangled. Start a fresh one.".to_owned(),
            (_, Some(w), ..) if w == me => "You win!".to_owned(),
            (_, Some(w), ..) => format!("<@{w}> wins!"),
            (_, _, true, _) => "It's a draw!".to_owned(),
            (_, _, _, Some(n)) if n == me => "Your turn. Pick Play on this message's menu.".to_owned(),
            (_, _, _, Some(n)) => format!("Waiting for <@{n}>."),
            _ => String::new(),
         });
         out
      },
      Game::Rps(r) => {
         let out = "**Rock, paper, scissors**\n".to_owned();
         let line = match (r.valid, r.phase) {
            (false, _) => "This game got tangled. Start a fresh one.".to_owned(),
            (_, Phase::WaitCounter) if r.vs == me => {
               format!("<@{}> sealed a move. Pick Play on this message's menu to choose yours.", r.starter)
            },
            (_, Phase::WaitCounter) => format!("Your move is sealed. Waiting for <@{}> to pick.", r.vs),
            (_, Phase::WaitReveal) if r.starter == me => {
               if pending(name).is_some() {
                  format!("<@{}> picked. Pick Play on this message's menu to reveal.", r.vs)
               } else {
                  "Your sealed move was lost on this device. Call it a draw.".to_owned()
               }
            },
            (_, Phase::WaitReveal) => format!("You picked. Waiting for <@{}> to reveal.", r.starter),
            (_, Phase::Done) => {
               let (Some(a), Some(b), Some(nonce)) = (r.reveal, r.counter, r.nonce.as_deref()) else {
                  return out;
               };
               let mut line = format!(
                  "{} played {}, {} played {}. ",
                  who(r.starter),
                  RPS_NAMES[a as usize],
                  who(r.vs),
                  RPS_NAMES[b as usize]
               );
               if logic::seal(a, nonce) != r.commit {
                  line.push_str(&format!("The reveal doesn't match the sealed move, so {} cheated.", who(r.starter)));
               } else {
                  line.push_str(&match logic::rps_winner(a, b) {
                     Outcome::Draw => "It's a draw!".to_owned(),
                     Outcome::Starter if r.starter == me => "You win!".to_owned(),
                     Outcome::Vs if r.vs == me => "You win!".to_owned(),
                     Outcome::Starter => format!("<@{}> wins!", r.starter),
                     Outcome::Vs => format!("<@{}> wins!", r.vs),
                  });
               }
               line
            },
         };
         out + &line
      },
   }
}

async fn post(channel: u64, content: String) -> bool {
   let request = Write {
      method: WriteMethod::Post,
      path:   format!("/channels/{channel}/messages"),
      body:   Some(format!("{{\"content\":{}}}", logic::quoted(&content))),
   };
   match send(request).await {
      Ok(response) if (200..300).contains(&response.status) => true,
      Ok(response) => {
         toast(&format!("Mini games: Discord refused the message (HTTP {})", response.status));
         false
      },
      Err(err) => {
         toast(&format!("Mini games: couldn't send ({})", err.name()));
         false
      },
   }
}

async fn dm_channel(user: u64) -> Option<u64> {
   let request = Write {
      method: WriteMethod::Post,
      path:   "/users/@me/channels".to_owned(),
      body:   Some(format!("{{\"recipient_id\":\"{user}\"}}")),
   };
   let response = send(request).await.ok()?;
   Value::parse(&response.body)?.get("id")?.text()?.parse().ok()
}

/// Starts a game with `user`: 0 is tic-tac-toe, 1 to 3 rock, paper, scissors with that move.
async fn start(user: u64, pick: u32) {
   if Some(user) == current_user() {
      toast("Mini games: you can't play against yourself");
      return;
   }
   let Some(channel) = dm_channel(user).await else {
      toast("Mini games: couldn't open a DM with them");
      return;
   };
   let options = Options::load();
   let at = now();
   let game = pool_mut(at, true, |pool| pool.game_id(&at.to_le_bytes()));
   let (payload, fallback) = if pick == 0 {
      (
         Payload {
            kind: Kind::Ttt,
            game,
            step: 0,
            vs: Some(user),
            mv: None,
            commit: None,
            nonce: None,
         },
         options.ttt_text,
      )
   } else {
      let mv = pick - 1;
      let at = now();
      let nonce = pool_mut(at, true, |pool| pool.nonce(&at.to_le_bytes()));
      let _ = storage::set(&format!("p:{game}"), &format!("{{\"m\":{mv},\"x\":{}}}", logic::quoted(&nonce)));
      (
         Payload {
            kind: Kind::Rps,
            commit: Some(logic::seal(mv, &nonce)),
            game,
            step: 0,
            vs: Some(user),
            mv: None,
            nonce: None,
         },
         options.rps_text,
      )
   };
   let name = payload.game.clone();
   if post(channel, logic::encode(&payload, &fallback)).await {
      toast(if pick == 0 { "Tic-tac-toe started. They go first" } else { "Your move is sealed. Waiting for them" });
   } else if pick != 0 {
      storage::delete(&format!("p:{name}"));
   }
}

async fn pick_and_start(user: u64) {
   let mut options = vec![choice("Tic-tac-toe, they go first")];
   options.extend(RPS_NAMES.iter().map(|name| choice(&format!("Rock, paper, scissors: play {name}"))));
   if let Some(pick) = choose(Some("Play a game".to_owned()), None, options).await {
      start(user, pick).await;
   }
}

async fn reveal(name: &str, channel: u64, step: u32) {
   let Some((mv, nonce)) = pending(name) else {
      toast("Mini games: your sealed move was lost on this device");
      return;
   };
   let payload = Payload {
      kind: Kind::Rps,
      game: name.to_owned(),
      step,
      vs: None,
      mv: Some(mv),
      commit: None,
      nonce: Some(nonce),
   };
   if post(channel, logic::encode(&payload, &Options::load().move_text)).await {
      storage::delete(&format!("p:{name}"));
   }
}

fn register(options: &Options) {
   let mut rows = Vec::new();
   let play = MessageAction {
      row:         choice(&options.action_label),
      priority:    0,
      conditional: true,
      children:    Vec::new(),
   };
   rows.extend(add_message_action(PLAY, &play).ok());
   let mut children = vec![choice("Tic-tac-toe")];
   children.extend(RPS_NAMES.iter().map(|name| choice(&format!("Rock, paper, scissors: {name}"))));
   let menu = MenuAction {
      row: choice(&options.menu_label),
      priority: 0,
      conditional: false,
      children,
   };
   // Phones have no person menu; the message row still works there.
   rows.extend(add_menu_action(START, MenuTarget::User, &menu).ok());
   STATE.with_borrow_mut(|state| state.rows = rows);
}

struct MiniGames;

#[sunbird_sdk::plugin(
   settings: Options,
   grants: [gateway, discord_write],
   description: "Play tic-tac-toe and rock, paper, scissors in DMs, with HaloCord or TestCord users",
   version: "0.1.1",
   author: "DavidHiFi",
   enabled: false,
)]
impl Plugin for MiniGames {
   async fn init() -> Result<(), String> {
      let options = Options::load();
      let board = decorate(BOARD, Decoration::MessageContentMarkup.name(), 0).map_err(|err| err.name().to_owned())?;
      let feed = subscribe(CREATED, Event::MessageCreate.name(), Filter {
         channel: None,
         guild:   None,
         author:  None,
      })
      .map_err(|err| err.name().to_owned())?;
      STATE.with_borrow_mut(|state| {
         state.board = Some(board);
         state.feed = Some(feed);
      });
      register(&options);
      Ok(())
   }

   async fn setting_changed(key: OptionsKey, settings: Options) {
      if matches!(key, OptionsKey::MenuLabel | OptionsKey::ActionLabel) {
         STATE.with_borrow_mut(|state| state.rows.clear());
         register(&settings);
      }
   }

   async fn gateway_event(_tag: u32, payload: &Delivery) {
      let (Some(id), Some(channel), Some(author)) = (payload.id(), payload.channel(), payload.author()) else {
         return;
      };
      let at = now();
      let mut input = [0; 16];
      input[..8].copy_from_slice(&id.to_le_bytes());
      input[8..].copy_from_slice(&at.to_le_bytes());
      pool_mut(at, false, |pool| pool.stir(&input));
      if payload.guild().is_some() {
         return;
      }
      let Some(game) = payload.content().as_deref().and_then(logic::decode) else {
         return;
      };
      let name = game.game.clone();
      let Some(before) = add(channel, Move {
         id,
         author,
         payload: game,
      }) else {
         return;
      };
      redraw(before);
      redraw(Some(id));
      // They countered my sealed move: reveal it.
      if Options::load().auto_reveal
         && let Some((_, Game::Rps(r))) = latest(id)
         && r.valid
         && r.phase == Phase::WaitReveal
         && Some(r.starter) == current_user()
         && pending(&name).is_some()
      {
         reveal(&name, channel, 2).await;
      }
   }

   fn render(_tag: u32, id: u64) -> Option<Rendered> {
      let Some((name, game)) = latest(id) else {
         queue_scan(id);
         return None;
      };
      let me = current_user()?;
      Some(Rendered {
         pieces: vec![Piece {
            text:  status(&game, me, &name),
            color: None,
            icons: Vec::new(),
         }],
         tint:   None,
      })
   }

   async fn deferred(_tag: u32, _id: u64) {
      // Messages scroll in in bursts: wait out the burst, and space scans apart.
      let since = now().saturating_sub(STATE.with_borrow(|state| state.scanned));
      let wait = u32::try_from(SCAN_GAP.saturating_sub(since)).unwrap_or(0);
      sleep(wait.max(250)).await;
      STATE.with_borrow_mut(|state| state.queued = false);
      scan().await;
      redraw(None);
   }

   fn action_visible(_tag: u32, message: &Message) -> bool {
      let (Some(id), Some(me)) = (message.id(), current_user()) else {
         return false;
      };
      let Some((name, game)) = latest(id) else {
         return false;
      };
      let (starter, vs) = game.players();
      if me != starter && me != vs {
         return false;
      }
      match game {
         Game::Ttt(t) => !t.valid || t.next.is_none_or(|n| n == me),
         Game::Rps(r) => match r.phase {
            _ if !r.valid => true,
            Phase::WaitCounter => r.vs == me,
            Phase::WaitReveal => r.starter == me && pending(&name).is_some(),
            Phase::Done => true,
         },
      }
   }

   async fn message_action(_tag: u32, _child: Option<u32>, message: &Message) {
      let (Some(id), Some(me)) = (message.id(), current_user()) else {
         return;
      };
      let Some((name, game)) = latest(id) else {
         return;
      };
      let Some(channel) = STATE.with_borrow(|state| state.channel.get(&name).copied()) else {
         return;
      };
      let (starter, vs) = game.players();
      let opponent = if me == starter { vs } else { starter };
      let move_text = Options::load().move_text;
      let send_move = |kind: Kind, step: u32, mv: u32| Payload {
         kind,
         game: name.clone(),
         step,
         vs: None,
         mv: Some(mv),
         commit: None,
         nonce: None,
      };
      match game {
         Game::Ttt(t) if t.valid && t.next == Some(me) => {
            let free: Vec<usize> = (0..9).filter(|&at| t.board[at] == Square::Empty).collect();
            let rows = free.iter().map(|&at| choice(&format!("{} ({})", SQUARES[at], at + 1))).collect();
            let Some(pick) = choose(Some("Your move".to_owned()), None, rows).await else {
               return;
            };
            let Some(&square) = free.get(pick as usize) else {
               return;
            };
            #[expect(clippy::cast_possible_truncation, reason = "a square is 0 to 8")]
            let payload = send_move(Kind::Ttt, t.moves + 1, square as u32);
            post(channel, logic::encode(&payload, &move_text)).await;
         },
         Game::Rps(r) if r.valid && r.phase == Phase::WaitCounter && r.vs == me => {
            let rows = RPS_NAMES.iter().map(|n| choice(n)).collect();
            if let Some(pick) = choose(Some("Your move".to_owned()), None, rows).await {
               post(channel, logic::encode(&send_move(Kind::Rps, 1, pick.min(2)), &move_text)).await;
            }
         },
         Game::Rps(r) if r.valid && r.phase == Phase::WaitReveal && r.starter == me => {
            reveal(&name, channel, 2).await;
         },
         _ => pick_and_start(opponent).await,
      }
   }

   async fn menu_action(_tag: u32, child: Option<u32>, _target: MenuTarget, id: u64) {
      match child {
         Some(pick) => start(id, pick.min(3)).await,
         None => pick_and_start(id).await,
      }
   }
}
