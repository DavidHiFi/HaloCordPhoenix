//! What Declutter takes away for a set of switches: the profile keys it strips from user data and
//! the client views it hides.

/// The switches that change what is stripped or hidden.
#[derive(Clone, Copy, Default)]
pub struct Switches {
   pub decoration:  bool,
   pub nameplate:   bool,
   pub effect:      bool,
   pub frame:       bool,
   pub clan:        bool,
   pub name_styles: bool,
   pub shop:        bool,
   pub quests:      bool,
   pub gift:        bool,
   pub orbs:        bool,
   pub tooltips:    bool,
}

/// The keys to take out of every user and member object.
pub fn keys(on: Switches) -> Vec<String> {
   [
      (on.decoration, &["avatar_decoration_data"][..]),
      (on.nameplate, &["nameplate"][..]),
      (on.effect, &["profile_effect"][..]),
      (on.frame, &["profile_frame"][..]),
      (on.clan, &["clan", "primary_guild"][..]),
      (on.name_styles, &["display_name_styles"][..]),
   ]
   .into_iter()
   .filter(|(wanted, _)| *wanted)
   .flat_map(|(_, keys)| keys.iter().map(|key| (*key).to_owned()))
   .collect()
}

/// The ids `tweaks.hide` takes for the switches that hide a part of the client.
pub fn views(on: Switches) -> Vec<&'static str> {
   [
      (on.shop, &["dm.shop"][..]),
      (on.quests, &["dm.quests"][..]),
      (on.gift, &["composer.gift"][..]),
      (on.orbs, &["view:discord_desktop_profile::nav::status::OrbWalletHost"][..]),
      (on.tooltips, &["view:leyline::tooltip_view::Tooltip", "view:leyline::hosted::tooltip::Tooltip"][..]),
   ]
   .into_iter()
   .filter(|(wanted, _)| *wanted)
   .flat_map(|(_, ids)| ids.iter().copied())
   .collect()
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn nothing_on_strips_nothing() {
      assert!(keys(Switches::default()).is_empty());
      assert!(views(Switches::default()).is_empty());
   }

   #[test]
   fn clan_takes_both_keys() {
      let on = Switches { clan: true, nameplate: true, ..Switches::default() };
      assert_eq!(keys(on), ["nameplate", "clan", "primary_guild"]);
   }

   #[test]
   fn hides_follow_switches() {
      let on = Switches { shop: true, gift: true, tooltips: true, ..Switches::default() };
      let ids = views(on);
      assert_eq!(ids.len(), 4);
      assert_eq!(ids[0], "dm.shop");
      assert_eq!(ids[1], "composer.gift");
      assert!(ids[2..].iter().all(|id| id.starts_with("view:")));
   }
}
