//! Per-person notes with a separate local store for each signed-in account.

use std::collections::BTreeMap;

/// A new generation invalidates delayed callbacks, even after A → B → A.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Session {
    pub account: Option<u64>,
    generation: u64,
}

impl Session {
    pub fn switch(&mut self, account: Option<u64>) -> bool {
        let account = account.filter(|id| *id != 0);
        if account == self.account {
            return false;
        }
        self.account = account;
        self.generation = self.generation.wrapping_add(1);
        true
    }

    pub fn accepts(self, active: Self, front: Option<u64>) -> bool {
        self.account.is_some() && self == active && self.account == front
    }

    pub fn key(self) -> Option<String> {
        self.account.map(|id| format!("notes:{id}"))
    }
}

/// Commit the edit in memory only if the host accepted it for the active account.
pub fn change(
    notes: &mut BTreeMap<u64, String>,
    user: u64,
    replacement: Option<&str>,
    store: impl FnOnce(&BTreeMap<u64, String>) -> bool,
) -> bool {
    let before = match replacement {
        Some(note) => notes.insert(user, note.to_owned()),
        None => notes.remove(&user),
    };
    if store(notes) {
        return true;
    }
    if let Some(previous) = before {
        notes.insert(user, previous);
    } else {
        notes.remove(&user);
    }
    false
}

pub fn save_draft(save_on_close: bool, original: Option<&str>, draft: &str) -> bool {
    save_on_close && draft != original.unwrap_or_default() && nonempty(draft) != original
}

pub fn claim_allowed(user: u64, confirmation: &str, previous: Option<&str>) -> bool {
    user != 0
        && confirmation.trim() == "IMPORT"
        && previous.is_none_or(|old| old == user.to_string())
}

pub fn quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// `{"id":"note",...}`, ids in order so saves are stable.
pub fn encode(notes: &BTreeMap<u64, String>) -> String {
    let rows: Vec<String> = notes
        .iter()
        .map(|(id, note)| format!("{}:{}", quote(&id.to_string()), quote(note)))
        .collect();
    format!("{{{}}}", rows.join(","))
}

/// Adds Discord's own notes to `notes`. A person who already has a note here keeps it unless
/// `overwrite`. Gives how many were added or changed.
pub fn merge(
    notes: &mut BTreeMap<u64, String>,
    found: Vec<(u64, String)>,
    overwrite: bool,
) -> usize {
    let mut changed = 0;
    for (id, note) in found {
        let note = note.trim().to_owned();
        if note.is_empty() {
            continue;
        }
        let keep = notes
            .get(&id)
            .is_some_and(|old| !old.is_empty() && (!overwrite || *old == note));
        if !keep {
            notes.insert(id, note);
            changed += 1;
        }
    }
    changed
}

/// The stored value of a note after trimming its edges.
pub fn nonempty(note: &str) -> Option<&str> {
    let note = note.trim();
    (!note.is_empty()).then_some(note)
}

#[derive(Debug, PartialEq, Eq)]
pub struct StaleNote;

/// The next value if the editor still matches the saved note, including a deletion.
pub fn replacement<'a>(
    opened: Option<&str>,
    current: Option<&str>,
    draft: &'a str,
) -> Result<Option<&'a str>, StaleNote> {
    if opened != current {
        return Err(StaleNote);
    }
    Ok(nonempty(draft))
}

pub struct ResultPage<'a> {
    pub rows: Vec<(u64, &'a str)>,
    pub index: usize,
    pub count: usize,
}

