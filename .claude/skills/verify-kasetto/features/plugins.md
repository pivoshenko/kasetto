# Plugins

The `plugins:` section enables Claude Code marketplace plugins without installing any files: Kasetto declares the marketplace under `extraKnownMarketplaces` and sets `enabledPlugins["<plugin>@<marketplace>"]` in the agent's settings file, and the tool installs at its next session start. For Codex and Grok it shells out to the `codex plugin` and `grok plugin` CLIs instead.

## Sub-Features

- `plugins-enable` writes the marketplace and the enabled key into `.claude/settings.json`
- `plugins-lock` records the plugin and the marketplace Kasetto declared
- `plugins-doctor-drift` `kst doctor` warns when a key Kasetto owns is no longer enabled, and stays `healthy`
- `plugins-prune` removing the source removes both keys
- `plugins-respect-hand-off` refuses to flip an enabled key the user set to `false` before Kasetto wrote it
- `plugins-codex` installs into Codex through its CLI (global scope only). Without `codex` on `PATH` it warns, skips Codex, and still writes the Claude Code key
- `plugins-grok` installs into Grok through its CLI (global scope only). A project-scope sync warns that Grok needs global scope. Without `grok` on `PATH` the Grok leg is reported broken and the sync exits `1`, while the Claude Code key is still written

## How To Get To It (User POV)

- A `plugins:` entry in `kasetto.yaml`, then `kst sync`
- `kst add <source> --plugin <name>`
- `kst remove <source>` to disable
- `kst clean` disables them too (see `clean.md`), and `kst list --type plugins` lists them
- `kst doctor` and `kst doctor --json` (`plugin_drift`) report an owned key turned off by hand
- Not driven by this map, report as not verified: `remove <source> --plugin <name>`, `--plugin "*"`, `sync --locked` / `--update <plugin>` with plugins, global scope (`~/.claude/settings.json`) beyond the Codex and Grok missing-CLI steps, a real Grok install, and the GitHub Copilot target (`.github/copilot/settings.json`, which shares the Claude Code writer)

## Driving It With kst-verify

Preconditions:

- Baseline sandbox after `$H run <run> sync -- sync` exited `0`

- **Enable.** Run `$H snapshot <run> pre-plugin`, `$H run <run> add-plugin -- add @sandbox/market --plugin greeter`, `$H snapshot <run> post-plugin`. Exit `0`, report `+ added     plugin:greeter@verify-market`
- **Settings written.** `project/.claude/settings.json` has `"enabledPlugins": {"greeter@verify-market": true}` and `extraKnownMarketplaces.verify-market.source` equal to `{"source": "directory", "path": "<sandbox>/market"}`. No plugin files were copied anywhere: `$H diff <run> pre-plugin post-plugin` exits `1`, adds only `project/.claude/settings.json`, and changes the hashes of `project/kasetto.lock` and `project/kasetto.yaml`
- **Locked.** `project/kasetto.lock` holds `plugin::<sandbox>/market::greeter` (`kind: plugin`, `name: greeter@verify-market`, `destination: .claude/settings.json`) and `plugin-marketplace::<sandbox>/market` (`kind: plugin-marketplace`, `name: verify-market`)
- **Listed.** Run `$H run <run> list-plugins -- list --json --type plugins`. Exit `0`, one entry named `greeter@verify-market` with `"scope": "project"`
- **Doctor sees drift.** Set `enabledPlugins["greeter@verify-market"]` to `false` in `project/.claude/settings.json`, then `$H run <run> doctor-drift -- doctor --json`. Exit `0`, `"plugin_drift"` holds one entry with `"plugin": "greeter@verify-market"` and `"path"` ending in `project/.claude/settings.json`, and `"warnings"` includes ``plugin `greeter@verify-market` is no longer enabled in <path>; `kst sync` restores it``. The human `doctor` still says `healthy`
- **Owned key reset.** With the key still `false`, run `$H run <run> resync-flip -- sync`. Exit `0`, the key is `true` again
- **Prune.** Run `$H run <run> remove-plugin -- remove @sandbox/market`. Exit `0`, `settings.json` is `{}` and the lock has neither `greeter` entry
- **Hand-off key respected.** Write `{"enabledPlugins":{"greeter@verify-market":false}}` to `project/.claude/settings.json`, then `$H run <run> add-plugin-hand -- add @sandbox/market --plugin greeter`. Exit `1`, report `! broken    plugin:greeter@verify-market`, stderr `is turned off by hand in .claude/settings.json; Kasetto does not override it`. `settings.json` is byte-identical and `kasetto.lock` has no `greeter`. `remove @sandbox/market` afterwards also leaves it untouched. Run this step after Prune: while the source is still listed, `add` exits `1` for the duplicate instead
- **Codex missing.** `mkdir -p <sandbox>/home/.config/kasetto` and write a `kasetto.yaml` there with `agent: [claude-code, codex]` and a `plugins:` entry for `<sandbox>/market` naming `greeter`, then `$H run <run> codex-missing --cwd home -- sync --global`. Exit `0`, stderr `codex not found on PATH`, and `home/.claude/settings.json` enables `greeter@verify-market`
- **Grok project scope.** Write `{}` to `project/.claude/settings.json` (clearing the hand-set key), add a `  - grok` line under `  - claude-code` in `project/kasetto.yaml`, then `$H run <run> grok-project -- add @sandbox/market --plugin greeter`. Exit `0`, stderr `warning: Grok plugin installs require global scope`, and `project/.claude/settings.json` enables `greeter@verify-market`
- **Grok missing.** Rewrite `home/.config/kasetto/kasetto.yaml` with `agent: [claude-code, grok]` and the same `plugins:` entry, then `$H run <run> grok-missing --cwd home -- sync --global`. Exit `1`, report `! broken    plugin:greeter@verify-market (Grok)`, stderr `cannot run Grok CLI`, and `home/.claude/settings.json` still enables `greeter@verify-market`

## Gotchas

- A key the current lock records as Kasetto's is Kasetto's: flipping it to `false` by hand and re-running `sync` sets it back to `true`. A key with no lock entry behind it is the user's and is never flipped, whether it predates Kasetto or was set after Kasetto pruned its own entry
- A locked local marketplace is not re-read by a plain `sync`: an edit under `<sandbox>/market/` lands only with `--update` or `--update-local`
- The marketplace name comes from `.claude-plugin/marketplace.json` (`verify-market`), never from the source path
- Kasetto only edits settings. Whether Claude Code actually installs the plugin is out of reach of this harness: report it as not verified
- A real Codex install, prune or uninstall (`codex plugin add` / `remove`) is not drivable here: the `codex` CLI is deliberately absent from the sandbox `PATH`. Only the missing-`codex` warning path is covered
- A missing `grok` is `broken` with exit `1`, unlike a missing `codex`, which is only a warning. The code makes it `broken` on purpose, so the failure does not hold back pruning the other agents' plugins, but no user doc promises it: if Grok moves to a warning, update the Grok missing step
- Grok keeps its ownership records in `grok-plugins.json` beside the global lock, guarded by `grok-plugins.lock`. Only `grok-plugins.lock` appears under `home/.local/share/kasetto/` when the CLI is missing. `grok-plugins.json` is written only after a successful Grok install, so it is absent after the Grok missing step. The harness's `XDG_DATA_HOME` keeps both in the sandbox
- A remote marketplace source must never get a commit SHA as its `ref`. That rule is only observable with a remote source, so it is not covered offline
