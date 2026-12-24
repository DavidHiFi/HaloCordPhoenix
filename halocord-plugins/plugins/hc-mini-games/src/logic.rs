//! TestCord's MiniGames wire format, so games work between Sunbird and TestCord: a visible
//! fallback, then a marker, then the JSON payload spelled in zero-width characters.

const MARKER: &str = "\u{2063}\u{200d}\u{2063}";
const ZERO: char = '\u{200b}';
const ONE: char = '\u{200c}';

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
   Ttt,
   Rps,
}

impl Kind {
   #[must_use]
   pub const fn code(self) -> &'static str {
      match self {
         Self::Ttt => "ttt",
         Self::Rps => "rps",
      }
   }
}

/// One game message. `n` is the step: 0 starts, then moves count up.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Payload {
   pub kind:   Kind,
   pub game:   String,
   pub step:   u32,
   /// The invited player, on a start.
   pub vs:     Option<u64>,
   /// A square 0 to 8, or rock 0, paper 1, scissors 2.
   pub mv:     Option<u32>,
   /// The sealed move's SHA-256, on a rock paper scissors start.
   pub commit: Option<String>,
   /// The nonce that unseals it, on a reveal.
   pub nonce:  Option<String>,
}

fn hex(text: &str, min: usize, max: usize) -> bool {
   (min..=max).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn snowflake(text: &str) -> Option<u64> {
   ((17..=20).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_digit())).then(|| text.parse().ok())?
}

impl Payload {
   /// Checks it the way TestCord does, so neither side accepts what the other would refuse.
   #[must_use]
   pub fn valid(&self) -> bool {
      let id_ok = (6..=12).contains(&self.game.len())
         && self.game.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit());
      if !id_ok || self.step > 100 {
         return false;
      }
      match (self.kind, self.step) {
         (Kind::Ttt, 0) => self.vs.is_some(),
         (Kind::Ttt, _) => self.mv.is_some_and(|m| m <= 8),
         (Kind::Rps, 0) => self.vs.is_some() && self.commit.as_deref().is_some_and(|c| hex(c, 8, 64)),
         (Kind::Rps, 1) => self.mv.is_some_and(|m| m <= 2),
         (Kind::Rps, 2) => self.mv.is_some_and(|m| m <= 2) && self.nonce.as_deref().is_some_and(|x| hex(x, 8, 64)),
         (Kind::Rps, _) => false,
      }
   }

   /// The JSON TestCord's `JSON.stringify` makes, keys in the same order.
   #[must_use]
   pub fn to_json(&self) -> String {
      let mut out = format!("{{\"v\":1,\"t\":\"{}\",\"g\":\"{}\",\"n\":{}", self.kind.code(), self.game, self.step);
      if let Some(vs) = self.vs {
         out.push_str(&format!(",\"vs\":\"{vs}\""));
      }
      if let Some(m) = self.mv {
         out.push_str(&format!(",\"m\":{m}"));
      }
      if let Some(c) = &self.commit {
         out.push_str(&format!(",\"c\":\"{c}\""));
      }
      if let Some(x) = &self.nonce {
         out.push_str(&format!(",\"x\":\"{x}\""));
      }
      out.push('}');
      out
   }

   /// Reads a flat JSON object of strings and whole numbers.
   #[must_use]
   pub fn from_json(json: &str) -> Option<Self> {
      let body = json.trim().strip_prefix('{')?.strip_suffix('}')?;
      let mut fields: Vec<(String, String, bool)> = Vec::new();
      let mut rest = body.trim();
      while !rest.is_empty() {
         let after = rest.strip_prefix('"')?;
         let end = after.find('"')?;
         let key = after[..end].to_owned();
         let after = after[end + 1..].trim_start().strip_prefix(':')?.trim_start();
         let (value, quoted, next) = if let Some(text) = after.strip_prefix('"') {
            let end = text.find('"')?;
            (text[..end].to_owned(), true, &text[end + 1..])
         } else {
            let end = after.find(',').unwrap_or(after.len());
            (after[..end].trim().to_owned(), false, &after[end..])
         };
         if value.contains('\\') {
            return None;
         }
         fields.push((key, value, quoted));
         rest = next.trim_start();
         rest = rest.strip_prefix(',').unwrap_or(rest).trim_start();
      }
      let text = |name: &str| fields.iter().find(|(k, _, q)| k == name && *q).map(|(_, v, _)| v.clone());
      let number = |name: &str| fields.iter().find(|(k, _, q)| k == name && !*q).and_then(|(_, v, _)| v.parse::<u32>().ok());
      if number("v") != Some(1) {
         return None;
      }
      let kind = match text("t")?.as_str() {
         "ttt" => Kind::Ttt,
         "rps" => Kind::Rps,
         _ => return None,
      };
      let payload = Self {
         kind,
         game: text("g")?,
         step: number("n")?,
         vs: text("vs").as_deref().and_then(snowflake),
         mv: number("m"),
         commit: text("c"),
         nonce: text("x"),
      };
      payload.valid().then_some(payload)
   }
}

