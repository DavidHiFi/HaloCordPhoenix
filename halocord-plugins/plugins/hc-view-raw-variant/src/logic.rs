//! Pure helpers for View Raw Variant, kept apart so they can be tested without the host.

/// What was right clicked.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Thing {
   User,
   Channel,
   Server,
}

/// The API path that returns `thing`'s raw data.
pub fn path(thing: Thing, id: u64) -> String {
   match thing {
      Thing::User => format!("/users/{id}"),
      Thing::Channel => format!("/channels/{id}"),
      Thing::Server => format!("/guilds/{id}"),
   }
}

/// The viewer's title.
pub fn title(thing: Thing, name: Option<&str>) -> String {
   let kind = match thing {
      Thing::User => "user",
      Thing::Channel => "channel",
      Thing::Server => "server",
   };
   match name.filter(|name| !name.is_empty()) {
      Some(name) => format!("Raw {kind} · {name}"),
      None => format!("Raw {kind}"),
   }
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn paths() {
      assert_eq!(path(Thing::User, 1), "/users/1");
      assert_eq!(path(Thing::Channel, 2), "/channels/2");
      assert_eq!(path(Thing::Server, 3), "/guilds/3");
   }

   #[test]
   fn titles() {
      assert_eq!(title(Thing::Server, Some("Club")), "Raw server · Club");
      assert_eq!(title(Thing::User, Some("")), "Raw user");
   }
}
