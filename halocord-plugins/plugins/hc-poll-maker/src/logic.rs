//! PollMaker's text poll, as in TestCord's plugin.

/// The number keycaps, one per option, so a poll holds at most ten.
pub const NUMBERS: [&str; 10] = ["1️⃣", "2️⃣", "3️⃣", "4️⃣", "5️⃣", "6️⃣", "7️⃣", "8️⃣", "9️⃣", "🔟"];

/// Splits `question | option | option` and lays the poll out, or `None` when there is
/// no question or fewer than two options.
#[must_use]
pub fn poll(text: &str, icon: &str, max: usize) -> Option<String> {
   let mut parts = text.split('|').map(str::trim).filter(|part| !part.is_empty());
   let question = parts.next()?;
   let choices: Vec<&str> = parts.take(max.clamp(2, NUMBERS.len())).collect();
   if choices.len() < 2 {
      return None;
   }
   let body: Vec<String> = choices
      .iter()
      .zip(NUMBERS)
      .map(|(choice, number)| format!("{number} {choice}"))
      .collect();
   let head = if icon.is_empty() {
      format!("**{question}**")
   } else {
      format!("{icon} **{question}**")
   };
   Some(format!("{head}\n{}", body.join("\n")))
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn lays_out() {
      assert_eq!(
         poll("Pizza? | yes | no ", "📊", 10).as_deref(),
         Some("📊 **Pizza?**\n1️⃣ yes\n2️⃣ no")
      );
   }

   #[test]
   fn needs_two_options() {
      assert_eq!(poll("Pizza? | yes", "📊", 10), None);
      assert_eq!(poll(" | | ", "📊", 10), None);
   }

   #[test]
   fn caps_options() {
      let text = format!("q|{}", ["x"; 12].join("|"));
      assert_eq!(poll(&text, "", 10).unwrap().lines().count(), 11);
      assert_eq!(poll(&text, "", 3).unwrap().lines().count(), 4);
   }
}
