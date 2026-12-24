//! Finds amounts with units in a message and converts them between metric and imperial.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Target {
   /// Turn metric amounts into imperial ones.
   Imperial,
   /// Turn imperial amounts into metric ones.
   Metric,
}

/// One amount found in the text: its byte range and what it becomes.
#[derive(Debug, PartialEq)]
pub struct Found {
   pub start: usize,
   pub end:   usize,
   pub from:  String,
   pub to:    String,
}

struct Cursor<'a> {
   text: &'a str,
   at:   usize,
}

impl Cursor<'_> {
   fn rest(&self) -> &str {
      &self.text[self.at..]
   }

   fn peek(&self) -> Option<char> {
      self.rest().chars().next()
   }

   fn spaces(&mut self, most: usize) {
      for _ in 0..most {
         match self.peek() {
            Some(' ') => self.at += 1,
            _ => break,
         }
      }
   }

   fn number(&mut self) -> Option<f64> {
      let rest = self.rest();
      let mut end = rest.bytes().take_while(u8::is_ascii_digit).count();
      if end == 0 {
         return None;
      }
      let bytes = rest.as_bytes();
      if bytes.get(end) == Some(&b'.') && bytes.get(end + 1).is_some_and(u8::is_ascii_digit) {
         end += 1 + rest[end + 1..].bytes().take_while(u8::is_ascii_digit).count();
      }
      let value = rest[..end].parse().ok()?;
      self.at += end;
      Some(value)
   }

   /// Takes the first of `words` that comes next (any case) and is not followed by a letter or digit.
   fn word(&mut self, words: &[&str]) -> bool {
      for word in words {
         let rest = self.rest();
         if rest.len() < word.len() || !rest.is_char_boundary(word.len()) {
            continue;
         }
         if !rest[..word.len()].eq_ignore_ascii_case(word) {
            continue;
         }
         let after = rest[word.len()..].chars().next();
         if after.is_some_and(|c| c.is_alphanumeric() || c == '_') {
            continue;
         }
         self.at += word.len();
         return true;
      }
      false
   }
}

fn fixed(value: f64, decimals: usize) -> String {
   let text = format!("{value:.decimals$}");
   if text.starts_with('-') && text.trim_start_matches(['-', '0', '.']).is_empty() {
      text[1..].to_owned()
   } else {
      text
   }
}

fn feet_and_inches(metres: f64, decimals: usize) -> String {
   let total = metres * 3.28084;
   let feet = total.floor();
   let inches = (total - feet) * 12.0;
   let shown = fixed(inches, decimals);
   if shown.parse::<f64>().unwrap_or(0.0) >= 12.0 {
      format!("{}ft", feet + 1.0)
   } else if shown.parse::<f64>().unwrap_or(0.0) == 0.0 {
      format!("{feet}ft")
   } else {
      format!("{feet}ft {shown}in")
   }
}

const FEET: &[&str] = &["feet", "foot", "ft"];
const INCHES: &[&str] = &["inches", "inch", "in"];
const POUNDS: &[&str] = &["pounds", "pound", "lbs", "lb"];
const OUNCES: &[&str] = &["ounces", "ounce", "ozs", "oz"];

