//! Sparkle wrapping, with no Sunbird calls, so it tests on the host.

/// `text` between `left` and `right`, a space on each side.
#[must_use]
pub fn starify(text: &str, left: &str, right: &str) -> String {
   format!("{left} {text} {right}")
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn wraps_like_the_original() {
      assert_eq!(starify("hi", "✦ﾟ｡⋆", "⋆｡ﾟ✦"), "✦ﾟ｡⋆ hi ⋆｡ﾟ✦");
   }
}
