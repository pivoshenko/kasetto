# Inspect

`kst list` prints the installed assets recorded in the lock, grouped by kind and source. `kst doctor` reports the version, scope, lock path, install paths, last sync, an inventory, and health checks. Both are read-only.

## Sub-Features

- `list-all` lists every kind that has entries, with counts. A kind with none is left out, not shown as `0`
- `list-type` limits to one kind with `--type`
- `list-json` prints the same data as JSON
- `doctor-healthy` reports a healthy project after sync
- `doctor-json` prints diagnostics as JSON
- `doctor-unhealthy` exits `1` and names a locked skill missing on disk
- `read-only` neither command changes any file

## How To Get To It (User POV)

- `kst list`, `kst list --type skills|mcps|commands|instructions|agents|plugins|all`, `kst list --json`
- `kst doctor`, `kst doctor --json`
- `--project` / `--global` on either command. `list --global` reads one lock and reports `"merged_scopes": false`
- Not driven by this map: `-q`, `--color`

## Driving It With kst-verify

Preconditions:

- Baseline sandbox after `$H run <run> sync -- sync` exited `0`

- **Snapshot.** Run `$H snapshot <run> pre-inspect`
- **List all.** Run `$H run <run> list -- list`. Exit `0`, sections `SKILLS 1 installed`, `MCP SERVERS 1 installed`, `COMMANDS 1 installed`, `INSTRUCTIONS 1 installed`, `AGENTS 1 installed`, naming `hello-verify`, `echo`, `git:tidy`, `house-rules`, `reviewer`
- **List one kind as JSON.** Run `$H run <run> list-json -- list --json --type skills`. Exit `0`, the `skills` array holds one entry for `hello-verify` and every other kind's array is empty
- **Doctor.** Run `$H run <run> doctor -- doctor`. Exit `0`, the header line ends in `healthy`, `Scope        project`, `Lock file` under `<sandbox>/project`. The JSON form below is the reliable check that no check failed
- **Doctor JSON.** Run `$H run <run> doctor-json -- doctor --json`. Exit `0`, `"scope": "project"`, `"lock_file"` ending in `project/kasetto.lock`, `"failures": []`, `"missing_skills": []`, and every `command_dirs[].writable` and `agent_dirs[].writable` is `true`. The directory checks are not part of `failures`, so assert them separately
- **List one kind.** Run `$H run <run> list-mcps -- list --type mcps`. Exit `0`, names `echo`, prints no `SKILLS` section
- **Read-only.** Run `$H snapshot <run> post-inspect` and `$H diff <run> pre-inspect post-inspect`. Diff `identical`
- **Unhealthy.** Delete `<sandbox>/project/.claude/skills/hello-verify`, then `$H run <run> doctor-missing -- doctor --json`. Exit `1`, `"missing_skills": ["hello-verify"]`

## Gotchas

- When `kasetto.yaml` fails to parse, a plain `doctor` exits `1` with `error: failed to parse config` (since #88). An exit `0` with `"scope": "global"` on a broken project config is a regression. An explicit `--project` or `--global` skips reading the config for the scope, so `doctor --project` on the same broken config exits `0` with `"scope": "project"`. `list` does not read the config, so it still exits `0` there
- `list` run from the project directory merges both scopes (`"merged_scopes": true`). A global install shows up in a project listing
- `doctor` exits `1` with `issues` and a `failures` entry (`name`, `source`, `reason`) when the last sync recorded a failure, for example a source folder that went missing, even though nothing is missing on disk. A `doctor` run after any failed drive reads that state, so run a clean `sync` first or the `Doctor` and `Doctor JSON` steps fail for the wrong reason.
- `doctor` reports `Updates      not yet checked` (`"update_check": {"status": "unknown", ...}`) because it only reads the update cache, never the network, and the sandbox home has none. The harness's `KASETTO_NO_UPDATE_CHECK=1` keeps it that way. That is expected, not a failure
