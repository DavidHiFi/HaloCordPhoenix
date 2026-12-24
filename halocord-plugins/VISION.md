# What this repository is

These are the plugins that come with [HaloCord](https://github.com/DavidHiFi/HaloCordPhoenix), the patcher that opens Discord Phoenix on any Discord account.

- HaloCord Setup carries every plugin here, so a new install has them all from the first start.
- HaloCord follows the `catalog` branch. A new plugin or an update arrives on its own and is used after a restart.
- Nobody adds a repository or a link by hand.
- DavidHiFi is the main author, with ports and fixes from SickoHours, Zak, Kurtzon, sirseags-dev and other contributors.

## Where things live

| What | Where |
|---|---|
| Plugin source | `plugins/hc-<name>/`, one folder each |
| The built plugins HaloCord follows | The `catalog` branch: `index.json` beside every plugin |
| The app and its Setup | [HaloCordPhoenix](https://github.com/DavidHiFi/HaloCordPhoenix) |
| Port state and what is left | `docs/handoff/README.md` and `docs/handoff/still-missing.tsv` |
| What can and cannot port | `docs/port-plan.md` |
| How to build, test and contribute | `CONTRIBUTING.md` for people, `AGENTS.md` for agents |

## How it is kept healthy

Every push to `main` that changes a plugin rebuilds them all and republishes the `catalog` branch. A weekly job rebuilds against the newest plugin SDK and opens an issue when a plugin stops building or the index falls behind. Nothing is released by hand.

## Rules that do not change

- Plugins that act on the account ship switched off and ask before acting.
- Nothing that tracks people, runs the account like a bot, spams, impersonates or handles tokens is ported.
- Every plugin is proved in a real HaloCord before its port row is closed.
