//! What someone may do in a channel, worked out from roles and overwrites.

pub const ADMINISTRATOR: u64 = 1 << 3;
pub const CONNECT: u64 = 1 << 20;
pub const MOVE_MEMBERS: u64 = 1 << 24;

/// One channel overwrite: who it is for, and what it allows and denies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Overwrite {
   pub id:     u64,
   /// Whether it is for one member rather than a role.
   pub member: bool,
   pub allow:  u64,
   pub deny:   u64,
}

/// Someone in a server, as far as permissions go.
#[derive(Clone, Debug, Default)]
pub struct Member {
   pub user:  u64,
   pub owner: bool,
   /// The roles they hold, without @everyone.
   pub roles: Vec<u64>,
}

/// What `member` may do on server `guild` whose roles grant `roles`, in a
/// channel with `overwrites`. The @everyone role has the server's own id.
#[must_use]
pub fn effective(member: &Member, guild: u64, roles: &[(u64, u64)], overwrites: &[Overwrite]) -> u64 {
   if member.owner {
      return u64::MAX;
   }
   let mut allowed = roles
      .iter()
      .filter(|(role, _)| *role == guild || member.roles.contains(role))
      .fold(0, |all, (_, bits)| all | bits);
   if allowed & ADMINISTRATOR != 0 {
      return u64::MAX;
   }
   let mut apply = |wanted: &dyn Fn(&Overwrite) -> bool| {
      let (allow, deny) = overwrites
         .iter()
         .filter(|over| wanted(over))
         .fold((0, 0), |(allow, deny), over| (allow | over.allow, deny | over.deny));
      allowed = (allowed & !deny) | allow;
   };
   apply(&|over| !over.member && over.id == guild);
   apply(&|over| !over.member && over.id != guild && member.roles.contains(&over.id));
   apply(&|over| over.member && over.id == member.user);
   allowed
}

#[cfg(test)]
mod tests {
   use super::*;

   const GUILD: u64 = 1;

   fn member(roles: &[u64]) -> Member {
      Member { user: 9, owner: false, roles: roles.to_vec() }
   }

   fn over(id: u64, member: bool, allow: u64, deny: u64) -> Overwrite {
      Overwrite { id, member, allow, deny }
   }

   #[test]
   fn roles_add_up() {
      let roles = [(GUILD, CONNECT), (5, MOVE_MEMBERS), (6, 1)];
      assert_eq!(effective(&member(&[5]), GUILD, &roles, &[]), CONNECT | MOVE_MEMBERS);
   }

   #[test]
   fn owners_and_administrators_may_do_all() {
      let owner = Member { owner: true, ..member(&[]) };
      assert_eq!(effective(&owner, GUILD, &[], &[]), u64::MAX);
      let roles = [(GUILD, 0), (5, ADMINISTRATOR)];
      let deny = [over(GUILD, false, 0, CONNECT)];
      assert_eq!(effective(&member(&[5]), GUILD, &roles, &deny), u64::MAX);
   }

   #[test]
   fn overwrites_go_everyone_then_roles_then_member() {
      let roles = [(GUILD, CONNECT), (5, 0)];
      let closed = over(GUILD, false, 0, CONNECT);
      assert_eq!(effective(&member(&[]), GUILD, &roles, &[closed]), 0);
      let open = over(5, false, CONNECT, 0);
      assert_eq!(effective(&member(&[5]), GUILD, &roles, &[open, closed]), CONNECT);
      let mine = over(9, true, 0, CONNECT);
      assert_eq!(effective(&member(&[5]), GUILD, &roles, &[mine, open, closed]), 0);
   }
}