/// Case-insensitive note text or partial ID matches in ascending ID order.
pub fn result_page<'a>(
    notes: &'a BTreeMap<u64, String>,
    query: &str,
    index: usize,
    size: usize,
) -> ResultPage<'a> {
    let query = query.trim().to_lowercase();
    let size = size.max(1);
    let last = notes.len().div_ceil(size).saturating_sub(1);
    let requested = index.min(last);
    let start = requested * size;
    if query.is_empty() {
        let rows = notes
            .iter()
            .skip(start)
            .take(size)
            .map(|(id, note)| (*id, note.as_str()))
            .collect();
        return ResultPage {
            rows,
            index: requested,
            count: notes.len().div_ceil(size),
        };
    }
    let numeric = query.bytes().all(|b| b.is_ascii_digit());
    let matches = |id: &u64, note: &str| {
        (numeric && id.to_string().contains(&query)) || note.to_lowercase().contains(&query)
    };
    // Keep only the requested page. If a deletion removed it, fall back to
    // the last few results instead of allocating a vector of every match.
    let mut hits = 0_usize;
    let mut rows = Vec::with_capacity(size.min(notes.len()));
    for (id, note) in notes {
        if matches(id, note) {
            if hits <= start && hits.is_multiple_of(size) {
                rows.clear();
            }
            if hits < start.saturating_add(size) {
                rows.push((*id, note.as_str()));
            }
            hits += 1;
        }
    }
    let count = hits.div_ceil(size);
    ResultPage {
        rows,
        index: requested.min(count.saturating_sub(1)),
        count,
    }
}