#[must_use]
pub fn encode(payload: &Payload, fallback: &str) -> String {
   let mut out = format!("{fallback}{MARKER}");
   for byte in payload.to_json().bytes() {
      for bit in (0..8).rev() {
         out.push(if (byte >> bit) & 1 == 1 { ONE } else { ZERO });
      }
   }
   out
}

#[must_use]
pub fn decode(content: &str) -> Option<Payload> {
   let (_, hidden) = content.split_once(MARKER)?;
   let bits: Vec<u8> = hidden
      .chars()
      .filter_map(|ch| match ch {
         ZERO => Some(0),
         ONE => Some(1),
         _ => None,
      })
      .collect();
   if bits.is_empty() || bits.len() % 8 != 0 {
      return None;
   }
   let bytes: Vec<u8> = bits.chunks(8).map(|chunk| chunk.iter().fold(0, |acc, bit| (acc << 1) | bit)).collect();
   Payload::from_json(&String::from_utf8(bytes).ok()?)
}

/// A message of a game, as sent.
#[derive(Clone, Debug)]
pub struct Move {
   pub id:      u64,
   pub author:  u64,
   pub payload: Payload,
}

pub const WIN_LINES: [[usize; 3]; 8] =
   [[0, 1, 2], [3, 4, 5], [6, 7, 8], [0, 3, 6], [1, 4, 7], [2, 5, 8], [0, 4, 8], [2, 4, 6]];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cell {
   Empty,
   X,
   O,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ttt {
   pub valid:   bool,
   pub starter: u64,
   pub vs:      u64,
   pub board:   [Cell; 9],
   pub next:    Option<u64>,
   pub winner:  Option<u64>,
   pub draw:    bool,
   pub moves:   u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
   WaitCounter,
   WaitReveal,
   Done,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rps {
   pub valid:   bool,
   pub starter: u64,
   pub vs:      u64,
   pub commit:  String,
   pub phase:   Phase,
   pub counter: Option<u32>,
   pub reveal:  Option<u32>,
   pub nonce:   Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Game {
   Ttt(Ttt),
   Rps(Rps),
}

impl Game {
   #[must_use]
   pub const fn players(&self) -> (u64, u64) {
      match self {
         Self::Ttt(t) => (t.starter, t.vs),
         Self::Rps(r) => (r.starter, r.vs),
      }
   }
}

/// Replays a game's messages, sorted by id, the way TestCord does.
#[must_use]
pub fn derive(moves: &[Move]) -> Option<Game> {
   let start = moves.iter().find(|m| m.payload.step == 0)?;
   let starter = start.author;
   let vs = start.payload.vs?;
   match start.payload.kind {
      Kind::Ttt => {
         let mut state = Ttt {
            valid: starter != vs,
            starter,
            vs,
            board: [Cell::Empty; 9],
            next: Some(vs),
            winner: None,
            draw: false,
            moves: 0,
         };
         for m in moves.iter().filter(|m| m.payload.kind == Kind::Ttt && m.payload.step > 0) {
            if !state.valid || state.winner.is_some() || state.draw {
               state.valid = false;
               break;
            }
            let symbol = if state.next == Some(vs) { Cell::X } else { Cell::O };
            let square = m.payload.mv.unwrap_or(9) as usize;
            if m.payload.step != state.moves + 1 || Some(m.author) != state.next || state.board.get(square) != Some(&Cell::Empty) {
               state.valid = false;
               break;
            }
            state.board[square] = symbol;
            state.moves += 1;
            if WIN_LINES.iter().any(|line| line.iter().all(|&i| state.board[i] == symbol)) {
               state.winner = Some(m.author);
               state.next = None;
            } else if state.moves == 9 {
               state.draw = true;
               state.next = None;
            } else {
               state.next = Some(if m.author == vs { starter } else { vs });
            }
         }
         Some(Game::Ttt(state))
      },
      Kind::Rps => {
         let mut state = Rps {
            valid: starter != vs,
            starter,
            vs,
            commit: start.payload.commit.clone()?,
            phase: Phase::WaitCounter,
            counter: None,
            reveal: None,
            nonce: None,
         };
         for m in moves.iter().filter(|m| m.payload.kind == Kind::Rps && m.payload.step > 0) {
            if !state.valid {
               break;
            }
            match (m.payload.step, state.phase) {
               (1, Phase::WaitCounter) if m.author == vs => {
                  state.counter = m.payload.mv;
                  state.phase = Phase::WaitReveal;
               },
               (2, Phase::WaitReveal) if m.author == starter => {
                  state.reveal = m.payload.mv;
                  state.nonce.clone_from(&m.payload.nonce);
                  state.phase = Phase::Done;
               },
               _ => state.valid = false,
            }
         }
         Some(Game::Rps(state))
      },
   }
}

pub const RPS_NAMES: [&str; 3] = ["Rock", "Paper", "Scissors"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
   Starter,
   Vs,
   Draw,
}

#[must_use]
pub const fn rps_winner(starter: u32, vs: u32) -> Outcome {
   if starter == vs {
      Outcome::Draw
   } else if (starter + 3 - vs) % 3 == 1 {
      Outcome::Starter
   } else {
      Outcome::Vs
   }
}

/// What the sealed move must hash to: `sha256("{move}:{nonce}")` in lowercase hex.
#[must_use]
pub fn seal(mv: u32, nonce: &str) -> String {
   sha256(format!("{mv}:{nonce}").as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

pub const SQUARES: [&str; 9] =
   ["Top left", "Top middle", "Top right", "Middle left", "Centre", "Middle right", "Bottom left", "Bottom middle", "Bottom right"];

/// The board as a small code block, with empty squares numbered for the picker.
#[must_use]
pub fn board(cells: &[Cell; 9]) -> String {
   let mut out = String::from("```\n");
   for row in 0..3 {
      let line: Vec<String> = (0..3)
         .map(|col| {
            let at = row * 3 + col;
            match cells[at] {
               Cell::X => "X".to_owned(),
               Cell::O => "O".to_owned(),
               Cell::Empty => (at + 1).to_string(),
            }
         })
         .collect();
      out.push_str(&line.join(" | "));
      out.push('\n');
      if row < 2 {
         out.push_str("--+---+--\n");
      }
   }
   out.push_str("```");
   out
}

/// Keep mixing every event in memory, but avoid a storage job for every
/// message. Always persist a draw before handing it back to a game.
pub fn checkpoint_due(last: Option<u64>, now: u64, draw: bool) -> bool {
   draw || last.is_none_or(|at| now < at || now - at >= 60_000)
}

/// A small entropy pool: SHA-256 over everything stirred in. The host gives plugins no random
/// source, so it is fed the clock and the ids and timings of messages as they arrive.
#[derive(Clone)]
pub struct Pool([u8; 32]);

impl Pool {
   #[must_use]
   pub fn new(seed: &[u8]) -> Self {
      Self(sha256(seed))
   }

   #[must_use]
   pub fn from_hex(text: &str) -> Option<Self> {
      if text.len() != 64 {
         return None;
      }
      let mut out = [0; 32];
      for (at, byte) in out.iter_mut().enumerate() {
         *byte = u8::from_str_radix(text.get(at * 2..at * 2 + 2)?, 16).ok()?;
      }
      Some(Self(out))
   }

   #[must_use]
   pub fn to_hex(&self) -> String {
      self.0.iter().map(|b| format!("{b:02x}")).collect()
   }

   pub fn stir(&mut self, data: &[u8]) {
      let mut input = self.0.to_vec();
      input.extend_from_slice(data);
      self.0 = sha256(&input);
   }

   /// Eight bytes as hex, then stirs so the next draw differs.
   pub fn nonce(&mut self, salt: &[u8]) -> String {
      self.stir(salt);
      let mut input = b"nonce".to_vec();
      input.extend_from_slice(&self.0);
      let out = sha256(&input)[..8].iter().map(|b| format!("{b:02x}")).collect();
      self.stir(b"used");
      out
   }

   /// A game id like TestCord's: 8 lowercase letters and digits.
   pub fn game_id(&mut self, salt: &[u8]) -> String {
      const ALPHABET: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
      self.stir(salt);
      let out = self.0[..8].iter().map(|b| ALPHABET[usize::from(*b) % ALPHABET.len()] as char).collect();
      self.stir(b"id");
      out
   }
}

const K: [u32; 64] = [
   0x428a_2f98, 0x7137_4491, 0xb5c0_fbcf, 0xe9b5_dba5, 0x3956_c25b, 0x59f1_11f1, 0x923f_82a4, 0xab1c_5ed5, 0xd807_aa98,
   0x1283_5b01, 0x2431_85be, 0x550c_7dc3, 0x72be_5d74, 0x80de_b1fe, 0x9bdc_06a7, 0xc19b_f174, 0xe49b_69c1, 0xefbe_4786,
   0x0fc1_9dc6, 0x240c_a1cc, 0x2de9_2c6f, 0x4a74_84aa, 0x5cb0_a9dc, 0x76f9_88da, 0x983e_5152, 0xa831_c66d, 0xb003_27c8,
   0xbf59_7fc7, 0xc6e0_0bf3, 0xd5a7_9147, 0x06ca_6351, 0x1429_2967, 0x27b7_0a85, 0x2e1b_2138, 0x4d2c_6dfc, 0x5338_0d13,
   0x650a_7354, 0x766a_0abb, 0x81c2_c92e, 0x9272_2c85, 0xa2bf_e8a1, 0xa81a_664b, 0xc24b_8b70, 0xc76c_51a3, 0xd192_e819,
   0xd699_0624, 0xf40e_3585, 0x106a_a070, 0x19a4_c116, 0x1e37_6c08, 0x2748_774c, 0x34b0_bcb5, 0x391c_0cb3, 0x4ed8_aa4a,
   0x5b9c_ca4f, 0x682e_6ff3, 0x748f_82ee, 0x78a5_636f, 0x84c8_7814, 0x8cc7_0208, 0x90be_fffa, 0xa450_6ceb, 0xbef9_a3f7,
   0xc671_78f2,
];

#[must_use]
pub fn sha256(data: &[u8]) -> [u8; 32] {
   let mut h: [u32; 8] =
      [0x6a09_e667, 0xbb67_ae85, 0x3c6e_f372, 0xa54f_f53a, 0x510e_527f, 0x9b05_688c, 0x1f83_d9ab, 0x5be0_cd19];
   let mut message = data.to_vec();
   message.push(0x80);
   while message.len() % 64 != 56 {
      message.push(0);
   }
   message.extend_from_slice(&((data.len() as u64) * 8).to_be_bytes());
   for chunk in message.chunks(64) {
      let mut w = [0u32; 64];
      for (at, word) in chunk.chunks(4).enumerate() {
         w[at] = u32::from_be_bytes([word[0], word[1], word[2], word[3]]);
      }
      for i in 16..64 {
         let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
         let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
         w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
      }
      let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
      for i in 0..64 {
         let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
         let ch = (e & f) ^ (!e & g);
         let t1 = hh.wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
         let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
         let maj = (a & b) ^ (a & c) ^ (b & c);
         let t2 = s0.wrapping_add(maj);
         hh = g;
         g = f;
         f = e;
         e = d.wrapping_add(t1);
         d = c;
         c = b;
         b = a;
         a = t1.wrapping_add(t2);
      }
      for (slot, value) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
         *slot = slot.wrapping_add(value);
      }
   }
   let mut out = [0; 32];
   for (at, word) in h.iter().enumerate() {
      out[at * 4..at * 4 + 4].copy_from_slice(&word.to_be_bytes());
   }
   out
}

/// `text` as a JSON string, quotes included.
#[must_use]
pub fn quoted(text: &str) -> String {
   let mut out = String::with_capacity(text.len() + 2);
   out.push('"');
   for c in text.chars() {
      match c {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         '\r' => out.push_str("\\r"),
         '\t' => out.push_str("\\t"),
         c if u32::from(c) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(c))),
         c => out.push(c),
      }
   }
   out.push('"');
   out
}

#[cfg(test)]
mod tests {
   use super::*;

   const ME: u64 = 100_000_000_000_000_001;
   const YOU: u64 = 100_000_000_000_000_002;

   #[test]
   fn checkpoints_limit_messages_but_never_delay_draws() {
      assert!(checkpoint_due(None, 0, false));
      assert!(checkpoint_due(Some(100), 99, false));
      assert!(!checkpoint_due(Some(100), 60_099, false));
      assert!(checkpoint_due(Some(100), 60_100, false));
      assert!(checkpoint_due(Some(100), 100, true));
      let mut last = None;
      let mut writes = 0;
      for at in 0..120_000 {
         if checkpoint_due(last, at, false) {
            writes += 1;
            last = Some(at);
         }
      }
      assert_eq!(writes, 2);
   }

   fn mv(id: u64, author: u64, payload: Payload) -> Move {
      Move {
         id,
         author,
         payload,
      }
   }

   fn ttt(step: u32, square: u32) -> Payload {
      Payload {
         kind:   Kind::Ttt,
         game:   "abc123de".to_owned(),
         step,
         vs:     None,
         mv:     Some(square),
         commit: None,
         nonce:  None,
      }
   }

   #[test]
   fn sha256_matches_known_values() {
      let hex = |d: [u8; 32]| d.iter().map(|b| format!("{b:02x}")).collect::<String>();
      assert_eq!(hex(sha256(b"")), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
      assert_eq!(hex(sha256(b"abc")), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
      assert_eq!(seal(1, "00ff00ff00ff00ff"), hex(sha256(b"1:00ff00ff00ff00ff")));
   }

   #[test]
   fn round_trips_through_zero_width() {
      let start = Payload {
         kind:   Kind::Rps,
         game:   "k3j9x0ab".to_owned(),
         step:   0,
         vs:     Some(YOU),
         mv:     None,
         commit: Some(seal(2, "0123456789abcdef")),
         nonce:  None,
      };
      let text = encode(&start, "game");
      assert!(text.starts_with("game\u{2063}"));
      assert_eq!(decode(&text), Some(start));
      assert_eq!(decode("just text"), None);
      // JSON as TestCord writes it.
      let js = r#"{"v":1,"t":"ttt","g":"abcdefgh","n":0,"vs":"100000000000000002"}"#;
      assert_eq!(Payload::from_json(js).and_then(|p| p.vs), Some(YOU));
      assert_eq!(Payload::from_json(r#"{"v":1,"t":"ttt","g":"AB","n":0,"vs":"1"}"#), None);
   }

   #[test]
   fn plays_tic_tac_toe() {
      let mut start = ttt(0, 0);
      start.mv = None;
      start.vs = Some(YOU);
      let mut moves = vec![mv(1, ME, start)];
      // You go first with X: 0, 1, 2 across the top while I play 3 and 4.
      for (step, (author, square)) in [(YOU, 0), (ME, 3), (YOU, 1), (ME, 4), (YOU, 2)].into_iter().enumerate() {
         moves.push(mv(step as u64 + 2, author, ttt(step as u32 + 1, square)));
      }
      let Some(Game::Ttt(game)) = derive(&moves) else { panic!("no game") };
      assert!(game.valid);
      assert_eq!(game.winner, Some(YOU));
      assert_eq!(game.board[0], Cell::X);
      assert!(board(&game.board).contains("X | X | X"));
      // A move out of turn spoils it.
      let Some(Game::Ttt(bad)) = derive(&moves[..2].iter().cloned().chain([mv(9, YOU, ttt(2, 5))]).collect::<Vec<_>>())
      else {
         panic!("no game")
      };
      assert!(!bad.valid);
   }

   #[test]
   fn rock_paper_scissors() {
      assert_eq!(rps_winner(0, 2), Outcome::Starter);
      assert_eq!(rps_winner(0, 1), Outcome::Vs);
      assert_eq!(rps_winner(2, 2), Outcome::Draw);
      let mut pool = Pool::new(b"seed");
      let nonce = pool.nonce(b"x");
      assert_eq!(nonce.len(), 16);
      assert_ne!(nonce, pool.nonce(b"x"));
      assert_eq!(pool.game_id(b"y").len(), 8);
      assert_eq!(Pool::from_hex(&pool.to_hex()).map(|p| p.to_hex()), Some(pool.to_hex()));
   }
}
