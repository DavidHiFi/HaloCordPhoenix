//! GitHub-style markdown tables in a message, found and lined up. Kept free of
//! the SDK so it tests on the host. A port of the original plugin's parser,
//! without its wrapped-row continuation: a table here is a header, a separator
//! row, then consecutive table rows, outside code fences.

/// How one column lines its cells up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alignment {
   Left,
   Center,
   Right,
   None,
}

/// One table found in a message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Table {
   pub header:     Vec<String>,
   pub alignments: Vec<Alignment>,
   pub rows:       Vec<Vec<String>>,
}

/// The row cap, kept between 5 and 500.
#[must_use]
#[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "clamped first")]
pub const fn max_rows(value: f64) -> usize {
   let value = if value.is_nan() { 50.0 } else { value.round() };
   let value = if value < 5.0 { 5.0 } else if value > 500.0 { 500.0 } else { value };
   value as usize
}

fn escaped_at(line: &[char], index: usize) -> bool {
   let mut slashes = 0;
   let mut back = index;
   while back > 0 {
      back -= 1;
      if line[back] != '\\' {
         break;
      }
      slashes += 1;
   }
   slashes % 2 == 1
}

fn has_delimiter(line: &str) -> bool {
   let chars: Vec<char> = line.chars().collect();
   let mut escaped = 0;
   for (at, letter) in chars.iter().enumerate() {
      if *letter != '|' || !escaped_at(&chars, at) {
         continue;
      }
      escaped += 1;
      if escaped >= 2 {
         return true;
      }
   }
   chars.iter().enumerate().any(|(at, letter)| *letter == '|' && !escaped_at(&chars, at))
}

fn indented_code(line: &str) -> bool {
   line.starts_with("    ") || line.starts_with('\t')
}

fn fence_run(line: &str) -> Option<(char, usize)> {
   let trimmed = line.trim_start_matches(' ');
   if line.len() - trimmed.len() > 3 {
      return None;
   }
   let mark = trimmed.chars().next()?;
   if mark != '`' && mark != '~' {
      return None;
   }
   let run = trimmed.chars().take_while(|letter| *letter == mark).count();
   (run >= 3).then_some((mark, run))
}

fn can_be_table_line(line: &str) -> bool {
   !line.trim().is_empty() && !indented_code(line) && fence_run(line).is_none() && has_delimiter(line)
}

/// Splits one table row into trimmed cells, honouring escaped pipes.
#[must_use]
pub fn split_row(line: &str) -> Vec<String> {
   let text = if line.chars().any(|letter| letter == '|') {
      line.trim().to_owned()
   } else {
      line.replace("\\|", "|")
   };
   let mut inner = text.as_str();
   if let Some(rest) = inner.strip_prefix('|') {
      inner = rest;
   }
   if inner.ends_with('|') && !escaped_at(&inner.chars().collect::<Vec<char>>(), inner.chars().count() - 1) {
      inner = &inner[..inner.len() - 1];
   }
   let chars: Vec<char> = inner.chars().collect();
   let mut cells = Vec::new();
   let mut current = String::new();
   let mut at = 0;
   while at < chars.len() {
      let letter = chars[at];
      if letter == '\\' && chars.get(at + 1) == Some(&'|') && !escaped_at(&chars, at) {
         current.push('|');
         at += 2;
         continue;
      }
      if letter == '|' && !escaped_at(&chars, at) {
         cells.push(current.trim().to_owned());
         current.clear();
      } else {
         current.push(letter);
      }
      at += 1;
   }
   cells.push(current.trim().to_owned());
   cells
}

fn alignment(cell: &str) -> Option<Alignment> {
   let dashes = cell.strip_prefix(':').unwrap_or(cell);
   let dashes = dashes.strip_suffix(':').unwrap_or(dashes);
   if dashes.len() < 3 || !dashes.chars().all(|letter| letter == '-') {
      return None;
   }
   Some(match (cell.starts_with(':'), cell.ends_with(':')) {
      (true, true) => Alignment::Center,
      (true, false) => Alignment::Left,
      (false, true) => Alignment::Right,
      (false, false) => Alignment::None,
   })
}

fn separator(line: &str) -> Option<Vec<Alignment>> {
   if !can_be_table_line(line) {
      return None;
   }
   let cells = split_row(line);
   if cells.len() < 2 {
      return None;
   }
   cells.iter().map(|cell| alignment(cell.trim())).collect()
}

fn fence_mask(lines: &[&str]) -> Vec<bool> {
   let mut mask = vec![false; lines.len()];
   let mut open: Option<(char, usize)> = None;
   for (at, line) in lines.iter().enumerate() {
      match open {
         None => {
            if let Some(run) = fence_run(line) {
               open = Some(run);
               mask[at] = true;
            }
         },
         Some((mark, length)) => {
            mask[at] = true;
            let trimmed = line.trim_start();
            let run = trimmed.chars().take_while(|letter| *letter == mark).count();
            if run >= length && trimmed[mark.len_utf8() * run..].trim().is_empty() {
               open = None;
            }
         },
      }
   }
   mask
}

fn normalise(cells: &[String], width: usize) -> Vec<String> {
   (0..width).map(|at| cells.get(at).cloned().unwrap_or_default()).collect()
}