/// Imperial amount at the cursor, as metric.
fn to_metric(cursor: &mut Cursor, negative: bool, decimals: usize) -> Option<String> {
   let start = cursor.at;
   let value = cursor.number()?;
   let signed = if negative { -value } else { value };
   let after_number = cursor.at;

   // 5'11" and 5' 11''
   if cursor.peek() == Some('\'') && !negative {
      cursor.at += 1;
      cursor.spaces(1);
      if let Some(inches) = cursor.number() {
         if cursor.rest().starts_with("''") {
            cursor.at += 2;
         } else if cursor.peek() == Some('"') {
            cursor.at += 1;
         }
         return Some(format!("{}m", fixed(value / 3.281 + inches / 39.37, decimals)));
      }
   }
   cursor.at = after_number;

   // 70°F, 70F, 70 fahrenheit
   let before_unit = cursor.at;
   cursor.spaces(1);
   let degree = cursor.rest().starts_with('°');
   if degree {
      cursor.at += '°'.len_utf8();
   }
   if (degree || cursor.at == before_unit) && cursor.word(&["fahrenheit", "f"])
      || cursor.word(&["fahrenheit"])
   {
      return Some(format!("{}°C", fixed((signed - 32.0) * 5.0 / 9.0, decimals)));
   }
   cursor.at = before_unit;
   if negative {
      return None;
   }

   cursor.spaces(3);
   if cursor.word(&["mph", "m/h"]) {
      return Some(format!("{}km/h", fixed(value * 1.609, decimals)));
   }
   if cursor.word(FEET) {
      let after_feet = cursor.at;
      cursor.spaces(3);
      if let Some(inches) = cursor.number() {
         cursor.spaces(3);
         if cursor.word(INCHES) {
            return Some(format!("{}m", fixed(value / 3.281 + inches / 39.37, decimals)));
         }
         // "6 ft 2" reads as feet then a number, not feet alone.
         return None;
      }
      cursor.at = after_feet;
      return Some(format!("{}m", fixed(value / 3.281, decimals)));
   }
   let spaced = cursor.at > before_unit;
   let at_unit = cursor.at;
   if cursor.word(&["inches", "inch"]) || (!spaced || at_end_or_punct(cursor, 2)) && cursor.word(&["in"]) {
      return Some(format!("{}cm", fixed(value * 2.54, decimals)));
   }
   cursor.at = at_unit;
   if cursor.word(POUNDS) {
      let after_pounds = cursor.at;
      cursor.spaces(3);
      if let Some(ounces) = cursor.number() {
         cursor.spaces(3);
         if cursor.word(OUNCES) {
            return Some(format!("{}kg", fixed(value / 2.205 + ounces / 35.274, decimals)));
         }
         return None;
      }
      cursor.at = after_pounds;
      return Some(format!("{}kg", fixed(value / 2.205, decimals)));
   }
   if cursor.word(OUNCES) {
      return Some(format!("{}g", fixed(value * 28.35, decimals)));
   }
   cursor.at = start;
   None
}

/// A bare "in" counts as inches only when nothing but punctuation or the end follows it.
fn at_end_or_punct(cursor: &Cursor, word_len: usize) -> bool {
   cursor.rest()
      .get(word_len..)
      .and_then(|after| after.chars().next())
      .is_none_or(|c| !c.is_whitespace() && !c.is_alphanumeric())
}

/// Metric amount at the cursor, as imperial.
fn to_imperial(cursor: &mut Cursor, negative: bool, decimals: usize) -> Option<String> {
   let start = cursor.at;
   let value = cursor.number()?;
   let signed = if negative { -value } else { value };
   let after_number = cursor.at;
   cursor.spaces(1);
   if cursor.rest().starts_with('°') {
      cursor.at += '°'.len_utf8();
   }
   if cursor.word(&["celsius", "c"]) {
      return Some(format!("{}°F", fixed(signed * 9.0 / 5.0 + 32.0, decimals)));
   }
   cursor.at = after_number;
   if negative {
      return None;
   }
   cursor.spaces(1);
   if cursor.word(&["km/h", "kmph", "kph", "kilometers/h", "kilometres/h", "kilometers per hour", "kilometres per hour"]) {
      return Some(format!("{}mph", fixed(value / 1.609, decimals)));
   }
   if cursor.word(&["kilometers", "kilometres", "kilometer", "kilometre", "kms", "km"]) {
      return Some(format!("{}mi", fixed(value / 1.609, decimals)));
   }
   if cursor.word(&["centimeters", "centimetres", "centimeter", "centimetre", "cm"]) {
      return Some(format!("{}in", fixed(value / 2.54, decimals)));
   }
   if cursor.word(&["meters", "metres", "meter", "metre", "m"]) {
      return Some(feet_and_inches(value, decimals));
   }
   if cursor.word(&["kilograms", "kilogram", "kilos", "kilo", "kgs", "kg"]) {
      return Some(format!("{}lb", fixed(value * 2.205, decimals)));
   }
   if cursor.word(&["grams", "gram", "g"]) {
      return Some(format!("{}oz", fixed(value / 28.35, decimals)));
   }
   cursor.at = start;
   None
}

