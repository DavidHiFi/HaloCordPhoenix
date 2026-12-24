//! Reads the abbreviation lists and expands a message, with no Sunbird calls, so it tests on
//! the host.

use std::collections::HashMap;

/// The list HaloCord shipped with.
pub const DEFAULTS: &str = "btw=by the way|omg=oh my god|brb=be right back|afk=away from \
                            keyboard|imo=in my opinion|tbh=to be honest|lol=laughing out \
                            loud|wtf=what the f*ck|nvm=never mind|thx=thanks|pls=please|u=you|ur=\
                            your|bc=because|rn=right now|irl=in real life|fyi=for your \
                            information|asap=as soon as possible|ttyl=talk to you later|gtg=got \
                            to go|idk=I don't know|ikr=I know right|smh=shaking my head|dm=direct \
                            message|gm=good morning|gn=good night|gl=good luck|hf=have \
                            fun|wp=well played|gg=good game|ez=easy|op=overpowered|nerf=reduce \
                            power|buff=increase power|meta=most effective tactics available";

/// A key held with modifiers, as the shortcut setting spells it.
#[derive(Debug, PartialEq, Eq)]
pub struct Keys {
   pub key:   String,
   pub ctrl:  bool,
   pub shift: bool,
   pub alt:   bool,
}

/// `text` like `Ctrl+Shift+A` as keys, or `None` when it is empty or has no Ctrl or Alt,
/// which Sunbird needs for a shortcut.
#[must_use]
pub fn shortcut(text: &str) -> Option<Keys> {
   let mut keys = Keys {
      key:   String::new(),
      ctrl:  false,
      shift: false,
      alt:   false,
   };
   for part in text.split('+').map(str::trim).filter(|part| !part.is_empty()) {
      match part.to_ascii_lowercase().as_str() {
         "ctrl" | "control" | "cmd" | "command" => keys.ctrl = true,
         "shift" => keys.shift = true,
         "alt" | "option" => keys.alt = true,
         _ if keys.key.is_empty() => keys.key = part.to_ascii_uppercase(),
         _ => return None,
      }
   }
   (!keys.key.is_empty() && (keys.ctrl || keys.alt)).then_some(keys)
}

fn key(word: &str, case_sensitive: bool) -> String {
   if case_sensitive { word.to_owned() } else { word.to_lowercase() }
}

/// Pairs written `short=long`, split by `|` or new lines. Later lists win over earlier ones.
#[must_use]
pub fn table(lists: &[&str], case_sensitive: bool) -> HashMap<String, String> {
   let mut out = HashMap::new();
   for list in lists {
      for pair in list.split(['|', '\n']) {
         let Some((short, long)) = pair.split_once('=') else { continue };
         let (short, long) = (short.trim(), long.trim());
         if !short.is_empty() && !long.is_empty() {
            out.insert(key(short, case_sensitive), long.to_owned());
         }
      }
   }
   out
}

fn is_word(letter: char) -> bool {
   letter.is_alphanumeric() || letter == '_'
}

/// `text` with each listed word written out, and each pair that changed. `None` when nothing did.
/// Links, mentions and anything inside ` stay as typed.
#[must_use]
pub fn expand(
   text: &str,
   table: &HashMap<String, String>,
   case_sensitive: bool,
) -> Option<(String, Vec<(String, String)>)> {
   let mut out = String::with_capacity(text.len());
   let mut changed = Vec::new();
   let mut in_code = false;
   let mut rest = text;
   while !rest.is_empty() {
      let gap = rest.find(|letter: char| !letter.is_whitespace()).unwrap_or(rest.len());
      out.push_str(&rest[..gap]);
      rest = &rest[gap..];
      let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
      let token = &rest[..end];
      rest = &rest[end..];
      let ticks = token.matches('`').count();
      let starts = token.find(is_word);
      let core = starts.map(|start| {
         let tail = token.rfind(is_word).map_or(token.len(), |at| {
            at + token[at..].chars().next().map_or(1, char::len_utf8)
         });
         (start, tail)
      });
      let expansion = core.filter(|_| !in_code && ticks == 0).and_then(|(start, tail)| {
         let word = &token[start..tail];
         let plain = word.chars().all(is_word) && !token.contains("://") && !token.contains('<');
         plain.then(|| table.get(&key(word, case_sensitive))).flatten().map(|long| (start, tail, long))
      });
      match expansion {
         Some((start, tail, long)) => {
            out.push_str(&token[..start]);
            out.push_str(long);
            out.push_str(&token[tail..]);
            changed.push((token[start..tail].to_owned(), long.clone()));
         },
         None => out.push_str(token),
      }
      if ticks % 2 == 1 {
         in_code = !in_code;
      }
   }
   (!changed.is_empty()).then_some((out, changed))
}

/// The changed pairs as `"brb" → "be right back"`.
#[must_use]
pub fn pairs(changed: &[(String, String)]) -> String {
   let list: Vec<String> =
      changed.iter().map(|(short, long)| format!("\"{short}\" → \"{long}\"")).collect();
   list.join(", ")
}

#[cfg(test)]
mod tests {
   use super::*;

   fn defaults(case_sensitive: bool) -> HashMap<String, String> {
      table(&[DEFAULTS], case_sensitive)
   }

   #[test]
   fn shortcut_reads() {
      let keys = shortcut("ctrl+shift+a").expect("keys");
      assert_eq!((keys.key.as_str(), keys.ctrl, keys.shift, keys.alt), ("A", true, true, false));
      assert_eq!(shortcut("shift+a"), None);
      assert_eq!(shortcut(""), None);
   }

   #[test]
   fn default_list_reads() {
      let list = defaults(false);
      assert_eq!(list.len(), 35);
      assert_eq!(list["afk"], "away from keyboard");
      assert_eq!(list["idk"], "I don't know");
   }

   #[test]
   fn later_lists_win_and_lines_work() {
      let list = table(&[DEFAULTS, "u=you lot\nxd = laughing"], false);
      assert_eq!(list["u"], "you lot");
      assert_eq!(list["xd"], "laughing");
   }

   #[test]
   fn expands_keeping_punctuation_and_spacing() {
      let list = defaults(false);
      let (text, changed) = expand("BTW,  u ok? (brb)", &list, false).expect("expanded");
      assert_eq!(text, "by the way,  you ok? (be right back)");
      assert_eq!(changed.len(), 3);
      assert_eq!(pairs(&changed[1..]), "\"u\" → \"you\", \"brb\" → \"be right back\"");
      assert_eq!(expand("nothing here", &list, false), None);
   }

   #[test]
   fn case_sensitive_needs_exact_case() {
      let list = defaults(true);
      assert_eq!(expand("BTW", &list, true), None);
      assert!(expand("btw", &list, true).is_some());
   }

   #[test]
   fn leaves_links_mentions_and_code() {
      let list = defaults(false);
      assert_eq!(expand("https://u.com <@1> `u` ```\nu\n```", &list, false), None);
      assert_eq!(expand("`a b` u", &list, false).map(|(text, _)| text), Some("`a b` you".into()));
   }
}
