# Lock

`kasetto.lock` is the committed, portable record of what a config resolves to. `kst lock` re-resolves every source and pins it without installing, `kst lock --check` exits non-zero when the lock no longer matches the config, and `kst sync --locked` (alias `--frozen`) installs only what the lock already satisfies and never fetches.

## Sub-Features

- `lock-check-clean` passes when config and lock agree
- `lock-check-drift` fails and names each pending change when the config moved ahead
- `lock-write` pins the new entries without installing them
- `sync-locked-refuse` refuses to install an asset the lock does not hold
- `sync-locked-ok` installs from a lock that satisfies the config
- `lock-repin` an edited local source of any kind is drift for `lock --check`, and `kst lock` repins it so `sync --locked` installs the edit
- `lock-every-kind` `kst lock` pins a new command, subagent, instruction and MCP source, not only skills

## How To Get To It (User POV)

- `kst lock`, `kst lock --check`, `kst lock --upgrade-package <name>...` (`-P`)
- `kst lock --check --json`: `{"check": "ok", ...}`, or `{"check": "drift", "changes": [{"status": "added", "id": ...}]}` with exit `1`
- `kst sync --locked` / `kst sync --frozen`
- `kst add ... --locked` is refused without `--no-sync`: exit `1`, stderr starting ``error: `--locked` on `add` requires `--no-sync` ``. With `--no-sync` there is no follow-up sync, so the flag does nothing
- `kst remove ... --locked` runs a lock-honoring follow-up sync. Not driven by this map: report it as not verified
- Not driven by this map: `lock --locked` and `lock --frozen` (aliases of `--check`), `lock -P`, `lock --json` without `--check`, `lock --config`, `lock --project` / `--global`, `-q`, `--color`

## Driving It With kst-verify

Preconditions:

- Baseline sandbox after `$H run <run> sync -- sync` exited `0`

- **Clean check.** Run `$H run <run> lock-check -- lock --check`. Exit `0`, stdout `Audited 5 items from 1 source ...`
- **Introduce drift.** Run `$H run <run> add-nosync -- add @sandbox/extra --skill extra-verify --no-sync`. Exit `0`
- **Drift detected.** Run `$H snapshot <run> pre-check`, `$H run <run> lock-check-drift -- lock --check`, `$H snapshot <run> post-check`, `$H diff <run> pre-check post-check`. Exit `1`, stderr starts with `error: lock is out of date with the config (1 change pending)` followed by `  + <sandbox>/extra::extra-verify`, diff `identical`. `$H run <run> lock-check-json -- lock --check --json` exits `1` with `"check": "drift"`
- **Locked sync refuses.** Run `$H run <run> sync-locked-drift -- sync --locked`. Exit `1`, report shows `! broken    -` under `<sandbox>/extra` (the leaf names no skill), stderr names `extra-verify` as `not in the lock`. `project/.claude/skills/extra-verify` does not exist
- **Pin.** Run `$H run <run> lock -- lock`. Exit `0`, `Locked 6 items from 2 sources`, `kasetto.lock` now has `extra-verify`, and `project/.claude/skills/extra-verify` still does not exist (lock installs nothing)
- **Check passes.** Run `$H run <run> lock-check-pinned -- lock --check`. Exit `0`
- **Locked sync installs.** Run `$H run <run> sync-locked-pinned -- sync --locked`. Exit `0`, `extra-verify` is reported `updated` and is on disk, and `kasetto.lock` is byte-identical to before the step
- **Drift refused.** Append a line to `<sandbox>/pack/commands/git/tidy.md`, then `$H run <run> sync-locked-drift-local -- sync --locked`. Exit `1`, stderr ``local source `<sandbox>/pack` changed since the lock (command `git:tidy`)``, lock byte-identical, installed `tidy.md` unchanged
- **Repin.** Run `$H run <run> lock-check-edited -- lock --check` (exit `1`), `$H run <run> lock-edited -- lock` (exit `0`), `$H run <run> sync-locked-edited -- sync --locked` (exit `0`), then `$H run <run> lock-check-repinned -- lock --check` (exit `0`). The installed `project/.claude/commands/git/tidy.md` now ends with the appended line
- **Every kind.** With plain shell create `<sandbox>/cmds/commands/ping.md`, `<sandbox>/agt/agents/helper.md` (frontmatter `name: helper`), `<sandbox>/ins/instructions/house-two.md` and `<sandbox>/mcp/mcps/other.json` (`{"mcpServers":{"other":{"command":"true"}}}`). Then `add @sandbox/cmds --command ping --no-sync --locked`, and the same with `--agent helper`, `--instruction house-two`, `--mcp other` for the other three. `lock --check` exits `1`, `lock` exits `0`, `sync --locked` exits `0`, and `ping.md`, `helper.md`, the `house-two` block in `CLAUDE.md` and the `other` server in `.mcp.json` are installed. A following plain `sync` reports every item `unchanged`

## Gotchas

- Under `--locked` a local-path source is read and hashed on every run, even when installed, so any edit after `kst lock` fails the source. An edit to an asset inside an existing local folder fails as `locked_error` (`changed since the lock`). A missing local folder fails as `source_error` (`local source not found: <path>`), not `locked_error`: only `sync --locked --json` shows the `status`, and the human report shows `broken` for both. Restore the folder afterwards, because `doctor` reports the failed sync (see `inspect.md`). Since #88; older checkouts refuse every uninstalled local source with `lock requires a fetch`
- `kst lock` rebuilds every kind from the sources. Before 2026-12-04 it re-hashed skills only: `lock --check` exited `0` after a command edit and `sync --locked` kept refusing after `kst lock`. Either symptom again is a regression
- A local plugin Kasetto installed in Codex (global scope) is still refused by `sync --locked` after `kst lock` until a plain `sync` reinstalls it, because `lock` cannot run `codex plugin add`. Not drivable here (no `codex` on the sandbox `PATH`)
- `kst lock -P <name>` only matches names already in the lock
- `run` returns kst's exit code, so a caller shell with `set -e` stops at the expected exit-`1` steps
- `lock --check` writes nothing even on failure. Prove that with the snapshot diff, not by trusting `--check`
- `--locked` with `--update-local` or `--update` is rejected up front: exit `1`, stderr starting ``error: `--locked`/`--frozen` and `--update-local` are contradictory`` (or `and --update`)
- The quoted error strings in this file are prefixes: kst appends a hint on the same line. Assert with a substring match, not equality
