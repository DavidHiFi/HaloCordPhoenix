# Clean Channel Name

Takes emoji and decoration out of channel names in the channel list, only
on this device, using HaloCord's local rename override. Ported from
Equicord's CleanChannelName by AutumnVN, keeping its cleaning steps
(small caps and fullwidth letters folded, emoji out, pipes and odd
characters to the separator, voice and category names spaced).

Notes on the port:

- The original shows the real name again while the channel settings page
  is open, so you edit the true name. Plugins have no channel-editing
  signal here, so the cleaned name also shows in that page's title; the
  name you save still goes to Discord as typed.
- "Keep Original Name" is a menu row that toggles the channel in the
  ignored list; the SDK's menu rows have no tick box.
- Rust has no Unicode normalization, so the NFKC step covers fullwidth
  letters and ligatures, and emoji removal covers the common picture
  ranges, by hand.
- Servers with more channels than the override cap (4096) keep the excess
  names as they are.

Ships switched on; turning the plugin off puts the names back.