/// Every table in `markdown`, in order.
#[must_use]
pub fn tables(markdown: &str) -> Vec<Table> {
   let owned: Vec<String> = markdown.lines().map(ToOwned::to_owned).collect();
   let lines: Vec<&str> = owned.iter().map(String::as_str).collect();
   let fenced = fence_mask(&lines);
   let mut found = Vec::new();
   let mut at = 0;
   while at + 1 < lines.len() {
      let parsed = parse_at(&lines, &fenced, at);
      match parsed {
         Some((table, next)) => {
            found.push(table);
            at = next;
         },
         None => at += 1,
      }
   }
   found
}

fn parse_at(lines: &[&str], fenced: &[bool], start: usize) -> Option<(Table, usize)> {
   if start + 1 >= lines.len() || fenced[start] || fenced[start + 1] {
      return None;
   }
   if !can_be_table_line(lines[start]) || !can_be_table_line(lines[start + 1]) {
      return None;
   }
   let header = split_row(lines[start]);
   if header.len() < 2 {
      return None;
   }
   let alignments = separator(lines[start + 1])?;
   let width = alignments.len();
   let mut rows = Vec::new();
   let mut cursor = start + 2;
   while cursor < lines.len() && !fenced[cursor] && can_be_table_line(lines[cursor]) {
      if separator(lines[cursor]).is_some() {
         break;
      }
      rows.push(normalise(&split_row(lines[cursor]), width));
      cursor += 1;
   }
   if rows.is_empty() {
      return None;
   }
   Some((Table { header: normalise(&header, width), alignments, rows }, cursor))
}

fn pad(cell: &str, width: usize, alignment: Alignment) -> String {
   let width_chars = cell.chars().count();
   if width_chars >= width {
      return cell.to_owned();
   }
   let spare = width - width_chars;
   match alignment {
      Alignment::Right => format!("{}{cell}", " ".repeat(spare)),
      Alignment::Center => {
         let left = spare / 2;
         format!("{}{cell}{}", " ".repeat(left), " ".repeat(spare - left))
      },
      Alignment::Left | Alignment::None => format!("{cell}{}", " ".repeat(spare)),
   }
}

/// A table as lined-up text lines: header, then rows, at most `most` data rows.
#[must_use]
pub fn lines(table: &Table, most: usize) -> Vec<String> {
   let width = table.header.len();
   let mut widths = vec![3usize; width];
   let mut row_width = |row: &[String]| {
      for (at, cell) in row.iter().enumerate() {
         widths[at] = widths[at].max(cell.chars().count());
      }
   };
   row_width(&table.header);
   for row in &table.rows {
      row_width(row);
   }
   let render = |row: &[String], source: &Table| -> String {
      row.iter()
         .enumerate()
         .map(|(at, cell)| pad(cell, widths[at], source.alignments.get(at).copied().unwrap_or(Alignment::None)))
         .collect::<Vec<String>>()
         .join(" | ")
   };
   let rule = widths.iter().map(|width| "-".repeat(*width)).collect::<Vec<String>>().join("-+-");
   let mut out = vec![render(&table.header, table), rule];
   for row in table.rows.iter().take(most.max(1)) {
      out.push(render(row, table));
   }
   if table.rows.len() > most.max(1) {
      out.push(format!("… and {} more rows", table.rows.len() - most.max(1)));
   }
   out
}

/// The table as a code block, so its columns line up. Backticks in a cell cannot end the block.
#[must_use]
pub fn block(table: &Table, most: usize) -> String {
   let body = lines(table, most).join("\n").replace('`', "`\u{200b}");
   format!("```\n{body}\n```")
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn finds_a_table() {
      let text = "before\n| Name | Value |\n| :--- | ---: |\n| a | 1 |\n| longer | 22 |\nafter";
      let found = tables(text);
      assert_eq!(found.len(), 1);
      assert_eq!(found[0].header, vec!["Name", "Value"]);
      assert_eq!(found[0].alignments, vec![Alignment::Left, Alignment::Right]);
      assert_eq!(lines(&found[0], 50), vec!["Name   | Value", "-------+------", "a      |     1", "longer |    22"]);
   }

   #[test]
   fn ignores_fenced_and_plain_text() {
      assert!(tables("```\n| a | b |\n|---|---|\n| 1 | 2 |\n```").is_empty());
      assert!(tables("just | some text\nmore text").is_empty());
      assert!(tables("| a | b |\n| x | y |").is_empty());
   }

   #[test]
   fn keeps_escaped_pipes() {
      assert_eq!(split_row(r"| a \| b | c |"), vec!["a | b", "c"]);
   }

   #[test]
   fn caps_rows() {
      let mut text = String::from("| a | b |\n|---|---|\n");
      for row in 0..8 {
         text.push_str(&format!("| {row} | x |\n"));
      }
      let found = tables(&text);
      assert_eq!(found.len(), 1);
      let shown = lines(&found[0], 3);
      assert_eq!(shown.len(), 6);
      assert_eq!(shown[5], "… and 5 more rows");
      assert_eq!(max_rows(0.0), 5);
      assert_eq!(max_rows(9999.0), 500);
   }
}
