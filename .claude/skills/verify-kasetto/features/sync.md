# Sync

`kst sync` reads `kasetto.yaml`, materializes each source, installs skills, commands, subagents, instructions and MCP servers into each configured agent's native location, and records exactly what it installed in `kasetto.lock`. A second sync with nothing changed is a no-op.

## Sub-Features

- `sync-install` installs all five kinds and writes the lock
- `sync-idempotent` reports every item unchanged on a second run and leaves every file's content unchanged
- `sync-update-local` picks up an edit in a local-path source only with `--update-local` or `--update [NAME...]`
- `sync-self-repair` reinstalls an installed asset that went missing on disk, reported `updated`
- `sync-dry-run` previews and writes nothing
- `sync-json` prints the report as JSON
- `sync-global` installs into the home directory from the global config

## How To Get To It (User POV)

- `kst sync` in a directory holding `kasetto.yaml` (project scope from `scope: project`)
- `kst sync --config <path-or-url>` for a config elsewhere
- `kst sync` with no `./kasetto.yaml`, where a `source:` key in `$XDG_CONFIG_HOME/kasetto/config.yaml` names the config to use. Drive it by copying the baseline config to `<sandbox>/alt/kasetto.yaml`, writing `source: <sandbox>/alt/kasetto.yaml` into `home/.config/kasetto/config.yaml`, and running `sync` with `--cwd home`: it installs into `alt/`, the directory of the named config
- `kst sync --global` with the config at `$XDG_CONFIG_HOME/kasetto/kasetto.yaml`. `--global` only sets the scope: config discovery still prefers `./kasetto.yaml`, so `sync --global` run from `project/` installs the project config's assets into `home/`
- `kst sync --update [NAME...]` (`-u`) re-resolves sources, local ones included
- `kst add <source>` without `--no-sync` and `kst remove <source>` without `--no-sync`, which end in the same sync (see `add-remove.md`)
- Not driven by this map, report as not verified: `-q`, `-v`, `-vv`, `--allow-missing-secrets` with `${kst_...}` placeholders, `$KASETTO_CONFIG` (the helper's `env -i` drops it), `--project`, `--color`, and `--audit` / `--no-audit` / `--fail-on-unverified` (network)
- `kst sync --locked` / `--frozen` is driven in `lock.md`
- A remote `source:` URL instead of a local path. Not drivable offline with this harness: report it as not verified

## Driving It With kst-verify

Preconditions:

- Baseline sandbox, nothing synced, `doctor` all `ok`

- **Dry run first.** Run `$H snapshot <run> pre-dry`, `$H run <run> sync-dry -- sync --dry-run`, `$H snapshot <run> post-dry`, `$H diff <run> pre-dry post-dry`. Exit `0`, the report lists five items as would-be additions, and the diff says `identical` (no lock, no `.claude/`)
- **Install.** Run `$H run <run> sync -- sync` then `$H snapshot <run> synced`. Exit `0`. The tree holds `project/.claude/skills/hello-verify/SKILL.md`, `project/.claude/commands/git/tidy.md`, `project/.claude/agents/reviewer.md`, `project/.mcp.json`, `project/CLAUDE.md`, `project/kasetto.lock`
- **Side effects.** `project/.mcp.json` has `mcpServers.echo` with `"command": "echo"`. `project/CLAUDE.md` holds the fixture text between `<!-- kasetto:instruction:house-rules-... START -->` and `... END -->` markers. `project/kasetto.lock` has `version: 4` (`LOCK_VERSION`), a `skills` entry for `hello-verify` with `destination: .claude/skills/hello-verify` and `source_revision: local`, and `assets` entries for `agent`, `command`, `instructions`, `mcp`
- **Idempotent.** Run `$H run <run> resync -- sync`, `$H snapshot <run> resynced`, `$H diff <run> synced resynced`. Exit `0`, report `0 updated  0 added  0 removed  5 unchanged`, diff `identical`
- **Local edit ignored.** Append a line to `<sandbox>/pack/skills/hello-verify/SKILL.md`, then `$H run <run> sync-after-edit -- sync`. Exit `0`, `hello-verify` still `unchanged`, the installed `SKILL.md` lacks the new line
- **Local edit picked up.** Run `$H run <run> sync-update-local -- sync --update-local`. Exit `0`, `1 updated`, the installed `SKILL.md` now ends with the new line and its lock `hash` changed
- **Update by name.** Append another line to the same pack file, then `$H run <run> sync-update-name -- sync --update hello-verify`. Exit `0`, the installed `SKILL.md` ends with that line
- **JSON.** Run `$H run <run> sync-json -- sync --json`. Exit `0`, stdout parses as JSON holding at least the keys `actions`, `summary`, `dry_run` (`false`), and `summary` is the object `{"installed": 0, "updated": 0, "removed": 0, "unchanged": 5, "broken": 0, "failed": 0}`. `run_id`, `config`, `destination` and `audit` are there too
- **Self-repair.** Delete `<sandbox>/project/.claude/skills/hello-verify`, then `$H run <run> self-repair -- sync`. Exit `0`, `1 updated`, the skill is back on disk
- **Global scope.** `mkdir -p <sandbox>/home/.config/kasetto` (`launch` does not create it), copy the baseline config there as `kasetto.yaml` (with `--global` its `scope:` line does not matter), then `$H snapshot <run> pre-global` and `$H run <run> sync-global --cwd home -- sync --global`. Exit `0`, `5 added`. The skill, command and subagent land under `home/.claude/`, the MCP server in `home/.claude.json` (not `.mcp.json`), the instruction in `home/.claude/CLAUDE.md`, the lock at `home/.local/share/kasetto/kasetto.lock`. Then `$H snapshot <run> post-global` and `$H diff <run> pre-global post-global`: the diff exits `1` because `home/` changed, and it holds no `project/` line

## Gotchas

- A local-path source is not re-read on a plain `sync` while every destination still holds the locked copy: an edit is reported `unchanged` until `--update-local` or `--update`. This is by design, not a failed sync
- Self-repair re-reads the local source rather than restoring the locked copy, so an edit still pending under `<sandbox>/pack/` ships with the repair. Run Self-repair after the update steps have picked up every pack edit, or expect the edit in the repaired file
- The snapshot records content hashes, so an `identical` diff proves content unchanged, not that no file was rewritten. Every non-dry sync rewrites `kasetto.lock` with the same bytes
- When a sync re-reads a source (`--update-local`, `--update`, or a changed source), an installed command, subagent or instruction whose content differs from the rendered source is reinstalled, so a hand edit to it is reverted, as with skills. A plain `sync` that does not re-read the source keeps the hand edit. Before 2026-12-04 these kinds were judged by hash and file existence only
- The MCP item is reported and locked under the pack file name `echo.json`, while the server key in `.mcp.json` is `echo`. Assert each in its own place
- An instruction for `claude-code` goes into the aggregate `CLAUDE.md` as a managed block, not a file of its own. Text outside the markers must survive a re-sync
- The line under the block's START marker records `source-sha256:<hash>`, the instruction's hash in the lock. A plain `sync` rewrites the block when the lock's hash differs from it, so editing the lock's hash for the instruction is enough to drive an update without touching the source, and a block the lock no longer owns (its id hashes `source::name`) is reported `removed` and stripped when its name is one the lock owns. A block under any other name, or a marker not alone on its own line (fenced, indented or inline code), is left alone. Before 2026-12-18 neither was checked
- The lock is portable: `destination` values are relative to the scope root. An absolute `destination` is a bug. Lock keys and `source:` values hold the absolute fixture path by design, because the baseline config names sources by absolute path, so grep the `destination:` fields only
- A config that fails to parse makes `sync` exit `1` with `error: failed to parse config ...`. Hand-edit YAML with care: a list item appended under the wrong key produces `missing field` for an unrelated section
- `home/.cache/kasetto/runtime/*.json` changes on every run. Snapshots list it as `(runtime)` so it does not break `diff`
