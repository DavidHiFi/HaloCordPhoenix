//! The text `/versions` shows, kept apart so it tests without the host.

/// One line per fact, ready for a bug report.
pub fn report(sunbird: &str, system: &str, plugin: &str) -> String {
   let sunbird = if sunbird.trim().is_empty() { "unknown" } else { sunbird.trim() };
   format!("HaloCord {sunbird}\nSystem: {system}\nVersions plugin {plugin}")
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn lists_each_fact() {
      assert_eq!(
         report("0.4.2", "Windows", "0.1.0"),
         "HaloCord 0.4.2\nSystem: Windows\nVersions plugin 0.1.0"
      );
   }

   #[test]
   fn blank_version_says_unknown() {
      assert!(report(" ", "Linux", "0.1.0").starts_with("HaloCord unknown\n"));
   }
}
