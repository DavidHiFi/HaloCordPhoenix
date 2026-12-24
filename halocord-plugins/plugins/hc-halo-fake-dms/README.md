# Fake DMs (hc-halo-fake-dms)

HaloCord's Fake DMs on HaloCord: messages that exist only on your screen, added to any chat
as if someone sent them. Nothing is ever sent to Discord.

## Use it

- `/fakedm text:<what it says>` in a DM adds a message from the other person, sent now.
- `from:` picks who it says it is from (needed outside a DM). `when:` sets when it says it was
  sent: `now`, `5m ago`, `2 hours ago`, `+10m`, `14:30` (today), `2026-11-20` or
  `2026-11-20 14:30`.
- A fake message's menu has **Remove fake message** and **Remove all fake messages here**. Deleting
  your own fake message removes it the same way.

## How it works

- The message goes into Phoenix's own message handler as an incoming `MESSAGE_CREATE`
  (`rewrite.enqueue`), so Phoenix draws it like any other. Its id holds the chosen time, with low
  bits Discord never hands out.
- Fake messages are kept in the plugin's storage (at most 500) and put back into each page of
  history Phoenix reads (`GET /channels/{id}/messages`), in time order, so they survive switching
  chats and restarts.
- Nothing about a fake reaches Discord: requests that name a fake message (reactions, edits,
  deletes, read marks, pins, threads) and replies to one are dropped before they leave.
- A small "Local: only on your screen" line sits under each fake message (a setting).
- Each fake is marked local with `rewrite.mark-local`, so HaloCord drops Discord's own requests
  naming it even while the plugin is off. A fake whose mark is refused at start stays saved but
  hidden: its row is deleted again whenever its chat's history loads, and it is never put back.
- A removed fake's id is kept (up to 4096, saved before the shorter list) and never given to a new
  fake, since a removed row can linger on screen or in Discord's cache.
- History pages get only the fakes of the account that asked for them. A page asked for by two
  signed-in accounts at once gets none, since its answers can't be told apart.

## Settings

| Setting | Default | What it does |
|---|---|---|
| Mark fake messages | on | The line under each fake message. |
| Mark text | Local: only on your screen | What that line says. |

## Not covered

- Search results and the pins list don't show fake messages.
- A fake message with links asks for the Web requests grant only so HaloCord lets its links through.
- Phoenix keeps the fake in its own message cache, so switching the plugin off leaves fakes on
  screen. Use **Remove all fake messages here** first.
- Every fake is marked local (`rewrite.mark-local`): HaloCord itself drops any request other than
  a read that names one (a reply, reaction, edit, delete or read mark), busy or off, until Discord
  quits, also after the fake is removed (its removal is only queued). The plugin still sees a
  Delete of a fake, so it forgets it. The plugin's own request guard stays as a second layer. The
  fake's text is never in any request.
- Each fake belongs to the account that made it. With two accounts signed in to the same chat,
  the first showing (HaloCord feeds every signed-in account's store) reaches both; history and the
  guard only ever add or protect it for its own account.
- At most 500 fake messages; `/fakedm` says so instead of dropping an old one.

## Needs

A HaloCord with `rewrite.mark-local` (DavidHiFi/sunbird pull request "runtime: add drawn-message,
save-download and local message marks"). Older HaloCord builds refuse to load it ("unknown
import"). Desktop only.
