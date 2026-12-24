//! The pinned list, kept in the original's JSON form (`["id", ...]`), newest first.

/// The server ids in the saved list. Anything that is not a list reads as empty, as before.
pub fn parse(list: &str) -> Vec<String> {
   let Some(inner) = list.trim().strip_prefix('[').and_then(|rest| rest.strip_suffix(']')) else {
      return Vec::new();
   };
   inner
      .split(',')
      .map(|item| item.trim().trim_matches('"').trim())
      .filter(|id| !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit()))
      .map(str::to_owned)
      .collect()
}

pub fn render(ids: &[String]) -> String {
   let quoted = ids.iter().map(|id| format!("\"{id}\"")).collect::<Vec<_>>();
   format!("[{}]", quoted.join(","))
}

/// The list after pinning `id`: added at the front, once.
pub fn pin(mut ids: Vec<String>, id: &str) -> Vec<String> {
   if !ids.iter().any(|known| known == id) {
      ids.insert(0, id.to_owned());
   }
   ids
}

pub fn unpin(mut ids: Vec<String>, id: &str) -> Vec<String> {
   ids.retain(|known| known != id);
   ids
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn reads_the_original_list() {
      assert_eq!(parse(r#"["1", "22"]"#), vec!["1", "22"]);
      assert_eq!(parse("[]"), Vec::<String>::new());
      assert_eq!(parse("not json"), Vec::<String>::new());
   }

   #[test]
   fn pins_to_the_front_once() {
      let ids = pin(vec!["1".to_owned()], "2");
      assert_eq!(ids, vec!["2", "1"]);
      assert_eq!(pin(ids.clone(), "1"), ids);
      assert_eq!(render(&unpin(ids, "2")), r#"["1"]"#);
   }

   #[test]
   fn round_trips() {
      let ids = vec!["10".to_owned(), "20".to_owned()];
      assert_eq!(parse(&render(&ids)), ids);
   }
}