/// Every amount in `text` that converts to `target`, in order.
pub fn find(text: &str, target: Target, decimals: usize) -> Vec<Found> {
   let decimals = decimals.min(6);
   let mut found = Vec::new();
   let mut cursor = Cursor { text, at: 0 };
   while cursor.at < text.len() {
      let before = text[..cursor.at].chars().next_back();
      let here = cursor.peek();
      let starts_number = here.is_some_and(|c| c.is_ascii_digit())
         && !before.is_some_and(|c| c.is_alphanumeric() || c == '.' || c == '_');
      let starts_negative = here == Some('-')
         && text[cursor.at + 1..].starts_with(|c: char| c.is_ascii_digit())
         && !before.is_some_and(|c| c.is_alphanumeric() || c == '.' || c == '_');
      if starts_number || starts_negative {
         let start = cursor.at;
         if starts_negative {
            cursor.at += 1;
         }
         let converted = match target {
            Target::Metric => to_metric(&mut cursor, starts_negative, decimals),
            Target::Imperial => to_imperial(&mut cursor, starts_negative, decimals),
         };
         if let Some(to) = converted {
            found.push(Found {
               start,
               end: cursor.at,
               from: text[start..cursor.at].to_owned(),
               to,
            });
            continue;
         }
         cursor.at = start + 1;
         continue;
      }
      cursor.at += here.map_or(1, char::len_utf8);
   }
   found
}

/// The text with every amount swapped for its conversion.
pub fn replaced(text: &str, found: &[Found]) -> String {
   let mut out = String::with_capacity(text.len());
   let mut last = 0;
   for item in found {
      out.push_str(&text[last..item.start]);
      out.push_str(&item.to);
      last = item.end;
   }
   out.push_str(&text[last..]);
   out
}

/// Just the conversions, like `5km → 3.11mi · 20°C → 68.00°F`.
pub fn listed(found: &[Found]) -> String {
   found
      .iter()
      .map(|item| format!("{} → {}", item.from.trim(), item.to))
      .collect::<Vec<_>>()
      .join(" · ")
}

#[cfg(test)]
mod tests {
   use super::*;

   fn imperial(text: &str) -> String {
      replaced(text, &find(text, Target::Imperial, 2))
   }

   fn metric(text: &str) -> String {
      replaced(text, &find(text, Target::Metric, 2))
   }

   #[test]
   fn metric_to_imperial() {
      assert_eq!(imperial("it is 20°C out"), "it is 68.00°F out");
      assert_eq!(imperial("-5 c"), "23.00°F");
      assert_eq!(imperial("ran 5km today"), "ran 3.11mi today");
      assert_eq!(imperial("doing 100 km/h"), "doing 62.15mph");
      assert_eq!(imperial("30cm ruler"), "30cm ruler".replace("30cm", "11.81in"));
      assert_eq!(imperial("2 m tall"), "6ft 6.74in tall");
      assert_eq!(imperial("weighs 70kg"), "weighs 154.35lb");
      assert_eq!(imperial("500 grams of"), "500 grams of".replace("500 grams", "17.64oz"));
   }

   #[test]
   fn leaves_words_alone() {
      assert_eq!(imperial("I have 2 cats"), "I have 2 cats");
      assert_eq!(imperial("5 gallons"), "5 gallons");
      assert_eq!(imperial("abc5km"), "abc5km");
      assert_eq!(imperial("v1.2m"), "v1.2m");
      assert_eq!(metric("see you in 5 in the morning"), "see you in 5 in the morning");
      assert_eq!(metric("10 feet 2 things"), "10 feet 2 things");
   }

   #[test]
   fn imperial_to_metric() {
      assert_eq!(metric("it is 70°F"), "it is 21.11°C");
      assert_eq!(metric("70F"), "21.11°C");
      assert_eq!(metric("-40 fahrenheit"), "-40.00°C");
      assert_eq!(metric("I'm 5'11\""), "I'm 1.80m");
      assert_eq!(metric("6 ft 2 in"), "1.88m");
      assert_eq!(metric("6 feet"), "1.83m");
      assert_eq!(metric("12in"), "30.48cm");
      assert_eq!(metric("12 inches long"), "30.48cm long");
      assert_eq!(metric("10 lbs"), "4.54kg");
      assert_eq!(metric("10 lb 8 oz"), "4.76kg");
      assert_eq!(metric("4 oz"), "113.40g");
      assert_eq!(metric("60 mph"), "96.54km/h");
   }

   #[test]
   fn list_and_decimals() {
      let found = find("5km and 20c", Target::Imperial, 1);
      assert_eq!(listed(&found), "5km → 3.1mi · 20c → 68.0°F");
      assert!(find("nothing here", Target::Metric, 2).is_empty());
   }

   #[test]
   fn whole_feet() {
      assert_eq!(feet_and_inches(3.048, 2), "10ft");
   }
}
