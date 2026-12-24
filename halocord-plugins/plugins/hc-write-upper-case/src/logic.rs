/// Splits the blocked words setting the way the original does, but forgiving about spaces.
pub fn blocked_words(setting: &str) -> Vec<String> {
   setting
      .split(',')
      .map(|word| word.trim().to_lowercase())
      .filter(|word| !word.is_empty())
      .collect()
}

/// Capitalises the first letter of every sentence. A sentence starts the message or follows
/// `.`, `!` or `?` (and any closing quotes or brackets) plus whitespace. Sentences that start with
/// a blocked word are left alone. With `skip_code`, text inside backticks is never touched.
pub fn capitalise(text: &str, blocked: &[String], skip_code: bool) -> String {
   let chars: Vec<char> = text.chars().collect();
   let mut out = String::with_capacity(text.len());
   let mut at_start = true;
   let mut in_code = false;
   let mut index = 0;
   while index < chars.len() {
      let ch = chars[index];
      if skip_code && ch == '`' {
         in_code = !in_code;
         at_start = false;
         out.push(ch);
         index += 1;
         continue;
      }
      if at_start && !ch.is_whitespace() {
         at_start = false;
         if !in_code {
            let rest: String = chars[index..].iter().collect::<String>().to_lowercase();
            let skip = blocked.iter().any(|word| rest.starts_with(word.as_str()));
            if !skip {
               out.extend(ch.to_uppercase());
               index += 1;
               continue;
            }
         }
      }
      out.push(ch);
      if !in_code && matches!(ch, '.' | '!' | '?') {
         let mut next = index + 1;
         while next < chars.len() && matches!(chars[next], '.' | '!' | '?' | '\'' | '"' | ')' | ']') {
            out.push(chars[next]);
            next += 1;
         }
         if next < chars.len() && chars[next].is_whitespace() {
            at_start = true;
         }
         index = next;
         continue;
      }
      index += 1;
   }
   out
}

#[cfg(test)]
mod tests {
   use super::{
      blocked_words,
      capitalise,
   };

   fn default_blocked() -> Vec<String> {
      blocked_words("http, https, ok")
   }

   #[test]
   fn sentences() {
      assert_eq!(capitalise("hi there. how are you? fine!", &default_blocked(), true), "Hi there. How are you? Fine!");
   }

   #[test]
   fn blocked_word_left() {
      assert_eq!(capitalise("ok then. https://x.com", &default_blocked(), true), "ok then. https://x.com");
   }

   #[test]
   fn quotes_after_stop() {
      assert_eq!(capitalise("\"wow.\" yes", &default_blocked(), true), "\"wow.\" Yes");
   }

   #[test]
   fn decimals_untouched() {
      assert_eq!(capitalise("it costs 2.50 now", &[], true), "It costs 2.50 now");
   }

   #[test]
   fn code_untouched() {
      assert_eq!(capitalise("run `a. b` now. go", &[], true), "Run `a. b` now. Go");
   }

   #[test]
   fn words_setting() {
      assert_eq!(blocked_words(" a ,B,, c"), vec!["a", "b", "c"]);
   }
}
