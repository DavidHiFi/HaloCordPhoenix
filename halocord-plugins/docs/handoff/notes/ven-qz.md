# Vencord and Equicord ports: the 18 rows nobody else covered

Branch `ven-qz` in HaloCord-Sunbird, pull request #12. Base main at 3af1741. Every plugin ships switched off. Pure logic lives in each plugin's `logic.rs` with tests; the shared host test crate is `D:\Agent Work\sunbird-swarm\ven-qz-hosttest`.

| Plugin | Commit | Grants | Gaps against the original |
|---|---|---|---|
| Signature | 9cce0bd | messages | The message context menu toggle became `/signature` and a composer button. |
| Talk In Reverse | 489c9d4 | messages | None known. |
| Write Upper Case | 892ea94 | messages | None known. |
| Silence Users | fb012d4 | rewrite | No NOTIFICATION_CREATE event to drop, so mobile push from the server is untouched. |
| Reply Ping Control | 2f94312 | rewrite | None known. |
| Split Large Messages | b77a9dd | messages, discord_write | Bypassing the composer's own length block needs a fork; the send hook only sees what the composer lets through. |
| Tone Indicators | 278e17b | gateway | A line under the message instead of hover tooltips on each tag. |
| Unit Converter | 345cf48 | none | None known. |
| Repeat Messages | a64f50e | discord_write | A second menu row instead of Shift+click; files are re-sent as links. |
| Sed Enhanced | 87105f7 | messages, discord_write, gateway | No pending-reply target; sticky flag done by lookbehind; the `v` flag is read as `u`. |
| Pronouns | 7efc5da | discord_read | Shown after the name, not in the header slot; looking up missing profiles is an extra, off by default. |
| Save Favorite GIFs | 88a4439 | discord_read, http | Links go to the clipboard instead of a saved file. |
| Quick Theme Switcher | 0b60dab | http, desktop only | "As listed" sort; online theme links kept in a setting; keys are Ctrl+Shift based. |
| Scheduled Messages | a06f4fc | messages, discord_read, discord_write | No phantom messages, attachments or reactions; a preset picker plus five commands replace the date modal; the phone icon name `Clock` is a guess. |

Docs commit 892a951: workspace members, README bullets, changelog lines, and the README disclaimer reworded now that some plugins send messages.

## Not ported

| Plugin | Status | Evidence |
|---|---|---|
| StopAutoUnread | not-needed | No auto-unread or UNREADS_ALL code in the Phoenix binary. A blind request blocker would also block the owner's own manual changes. |
| RPC Editor | needs-fork:new:outgoing-presence-rewrite | The rewrite grant only covers incoming events and there is no gateway on-send hook. |
| Sekai Stickers | needs-fork:new:attachment-upload | Needs file upload and canvas text with fonts. |
| Quoter | needs-fork:new:attachment-upload | Draws the quote on a canvas and uploads it through UploadHandler. Sunbird has no upload call; the commands attachment option only receives bytes. |

## Checks

- Wasm build and lint: GitHub run 48672398582 on head fa660b0, both jobs green ("Test and lint", "Build plugins").
- It took four rounds. Fixes after the first push: 0cb6b32 and the one before it (Signature and Scheduled Messages keep the UI error type), ab210f1 (Quick Theme Switcher shortcuts are Hook tags; with `tags: Hook` the macro drops unknown u32 tags), c71ca56 (Scheduled Messages shortcut tag), 5cd42f2 (Sed Enhanced needs the gateway grant for the stores import), 2f9c73a (`ui::choose` takes owned `Option<String>` and `Vec`; the settings key is `CheckSeconds`, named after the field, not the key string).
- fa660b0 merges main (porter-1's ports, #10 and #11) into the branch; the conflicts were the member list, README and changelog, kept both sides.
- Pull request #12 was merged into main as cfa0fec.
- Logic tests: the load gate stayed full, so pull request #16 adds a "plugin logic tests" step to the online checks. It compiles every plugin's `logic.rs` with `rustc --test`, since they use only std. Before this, no plugin's tests ran anywhere. On its first run it caught a Tone Indicators bug (a backtick before the tag failed the word-start check), which was fixed in 4e9e281. Run 48675961140: every plugin's tests pass.
