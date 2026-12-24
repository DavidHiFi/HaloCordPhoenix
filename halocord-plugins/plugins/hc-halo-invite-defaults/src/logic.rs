//! Which invite requests get Halo's defaults, with no Discord calls.

/// Discord's own expiry for the invite dialog's first link: seven days.
pub const DISCORD_FIRST_AGE: i64 = 604_800;

/// One number field of the request body.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Field {
   #[default]
   Missing,
   Whole(i64),
   /// There, but not a whole number this plugin reads: the request is left alone.
   Unreadable,
}

/// The fields of a `POST /channels/{id}/invites` body that decide what happens.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Asked {
   pub max_age:  Field,
   pub max_uses: Field,
   /// Discord sends `unique: true` when someone picks settings and makes a new link.
   pub unique:   Option<bool>,
}

/// A JSON number as a whole number: integers, and floats with nothing after the point.
#[must_use]
pub fn whole(number: f64) -> Option<i64> {
   let in_range = number.is_finite() && number.fract() == 0.0 && number.abs() < 1e15;
   // Checked above to be whole and well inside i64, so the cast is exact.
   #[expect(clippy::cast_possible_truncation, reason = "checked whole and in range")]
   in_range.then_some(number as i64)
}

/// The expiry and use limit to send in place of Discord's, or none to leave the request alone.
///
/// Only the link the invite dialog makes by itself is changed: seven days, no limit, not
/// unique. A link made from the dialog's own settings (`unique`) is what the person chose.
#[must_use]
pub fn rewrite(asked: Asked, age: i64, uses: i64) -> Option<(i64, i64)> {
   if asked.unique == Some(true) {
      return None;
   }
   let first_age = matches!(asked.max_age, Field::Missing | Field::Whole(DISCORD_FIRST_AGE));
   let first_uses = matches!(asked.max_uses, Field::Missing | Field::Whole(0));
   if !first_age || !first_uses {
      return None;
   }
   let (age, uses) = (valid_age(age), valid_uses(uses));
   if asked.max_age == Field::Whole(age) && asked.max_uses == Field::Whole(uses) {
      return None;
   }
   Some((age, uses))
}

/// One of the expiries Discord's dialog offers, else never.
#[must_use]
pub fn valid_age(seconds: i64) -> i64 {
   if [1800, 3600, 21_600, 43_200, 86_400, 604_800].contains(&seconds) { seconds } else { 0 }
}

/// One of the limits Discord's dialog offers, else none.
#[must_use]
pub fn valid_uses(uses: i64) -> i64 {
   if [1, 5, 10, 25, 50, 100].contains(&uses) { uses } else { 0 }
}

/// Whether `path` (before any query) is a channel's invite list, `/channels/{id}/invites`.
#[must_use]
pub fn is_channel_invites(path: &str) -> bool {
   let path = path.split('?').next().unwrap_or_default();
   let mut parts = path.trim_start_matches('/').split('/');
   matches!(
      (parts.next(), parts.next(), parts.next(), parts.next()),
      (Some("channels"), Some(id), Some("invites"), None)
         if !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit())
   )
}

#[cfg(test)]
mod tests {
   use super::*;

   fn field(value: Option<i64>) -> Field {
      value.map_or(Field::Missing, Field::Whole)
   }

   fn asked(max_age: Option<i64>, max_uses: Option<i64>, unique: Option<bool>) -> Asked {
      Asked {
         max_age: field(max_age),
         max_uses: field(max_uses),
         unique,
      }
   }

   #[test]
   fn unreadable_fields_leave_the_request_alone() {
      let odd = Asked {
         max_age:  Field::Unreadable,
         max_uses: Field::Whole(0),
         unique:   None,
      };
      assert_eq!(rewrite(odd, 0, 0), None);
      let odd = Asked {
         max_age:  Field::Whole(604_800),
         max_uses: Field::Unreadable,
         unique:   None,
      };
      assert_eq!(rewrite(odd, 0, 0), None);
   }

   #[test]
   fn whole_reads_integral_floats_only() {
      assert_eq!(whole(3600.0), Some(3600));
      assert_eq!(whole(604_800.0), Some(604_800));
      assert_eq!(whole(3600.5), None);
      assert_eq!(whole(f64::NAN), None);
      assert_eq!(whole(1e300), None);
   }

   #[test]
   fn first_link_gets_never_and_no_limit() {
      let first = asked(Some(604_800), Some(0), None);
      assert_eq!(rewrite(first, 0, 0), Some((0, 0)));
      let first = asked(Some(604_800), Some(0), Some(false));
      assert_eq!(rewrite(first, 0, 0), Some((0, 0)));
   }

   #[test]
   fn missing_fields_count_as_discords_first_link() {
      assert_eq!(rewrite(asked(None, None, None), 0, 0), Some((0, 0)));
      assert_eq!(rewrite(asked(None, Some(0), None), 86_400, 5), Some((86_400, 5)));
   }

   #[test]
   fn chosen_settings_are_left_alone() {
      assert_eq!(rewrite(asked(Some(604_800), Some(0), Some(true)), 0, 0), None);
      assert_eq!(rewrite(asked(Some(3600), Some(0), None), 0, 0), None);
      assert_eq!(rewrite(asked(Some(604_800), Some(10), None), 0, 0), None);
      assert_eq!(rewrite(asked(Some(0), Some(0), Some(true)), 3600, 1), None);
   }

   #[test]
   fn nothing_to_change_when_the_defaults_are_discords() {
      assert_eq!(rewrite(asked(Some(604_800), Some(0), None), 604_800, 0), None);
   }

   #[test]
   fn odd_setting_values_fall_back_to_never_and_no_limit() {
      assert_eq!(valid_age(12), 0);
      assert_eq!(valid_age(-5), 0);
      assert_eq!(valid_age(1800), 1800);
      assert_eq!(valid_uses(7), 0);
      assert_eq!(valid_uses(100), 100);
      assert_eq!(rewrite(asked(Some(604_800), Some(0), None), 99, 3), Some((0, 0)));
   }

   #[test]
   fn only_a_channels_invite_list_matches() {
      assert!(is_channel_invites("/channels/123/invites"));
      assert!(is_channel_invites("channels/123/invites?x=1"));
      assert!(!is_channel_invites("/channels/123/invites/abc"));
      assert!(!is_channel_invites("/channels/abc/invites"));
      assert!(!is_channel_invites("/guilds/123/invites"));
      assert!(!is_channel_invites("/invites/abc"));
      assert!(!is_channel_invites("/channels//invites"));
   }
}
