# Wave 4 brief: the last missing plugins

Read `BRIEF.md` and `PORTER-BRIEF.md` in this folder first. Every rule there applies, with the changes below.

## Goal

Every plugin the owner uses must be in HaloCord-Sunbird. Your list is a TSV in `D:\Agent Work\sunbird-swarm\` (name, why it is blocked, what it does). Each row is blocked on a hook Sunbird's SDK lacks. Your job is to add that hook to the fork, then port the plugin on top of it. Never stop at "needs a fork call": building the fork call is the job.

## The two projects

- The fork: `DavidHiFi/sunbird`, local copy `H:\Discord Configuration\repos\sunbird`. Read `hooks-a.md` and `hooks-b.md` in this folder: they show how earlier hooks were added (SDK call, runtime side, the Discord-side patch for canary 2.0.101368) and which letters are already merged. Reuse a merged hook before adding a new one. Another helper owns letters A, C, E, F, G, I, J, L, M, R, S and B; don't build those.
- The plugins: `DavidHiFi/HaloCord-Sunbird`.
- Work in your own worktrees under `D:\Agent Work\sunbird-swarm\<your-name>-fork` and `<your-name>-plugins`, branches off each project's main. Never touch the main checkouts' uncommitted changes.

## Saving and merging

- Group a few hooks per fork PR and a few plugins per plugin PR. Open each PR with `gh pr create --body-file`, body ending with the Claude Code line. Do not merge: the lead thread merges when checks pass. Never `gh pr merge --auto`.
- Commits authored by DavidHiFi (the repo's git identity) with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`. A plugin that ports a friend's own work is authored by that friend instead (see BRIEF.md credits): SickoHours `SickoHours <140125502+SickoHours@users.noreply.github.com>`, Kurtzon `Kurtzon <106899549+kurtzonaudio@users.noreply.github.com>`, Zak `Zak <215701473+ZakJavaScript@users.noreply.github.com>`, with a `Co-authored-by: DavidHiFi <106938608+DavidHiFi@users.noreply.github.com>` line.
- Every plugin's blurb is one short plain sentence a non-coder gets, about 15 words, no code words, ending `Off at first.` when it starts switched off. See CONTRIBUTING.md.
- CI runs clippy with warnings as errors on the plugins. No rustfmt run on whole files.

## The owner is gaming right now

- No Discord restart, no window, no browser, no clicks or keys. Never open developer tools.
- Every build goes through the load gate at below-normal priority: `MSYS_NO_PATHCONV=1 python "H:/System Configuration/agent-tools/LoadGate/heavy.py" run --reason "wave4 <your-name>" --wait 3600 --priority below -- <cmd>`. Exit 75: keep writing code and retry later. Let GitHub's checks do lint where you can.
- Live proof in Discord waits for the lead thread's one restart when he is free. Prove with host tests meanwhile.

## Safety

- Never port token readers, selfbot automation, spam, mass DMs, impersonation, or tracking of other people. Mark them `not-needed:unsafe` with one line on why.
- Local-only fakes that only change what the owner sees on his own screen are fine and ship off. Anything that changes what other people see about the owner ships off and says so.

## Result

Update each row's `sunbird_status` in `vencord-equicord.tsv` or `testcord-halocord-own.tsv`. Write `notes\sunbird-parity\<your-name>.md` with one row per plugin: ported, partial (what is missing), or impossible (why), plus the PR links. Report in plain owner-facing English with exact numbers. Last line: the PR URLs and their heads.
