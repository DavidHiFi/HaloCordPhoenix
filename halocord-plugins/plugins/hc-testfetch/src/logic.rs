//! The info card: a logo on the left and labelled rows on the right, in an ANSI code block.

const RESET: &str = "\x1b[0m";
const BOLD: &str = "\x1b[1;35m";
const DIM: &str = "\x1b[35m";

/// `.` is the halo, `#` the shadow inside it.
const LOGO: [&str; 9] = [
   "    .......    ",
   "  ...........  ",
   " ....#####.... ",
   "....#######....",
   "....##...##....",
   "....#######....",
   " ....#####.... ",
   "  ...........  ",
   "    .......    ",
];

fn logo_line(row: &str) -> String {
   let mut line = String::new();
   let mut color = "";
   for cell in row.chars() {
      let next = match cell {
         '.' => "\x1b[36m",
         '#' => "\x1b[34m",
         _ => "",
      };
      if next != color {
         line.push_str(if next.is_empty() { RESET } else { next });
         color = next;
      }
      line.push(if next.is_empty() { ' ' } else { '█' });
   }
   line.push_str(RESET);
   line
}

pub fn capitalize(text: &str) -> String {
   let mut chars = text.chars();
   chars.next().map_or_else(String::new, |first| first.to_uppercase().chain(chars).collect())
}

pub fn uptime(seconds: u64) -> String {
   match (seconds / 3600, seconds / 60 % 60, seconds % 60) {
      (0, 0, s) => format!("{s}s"),
      (0, m, s) => format!("{m}m {s}s"),
      (h, m, _) => format!("{h}h {m}m"),
   }
}

/// `rows` are (label, value); empty values are left out.
pub fn card(user: &str, rows: &[(&str, String)]) -> String {
   let rows: Vec<String> = std::iter::once(format!("{BOLD}{user}{RESET}@{DIM}halocord{RESET}"))
      .chain(
         rows.iter()
            .filter(|(_, value)| !value.is_empty())
            .map(|(label, value)| format!("{DIM}{}: {RESET}{value}", capitalize(label))),
      )
      .collect();
   let width = LOGO[0].chars().count() + 3;
   let height = LOGO.len().max(rows.len());
   let mut lines = Vec::with_capacity(height + 1);
   for index in 0..height {
      let art = LOGO.get(index).map_or_else(|| " ".repeat(width), |row| logo_line(row) + "   ");
      lines.push(format!("{art}{}", rows.get(index).map_or("", String::as_str)));
   }
   let bar: String = (40..48).map(|code| format!("\x1b[{code}m   ")).collect();
   lines.push(format!("{}{bar}{RESET}", " ".repeat(width)));
   format!("```ansi\n{}\n```", lines.join("\n"))
}

pub fn quote(text: &str) -> String {
   let mut out = String::from("\"");
   for ch in text.chars() {
      match ch {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         ch if u32::from(ch) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(ch))),
         ch => out.push(ch),
      }
   }
   out.push('"');
   out
}

pub fn json(user: &str, rows: &[(&str, String)]) -> String {
   let mut fields = vec![format!("  \"user\": {}", quote(user))];
   fields.extend(rows.iter().map(|(label, value)| format!("  {}: {}", quote(label), quote(value))));
   format!("```json\n{{\n{}\n}}\n```", fields.join(",\n"))
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn text_helpers() {
      assert_eq!(capitalize("windows"), "Windows");
      assert_eq!(capitalize(""), "");
      assert_eq!(uptime(59), "59s");
      assert_eq!(uptime(61), "1m 1s");
      assert_eq!(uptime(7322), "2h 2m");
      assert_eq!(quote("a\"b\n"), r#""a\"b\n""#);
   }

   #[test]
   fn card_shape() {
      let rows = [("os", "Windows".to_owned()), ("issues", String::new())];
      let card = card("someone", &rows);
      assert!(card.starts_with("```ansi\n"));
      assert!(card.contains("Os: \x1b[0mWindows"));
      assert!(!card.contains("Issues"));
      assert_eq!(card.lines().count(), LOGO.len() + 3);
      assert_eq!(json("me", &rows[..1]), "```json\n{\n  \"user\": \"me\",\n  \"os\": \"Windows\"\n}\n```");
   }
}
