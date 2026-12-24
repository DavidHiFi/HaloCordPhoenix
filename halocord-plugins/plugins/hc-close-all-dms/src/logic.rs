//! Which DMs Close all DMs closes, with no Sunbird calls, so it tests on the
//! host.

/// A one-to-one DM, as `/users/@me/channels` lists it.
#[derive(Clone, Debug)]
pub struct Dm {
   pub id:     u64,
   /// Discord's channel type: 1 for a DM, 3 for a group.
   pub kind:   i64,
   /// The people in it besides you.
   pub people: Vec<u64>,
}

/// What to leave open.
#[derive(Clone, Debug, Default)]
pub struct Keep {
   pub friends: Vec<u64>,
   /// DM channel ids or user ids typed into the keep list.
   pub listed:  Vec<u64>,
}

/// The ids of the one-to-one DMs to close, in list order. Groups always stay,
/// since closing one leaves it for good.
#[must_use]
pub fn to_close(dms: &[Dm], keep: &Keep) -> Vec<u64> {
   dms
      .iter()
      .filter(|dm| dm.kind == 1)
      .filter(|dm| !keep.listed.contains(&dm.id))
      .filter(|dm| {
         !dm
            .people
            .iter()
            .any(|person| keep.friends.contains(person) || keep.listed.contains(person))
      })
      .map(|dm| dm.id)
      .collect()
}

/// Every id in `text`, split on commas, spaces or new lines.
#[must_use]
pub fn ids(text: &str) -> Vec<u64> {
   text
      .split([',', ' ', '\n', ';'])
      .filter_map(|part| part.trim().parse().ok())
      .collect()
}

/// `count` with `word`, plural when it is not one.
#[must_use]
pub fn plural(count: usize, word: &str) -> String {
   let ending = if count == 1 { "" } else { "s" };
   format!("{count} {word}{ending}")
}

#[cfg(test)]
mod tests {
   use super::*;

   fn dm(id: u64, kind: i64, people: &[u64]) -> Dm {
      Dm {
         id,
         kind,
         people: people.to_vec(),
      }
   }

   #[test]
   fn closes_one_to_one_dms_and_keeps_groups() {
      let dms = [dm(1, 1, &[10]), dm(2, 3, &[10, 11]), dm(3, 1, &[12])];
      assert_eq!(to_close(&dms, &Keep::default()), [1, 3]);
   }

   #[test]
   fn keeps_friends_and_listed_people_or_channels() {
      let dms = [dm(1, 1, &[10]), dm(2, 1, &[11]), dm(3, 1, &[12])];
      let keep = Keep {
         friends: vec![10],
         listed:  vec![3],
      };
      assert_eq!(to_close(&dms, &keep), [2]);
      let keep = Keep {
         friends: Vec::new(),
         listed:  vec![12],
      };
      assert_eq!(to_close(&dms, &keep), [1, 2]);
   }

   #[test]
   fn reads_ids_and_counts() {
      assert_eq!(ids("1, 2\n 3;x"), [1, 2, 3]);
      assert_eq!(plural(1, "DM"), "1 DM");
      assert_eq!(plural(4, "DM"), "4 DMs");
   }
}
