use super::{FORMATS, next, picker_display, picker_time, stamp, tag};

fn new_york(at: i64) -> i64 {
   // The March and November 2026 transitions used by the V8 fixtures.
   if (1_772_953_200..1_793_512_800).contains(&at) { -14_400 } else { -18_000 }
}

#[test]
fn shortcuts_match_original_v8_fixtures() {
   for row in include_str!("../shortcuts.tsv").lines() {
      let [iso, epoch, input, expected]: [&str; 4] =
         row.split('\t').collect::<Vec<_>>().try_into().unwrap();
      let epoch = epoch.parse().unwrap();
      let actual = stamp(input, |minutes| next(minutes, epoch, new_york));
      assert_eq!(actual.as_deref().unwrap_or(input), expected, "{iso} {input}");
   }
}

#[test]
fn picker_clear_returns_to_current_time_and_rounds_like_original() {
   let now = 1_797_699_600_500;
   assert_eq!(picker_time("", now, new_york), Some(1_797_699_601));
   assert_eq!(picker_time("2026-12-19T12:00", now, new_york), Some(1_797_699_600));
   assert_eq!(picker_time("   ", now, new_york), Some(1_797_699_601));
}

#[test]
fn picker_rejects_invalid_dates_and_keeps_the_unix_epoch() {
   let now = 1_797_699_600_500;
   for invalid in ["2026-12-", "2026-02-29", "2026-12-18 13:37 pm", "2026-12-18 1:60 pm"] {
      assert_eq!(picker_time(invalid, now, new_york), None, "{invalid}");
   }
   assert_eq!(picker_time("1970-01-01T00:00", now, |_| 0), Some(0));
}

#[test]
fn every_picker_format_writes_the_selected_tag() {
   let at = picker_time("2026-11-01T01:30", 0, new_york).unwrap();
   assert_eq!(at, 1_793_511_000);
   assert_eq!(FORMATS.map(|format| tag(at, format)), [
      "<t:1793511000>", "<t:1793511000:t>", "<t:1793511000:T>", "<t:1793511000:d>",
      "<t:1793511000:D>", "<t:1793511000:f>", "<t:1793511000:F>", "<t:1793511000:s>",
      "<t:1793511000:S>", "<t:1793511000:R>",
   ]);
}

#[test]
fn picker_display_changes_only_where_input_affects_the_output() {
   let now = 1_797_699_600_500;
   let display = |text, format| picker_display(picker_time(text, now, new_york), format, now, new_york);
   let incomplete = display("2026-12-", "");
   let invalid = display("2026-02-29", "");
   assert_eq!(incomplete.labels, invalid.labels);
   assert_eq!(incomplete.preview, invalid.preview);
   assert!(incomplete.insert_disabled && invalid.insert_disabled);

   let valid = display("2026-12-19 1:00 pm", "");
   assert_ne!(valid.labels, invalid.labels);
   assert_ne!(valid.preview, invalid.preview);
   assert!(!valid.insert_disabled);

   let equivalent = display("2026-12-19T13:00", "");
   assert_eq!(valid.labels, equivalent.labels);
   assert_eq!(valid.preview, equivalent.preview);

   let short_time = display("2026-12-19T13:00", "t");
   assert_eq!(valid.labels, short_time.labels);
   assert_ne!(valid.preview, short_time.preview);
   assert!(!short_time.insert_disabled);
}
