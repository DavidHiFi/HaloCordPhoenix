//! Legacy package approvals from DavidHiFi/HaloCord-Discord-Phoenix at
//! de81806db660e77e26323013a23d8178ab20a8c8:index.json.

static APPROVED_PACKAGES: &[(&str, &str)] = include!("legacy_catalogue_entries.rs");

/// Returns whether the exact filename and lowercase SHA-256 hex digest are
/// approved.
pub(super) fn matches(filename: &str, sha256: &str) -> bool {
   APPROVED_PACKAGES
      .binary_search_by(|&(approved_filename, _)| approved_filename.cmp(filename))
      .is_ok_and(|index| APPROVED_PACKAGES[index].1 == sha256)
}

#[cfg(test)]
mod tests {
   use super::{
      APPROVED_PACKAGES,
      matches,
   };

   const WASM_FILE: &str = "hc-abbreviation.wasm";
   const WASM_DIGEST: &str = "3bee3c234358aeb21349017246922e57fdcc0d6a7e8daa9a451e67b5b0997aa0";
   const JS_FILE: &str = "hc-deck.js";
   const JS_DIGEST: &str = "10891d3c95bf5744645e3575e05cc3a8ed31974527a108f018a4cee33282a385";

   #[test]
   fn accepts_pinned_wasm_and_js_packages() {
      assert!(matches(WASM_FILE, WASM_DIGEST));
      assert!(matches(JS_FILE, JS_DIGEST));
   }

   #[test]
   fn rejects_wrong_hash_extension_and_path() {
      assert!(!matches(WASM_FILE, JS_DIGEST));
      assert!(!matches("hc-abbreviation.js", WASM_DIGEST));
      assert!(!matches("./hc-abbreviation.wasm", WASM_DIGEST));
   }

   #[test]
   fn rejects_filename_and_digest_case_changes() {
      assert!(!matches("HC-abbreviation.wasm", WASM_DIGEST));
      assert!(!matches("hc-deck.JS", JS_DIGEST));
      assert!(!matches(WASM_FILE, &WASM_DIGEST.to_ascii_uppercase()));
   }

   #[test]
   fn finds_every_entry_in_strict_filename_order() {
      assert!(!APPROVED_PACKAGES.is_empty());
      for pair in APPROVED_PACKAGES.windows(2) {
         assert!(pair[0].0 < pair[1].0);
      }
      for &(filename, digest) in APPROVED_PACKAGES {
         assert!(matches(filename, digest), "{filename}");
      }
   }
}
