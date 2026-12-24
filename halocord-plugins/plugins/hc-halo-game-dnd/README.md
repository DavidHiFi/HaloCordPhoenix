# Do Not Disturb While Gaming (hc-halo-game-dnd)

Vencord's AutoDNDWhilePlaying idea: when Discord shows you playing a game, your status goes to Do
Not Disturb, and when the game ends it goes back to what you had. It changes your account's status,
so it ships off.

## How it works

- The game: a "Playing" activity (type 0) in your own sessions from `SESSIONS_REPLACE` (and READY),
  on any of your devices by default, or only this computer's session. Listening, Watching and
  custom statuses don't count, nor games named in "Ignore these games".
- A game has to run 15 seconds before anything changes, and no game for 30 seconds before your
  status goes back, so launchers and game restarts don't flip it.
- Your status is read and set like Off The Radar does: `GET` and `PATCH /users/@me/settings`
  (`status`). What it replaced is saved before the change, so a crash or restart mid-game still
  puts it back afterwards.
- It never overrides you: already Do Not Disturb, it does nothing; Invisible stays Invisible
  (unless "Also when you're Invisible" is on); a status you pick while the game is starting wins
  for that game; if you change your status while playing (seen in `SESSIONS_REPLACE` once Discord
  has reported its Do Not Disturb), it leaves your choice when the game ends; and it puts the old
  status back only if Discord still says Do Not Disturb then.
- Accounts: it acts only for the account the game was seen on; switching accounts starts over, and
  games reported in the 5 seconds after a switch don't count (they may be the other account's). A
  switch in the second a change is sent can still land it on the other account (the same window
  Off The Radar has): it says so in a note and keeps what to put back, checking again later.
- Turning "Only log what it would do" on while it holds a real Do Not Disturb still puts your
  status back when that game ends.
- A hold from before Discord's last start, older than a day, with no game running is forgotten
  without changing anything (Discord was closed for a long time); one set while Discord ran is
  always put back, however long the game ran.
- What it set aside is saved in the plugin's storage before the change. HaloCord writes storage to
  disk shortly after; if it reports a disk error the plugin changes nothing. If the disk fills
  after that and Discord restarts mid-game, the plugin can't know what to put back and your status
  stays Do Not Disturb until you change it.
- "Only log what it would do" changes nothing and writes each change it would make to the console.

## Settings

| Setting | Default | What it does |
|---|---|---|
| Wait before Do Not Disturb (seconds) | 15 | How long a game runs before it counts. |
| Wait after the game (seconds) | 30 | How long without a game before your status goes back (at least 5). |
| Games on your other devices count | on | Off: only games Discord sees on this computer. |
| Also when you're Invisible | off | Off: Invisible stays Invisible. |
| Ignore these games | (empty) | Comma separated names; for example Custom RPC's game if you turn that on. |
| Say when it changes | on | A short note on each change. |
| Only log what it would do | off | Changes nothing. |

## Tests

`rustc --edition 2024 --test plugins/hc-halo-game-dnd/src/logic.rs --crate-name hc_halo_game_dnd --out-dir target/logic && target/logic/hc_halo_game_dnd`

## HaloCord builds and what is proven

Works on stock HaloCord. Loads on
Sunbird 0.8.1 with Discord Phoenix 2.0.100825 on Linux with no plugin errors; ships off. Not yet
tried with a real game.
