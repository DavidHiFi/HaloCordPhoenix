# Handoff: where the plugin port stands

Start here. Everything below is on GitHub, nothing lives only on DavidHiFi's PC.

## What this repository is now

This repository holds the plugins that come with HaloCord. The client is [HaloCordPhoenix](https://github.com/DavidHiFi/HaloCordPhoenix), and its Setup installs every plugin, so users never add a repository. The `Catalog` workflow republishes the index on the `catalog` branch on every push to `main`, and HaloCord updates its plugins from there.

The rest of this page is the record of the port as it stood in December 2026, when the plugins ran on Sunbird.

DavidHiFi is the main author. [VISION.md](../../VISION.md) is the short version, [CONTRIBUTING.md](../../CONTRIBUTING.md) is how to build and prove a plugin, and [AGENTS.md](../../AGENTS.md) is the same for coding agents.

## The goal

Every HaloCord, TestCord, Equicord and Vencord plugin DavidHiFi used should work in Sunbird (Discord's native Phoenix client), none missing, with enhanced versions where Sunbird's own plugin does less.
On top of that: the Stereo Loader plugin, the Stream Deck functions, a native title bar with glass and the Catppuccin Mocha icon, and no white-out or see-through glitches.

## Where it stands

Updated 13 December 2026.
- `main` has 371 plugin folders (362 Rust plugins, 9 script plugins), all building and passing the checks.
- The plugins still missing are in [still-missing.tsv](still-missing.tsv). The triage in [triage-2026-12-10.md](triage-2026-12-10.md) sorts each row into buildable now, partly buildable, or needs a new fork hook (and names the hook).
- [queue-x.tsv](queue-x.tsv) and [queue-y.tsv](queue-y.tsv) are the next two work queues, split so two people or agents can work side by side without touching the same files.
- The plugins build against one commit of this repository's plugin SDK, pinned in `plugins/Cargo.toml` and `crates/hcs/src/main.rs`. A new hook lands in the app first, then the pin moves in its own pull request.

## Before you start: claims and duplicates

The port moves fast and several people or agents work at once.

1. Read [still-missing.tsv](still-missing.tsv) and the open pull requests. If a plugin has a row and a PR, it is taken.
2. In the repo, a branch or draft PR named after the plugin is a claim. Do not push to someone else's branch.
3. On DavidHiFi's machine the shared board is `coop` (the `agent-coop` skill): join it, and claim the files or plugin names before editing.
4. Check Sunbird's own catalog before porting: if Sunbird already ships it, we only port it when ours does more.

When you claim one, say so in your PR description and keep it to one plugin (or one hook group) per PR.

## One repo
- Everything is in [DavidHiFi/HaloCordPhoenix](https://github.com/DavidHiFi/HaloCordPhoenix). This folder, `halocord-plugins/`, has the plugins, themes and the Stream Deck plugin. The app and the hooks plugins need are at the top level. Real Sunbird bugs go upstream to `sunbird-tools/sunbird`.

## How to carry on

1. Pick a row in [still-missing.tsv](still-missing.tsv), [queue-x.tsv](queue-x.tsv) or [queue-y.tsv](queue-y.tsv), or an open issue. The triage says which app hook it needs.
2. If it needs a hook, build the hook in the app first, on its own branch, in its own PR.
3. Port the plugin here as `plugins/hc-<name>`. Copy the shape of a finished plugin that uses a similar hook.
4. Give it a plain one-line blurb (what it does for the user, no code words). `cargo hcs readme` rebuilds the README list.
5. Prove it (see below), take its row out of `still-missing.tsv`, and open a PR. Merge it yourself once it is green.

## How to prove a plugin works

A clean build proves nothing about the plugin. Before a port row is closed:

1. `cargo test`, `cargo clippy --all-targets` and `cargo hcs build` pass, and so do the plugin's own `logic.rs` tests.
2. `cargo hcs install hc-<name>` loads it in a real Sunbird, and it turns on under **User Settings > Sunbird Settings > Plugins**.
3. Use every menu row, command, decoration and setting once, and change each setting at least once.
4. Sunbird's Runtime Console and Phoenix's log show no errors from it.
5. Say in the PR what you used and what you saw. Only then take the row out of `still-missing.tsv`.

Never send account-changing requests to test something. Test on a test server, and anything that acts on the account ships switched off.

## Rules for this repo

- Merge with a real merge commit: `gh pr merge <n> --merge --match-head-commit <sha>`.
- Never use `--auto`. There are no required checks, so it merges red PRs straight away.
- The checks are "Test and lint" (tests, `cargo clippy` with warnings as errors, `cargo hcs readme --check`) and "Build plugins" (every plugin builds, and `cargo hcs index` succeeds). Both must be green before a merge.
- Never create a release, tag or `external.json`: the repository index on `catalog` is the delivery.
- When a port is a friend's own work, commit it with them as the author so they show in GitHub's contributors list:
  - Kurtzon: `Kurtzon <106899549+kurtzonaudio@users.noreply.github.com>`
  - SickoHours: `SickoHours <140125502+SickoHours@users.noreply.github.com>`
  - Zak: `Zak <215701473+ZakJavaScript@users.noreply.github.com>`
- Merge SickoHours' PRs when they are green. Talk to him first if one breaks something.
- Never rewrite commits already on `main`.
- Fake Voice, Long Message to File, Navidrome RPC and Last.fm start switched off on purpose. Keep it that way.
- Never commit secrets. Plugin settings that hold a token use the `secret` setting type.

## Reading list

The briefs the agents worked from are in [notes/](notes/). The most useful ones:

- [WAVE4-BRIEF.md](notes/WAVE4-BRIEF.md) and [PORTER-BRIEF.md](notes/PORTER-BRIEF.md): how a port is done, step by step.
- [sdk-surface.md](notes/sdk-surface.md): what a Sunbird plugin can and cannot do.
- [hooks-a.md](notes/hooks-a.md), [hooks-b.md](notes/hooks-b.md), [voice-hooks.md](notes/voice-hooks.md): which fork hooks exist and which plugins each one unlocks.
- [vencord-equicord.tsv](notes/vencord-equicord.tsv) and [testcord-halocord-own.tsv](notes/testcord-halocord-own.tsv): the full parity sheets, one row per plugin.
- [sunbird-builtin.tsv](notes/sunbird-builtin.tsv): plugins Sunbird already does itself, so they are not ported again.

File paths in the notes (like `H:\` or `D:\Agent Work`) are DavidHiFi's PC. Read them as "the local checkout".
