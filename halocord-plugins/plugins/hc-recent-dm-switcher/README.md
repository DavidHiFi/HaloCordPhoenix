# Recent DM Switcher

Ctrl+Tab and Ctrl+Shift+Tab step through your most recent DMs. Ported from
Equicord's RecentDMSwitcher by mmeta, keeping its settings (picker style,
row or current only, how many to keep, row length, avatars).

Rebuilt around how HaloCord shortcuts work: they fire on press only, with
no key-release event to end a held Ctrl+Tab. So each press steps one DM
and lands on it at once, the picker shows where you are, and a pause of
1500 ms ends the run (the next press starts again from the top). The
picker closes on its own after the "Picker stays for" setting.

Other differences:

- Your recent DMs are learned from messages arriving in the open DM and
  from channel events, since plugins get no channel-changed event.
- Clearing the history is a new `/recentdmclear` command (the original's
  button sat in its settings page).
- The toast style uses Discord's banner, whose timing is Discord's own,
  so there is no toast-duration setting.

Ships switched off.
