# Quick Reply

Ctrl+Up and Ctrl+Down reply to the next older or newer message in the
channel open on screen, stepping from the last reply selected by the
shortcut. A failed history lookup leaves the composer alone. The shortcut
keeps the current view in place.
Ported from Vencord's QuickReply by fawn, Ven and pylix.

Missing half, plainly: the original's Ctrl+Shift+Up/Down opens its own
messages in the editor to edit them. HaloCord plugins have no call that
opens the message editor (Discord's pane edit command is not exposed, and
the client names no pending-edit command), so that half is not ported.
Replying uses the client's own pending-reply command. Landing the editor
half needs a fork hook: expose the chat pane's edit command to plugins
(the sigscan for it already exists for double-click-to-edit).

Also: the "Follow the No Reply Mention plugin" choice matches Enabled,
because HaloCord has no No Reply Mention plugin to follow yet. The shortcut reads the newest 100 cached message IDs and authors, falling back to Discord on a missing or unreadable cache. Guild channel checks are reused for up to three seconds in the same channel. The host
can set the composer reply but does not expose the reply picker state,
so manually selected or cancelled replies do not update the shortcut's cursor.

Ships switched off.
