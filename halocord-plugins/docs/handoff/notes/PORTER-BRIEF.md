# Porter brief (wave 1, from vencord-equicord.tsv port-now rows)

Read BRIEF.md in this folder first. Every rule there applies.

## Job

Port each plugin on your list to a Sunbird wasm plugin in `H:\Discord Configuration\repos\HaloCord-Sunbird`, as a faithful port of the Vencord or Equicord original. Port every setting and behaviour the original has. Read the original source from upstream: the Vencord repo `Vendicated/Vencord` and the Equicord repo `Equicord/Equicord`, cloned read-only under `D:\Agent Work\sunbird-swarm\src\` (if it's already cloned, fetch instead), plus TestCord at `H:\Discord Configuration\repos\TestCord`. The inventory row in `vencord-equicord.tsv` says what each one hooks and which SDK calls fit. Read `sdk-surface.md` in this folder when it lands, and read the SDK source in `repos\sunbird` meanwhile.

## Per plugin

- Every setting with a sensible default and a reset. Match the original's defaults.
- Name it `hc-<kebab-name>`, follow the layout and the `cargo hcs` tooling the repo already uses, and add it to the repo's plugin list and README table.
- Host tests for its logic. Capped caches, no polling, nothing blocking the UI thread, errors handled.
- Anything that writes to the account or a server, sends messages, changes status or presence, signs in, or calls an outside service ships switched off. Outside services must be free with no key, or bring-your-own-key with the setting empty.
- If a plugin needs a hook the SDK lacks, port everything else of it. Add the missing hook to the fork request list in `notes\2026-12-11-halocord-sunbird-port-state.md`, and mark the row `needs-fork:<letter>`. Never fake it.
- If it can't be done on Phoenix at all, mark it `impossible:<why>` in one line and move on.
- Discord is on canary 2.0.101368, and Sunbird's core hooks are being fixed for it on fork branches core-101368-a and core-101368-b. Write against the SDK API and prove with host tests. The live load waits for the combined build.

## TestCord sources and what we never port

- TestCord upstream moved to `https://git.testcord.dev/testcord-devs/testcord.git`, branch `dev2`. Local copy: `H:\Discord Configuration\repos\TestCord` (never `git reset` it). HaloCord's own copies of a plugin win over TestCord's where both exist.
- Never port anything that reads, shows or imports an account token, runs the account as a bot (selfbot automation, auto-redeem, code or Nitro sniping), sends spam or mass messages or DMs, mass-kicks, fakes system messages or impersonates people, or tracks, logs or profiles other people (stalker, surveillance, OSINT tools). These break Discord's rules and can get the owner's account banned. Mark them `not-needed:unsafe` with one line on why. Anything borderline ships switched off, and you say so in the result.

## Git

- Your own worktree at `D:\Agent Work\sunbird-swarm\<your-name>`, branch `<your-name>` off HaloCord-Sunbird main.
- Small commits, one plugin per commit. Rebase on main before each merge, merge to main with a real merge commit, and push. Never force-push main. Shared files (the plugin list, README, workspace Cargo.toml) conflict often, so rebase and resolve, and never drop another helper's lines.

## Builds

Through `python "H:\System Configuration\agent-tools\LoadGate\heavy.py" run --reason "hcs <your-name>" -- <cmd>`. Batch several plugins per build. Exit 75 means the gate is busy or the owner is gaming: keep writing code and retry later, never go round it. Shared target dir `D:\Agent Work\halocord-sunbird\target`.

## Result

Write `notes\sunbird-parity\<your-name>.md`: one row per plugin with ported, partial (what's missing) or impossible, the commit, the tests, and whether it ships switched off. Update the plugin's row in `vencord-equicord.tsv` (sunbird_status becomes `hc-ported`). Report in plain owner-facing English, with exact numbers.