/// Bounded plain text for a search result, keeping full text in the editor.
pub fn preview(note: &str) -> String {
    const LIMIT: usize = 120;
    let mut chars = note
        .split_whitespace()
        .flat_map(|word| word.chars().chain([' ']));
    let mut line = chars.by_ref().take(LIMIT).collect::<String>();
    if chars
        .next()
        .is_some_and(|next| next != ' ' || chars.next().is_some())
    {
        line.pop();
        line.push('…');
    } else if line.ends_with(' ') {
        line.pop();
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_in_order() {
        let mut notes = BTreeMap::new();
        notes.insert(20, "two \"quoted\"\nlines".to_owned());
        notes.insert(10, "one".to_owned());
        assert_eq!(
            encode(&notes),
            r#"{"10":"one","20":"two \"quoted\"\nlines"}"#
        );
    }

    #[test]
    fn merge_keeps_own_notes() {
        let mut notes = BTreeMap::new();
        notes.insert(1, "mine".to_owned());
        let found = vec![
            (1, "theirs".to_owned()),
            (2, " new ".to_owned()),
            (3, "  ".to_owned()),
        ];
        assert_eq!(merge(&mut notes, found.clone(), false), 1);
        assert_eq!(notes[&1], "mine");
        assert_eq!(notes[&2], "new");
        assert!(!notes.contains_key(&3));
        assert_eq!(merge(&mut notes, found, true), 1);
        assert_eq!(notes[&1], "theirs");
    }

    #[test]
    fn finds_by_text_or_partial_id() {
        let notes = BTreeMap::from([(15, "Plays BÄSS".to_owned()), (26, "drums".to_owned())]);
        assert_eq!(
            result_page(&notes, "  bäss ", 0, 8).rows,
            [(15, "Plays BÄSS")]
        );
        assert_eq!(result_page(&notes, "6", 0, 8).rows, [(26, "drums")]);
        assert_eq!(result_page(&notes, " ", 0, 8).rows.len(), 2);
        let empty = result_page(&notes, "missing", usize::MAX, 8);
        assert!(empty.rows.is_empty());
        assert_eq!((empty.index, empty.count), (0, 0));
    }

    #[test]
    fn pages_are_ordered_and_shrink_after_an_edit() {
        let mut notes = BTreeMap::from([
            (8, "a".to_owned()),
            (2, "a".to_owned()),
            (4, "a".to_owned()),
        ]);
        let first = result_page(&notes, "a", 0, 2);
        assert_eq!(first.rows, [(2, "a"), (4, "a")]);
        assert_eq!((first.index, first.count), (0, 2));
        assert_eq!(result_page(&notes, "a", 1, 2).rows, [(8, "a")]);
        notes.insert(8, "b".to_owned());
        let clamped = result_page(&notes, "a", usize::MAX, 2);
        assert_eq!((clamped.index, clamped.count), (0, 1));
        assert_eq!(clamped.rows, [(2, "a"), (4, "a")]);
    }

    #[test]
    fn previews_flatten_and_bound_unicode() {
        assert_eq!(preview(" one\n\n two\tthree "), "one two three");
        assert_eq!(preview(&"é".repeat(120)), "é".repeat(120));
        assert_eq!(preview(&"é".repeat(121)), format!("{}…", "é".repeat(119)));
    }

    #[test]
    fn stale_edit_cannot_replace_or_recreate_a_note() {
        assert_eq!(
            replacement(Some("first"), Some("newer"), "draft"),
            Err(StaleNote)
        );
        assert_eq!(replacement(Some("first"), None, "draft"), Err(StaleNote));
        assert_eq!(replacement(None, Some("newer"), ""), Err(StaleNote));
        assert_eq!(
            replacement(Some("first"), Some("first"), " next "),
            Ok(Some("next"))
        );
        assert_eq!(replacement(Some("first"), Some("first"), "  "), Ok(None));
        assert_eq!(replacement(None, None, "first"), Ok(Some("first")));
    }

    #[test]
    fn account_switch_invalidates_import_lookup_and_old_page_even_after_return() {
        let mut session = Session::default();
        assert_eq!(session.key(), None);
        assert!(!session.accepts(session, None));
        assert!(!session.switch(Some(0)));
        assert!(session.switch(Some(11)));
        let first = session;
        assert_eq!(first.key().as_deref(), Some("notes:11"));
        assert!(first.accepts(session, Some(11)));
        // The host has not delivered the switch callback yet.
        assert!(!first.accepts(session, Some(22)));
        assert!(session.switch(Some(22)));
        let second = session;
        assert_ne!(first.key(), second.key());
        let store = BTreeMap::from([
            (first.key().unwrap(), "mine"),
            (second.key().unwrap(), "other"),
        ]);
        assert_eq!(store[&session.key().unwrap()], "other");
        assert!(!first.accepts(session, Some(22)));
        assert!(session.switch(Some(11)));
        assert!(!first.accepts(session, Some(11)));
        assert!(!second.accepts(session, Some(11)));
        assert_eq!(store[&session.key().unwrap()], "mine");
        assert!(!session.switch(Some(11)));
        assert!(session.switch(None));
        assert!(!second.accepts(session, None));
        assert!(session.key().is_none());
    }

    #[test]
    fn old_notes_require_an_explicit_claim_and_cannot_follow_a_switch() {
        assert!(!claim_allowed(4, "", None));
        assert!(!claim_allowed(0, "IMPORT", None));
        assert!(claim_allowed(4, "IMPORT", None));
        assert!(claim_allowed(4, " IMPORT ", Some("4")));
        assert!(!claim_allowed(5, "IMPORT", Some("4")));
        assert!(!claim_allowed(4, "IMPORT", Some("bad")));
    }

    #[test]
    fn failed_autosave_delete_and_new_note_leave_the_saved_copy_untouched() {
        let mut notes = BTreeMap::from([(14, "old".to_owned())]);
        let initial = notes.clone();
        for (user, note) in [(14, Some("new")), (14, None), (1, Some("draft"))] {
            assert!(!change(&mut notes, user, note, |_| false));
            assert_eq!(notes, initial);
        }
        assert!(change(&mut notes, 14, Some("saved"), |next| next[&14] == "saved"));
        assert_eq!(notes[&14], "saved");
        assert!(change(&mut notes, 14, None, BTreeMap::is_empty));
        assert!(notes.is_empty());
    }

    #[test]
    fn ordinary_close_honours_the_setting_and_avoids_rewriting_unchanged_notes() {
        assert!(save_draft(true, Some("old"), "new"));
        assert!(save_draft(true, Some("old"), ""));
        assert!(!save_draft(false, Some("old"), "new"));
        assert!(!save_draft(true, Some("unchanged"), " unchanged "));
        assert!(!save_draft(true, None, "  "));
    }

    #[test]
    fn sparse_filtered_pages_clamp_without_keeping_all_matches() {
        let notes = (1..=2_000)
            .map(|id| {
                (
                    id,
                    if id % 11 == 0 {
                        "YES".to_owned()
                    } else {
                        "no".to_owned()
                    },
                )
            })
            .collect();
        let last = result_page(&notes, "yes", usize::MAX, 8);
        assert_eq!((last.count, last.index, last.rows.len()), (23, 22, 5));
        assert_eq!(last.rows.last(), Some(&(1991, "YES")));
        let mid = result_page(&notes, "yes", 2, 8);
        assert_eq!(mid.rows[0], (187, "YES"));
        assert_eq!(mid.rows.len(), 8);
        assert_eq!(
            result_page(&notes, "yes", usize::MAX, usize::MAX)
                .rows
                .len(),
            181
        );
    }
}
