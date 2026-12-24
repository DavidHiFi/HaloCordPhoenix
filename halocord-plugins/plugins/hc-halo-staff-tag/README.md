# Staff Tag (hc-halo-staff-tag)

StaffTag for Discord Phoenix. In the open server, its owner, anyone holding Administrator and
anyone holding a permission to moderate or manage get a mark in four places, each a setting:

- **On messages**: a crown after the author's name, in their role colour.
- **In the member list**: the same crown (not on the owner, whom Discord crowns there already).
- **Under voice channels**: the same crown after the names of people in voice channels. This needs
  a HaloCord whose loader takes the `voice-user` decoration; on one without it the plugin logs
  "this HaloCord has no voice-user decoration" once and the other places still work.
- **On profiles**: a crown badge, its tooltip the label ("Owner", "Admin", "Management"), on a
  profile opened in the server. The plugin adds it to the `/users/{id}/profile` answer, the way
  profile badges reach Desktop Phoenix's popout; the picture is Twemoji's crown (CC-BY 4.0) from
  jsDelivr, since Phoenix draws profile badges from an image address. That address is outside
  Discord, so the plugin needs the `http` grant: HaloCord drops a response rewrite that points
  Discord at a host the plugin may not reach.

The crown, the role colour (off: gold, silver and bronze) and the three labels are settings too, as
are skipping bots and yourself. Roles come from what Discord already keeps for the server (its
cache, message authors and voice states), so nothing is asked of Discord; someone whose roles aren't
known yet is looked up once in the cache and gets no mark until they are known. Use it or More User
Tags, not both.

`current_place()` names no server on desktop HaloCord (its `Platform::here` fills only the
channel), so the plugin finds the open server from the channel's row in Phoenix's cache (its key is
`<server id, 20 digits>:<channel id, 20 digits>`).

## HaloCord builds and what is proven

Messages, the member list and profiles work on stock Sunbird. Seen working on Sunbird 0.8.1 with
Discord Phoenix 2.0.100825 on Linux: in an open server it found the roles and members Phoenix keeps
and marked the staff among them. Voice channels need the `voice-user` decoration, which no released
HaloCord has yet.

## Tests

`rustc --edition 2024 --test plugins/hc-halo-staff-tag/src/logic.rs --crate-name hc_halo_staff_tag --out-dir target/logic && target/logic/hc_halo_staff_tag`
