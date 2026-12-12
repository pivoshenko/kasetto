# Kasetto Verification Map

This directory is the maintained source for verifying the user-facing behavior of the `kst` CLI. Read this index before driving, then use the matching feature file as the recipe. Launch, doctor, evidence and cleanup mechanics live in `../SKILL.md`.

## Baseline Preconditions

- A fresh run from `kst-verify launch <run>` that printed `READY`, and `kst-verify doctor <run>` all `ok`
- The sandbox `project/kasetto.yaml` is the untouched baseline: `scope: project`, `agent:` listing only `claude-code` (a block list, not the flow form), skills, commands, agents, instructions and MCPs from `@sandbox/pack` with `"*"`
- Nothing synced yet: no `project/kasetto.lock`, no `project/.claude/`
- Fixture names: skill `hello-verify`, command `git:tidy`, subagent `reviewer`, MCP pack `echo.json` (server `echo`), instruction `house-rules`, second-source skill `extra-verify` in `@sandbox/extra`, plugin `greeter` in marketplace `verify-market` at `@sandbox/market`

## Driving Conventions

- `H=.claude/skills/verify-kasetto/scripts/kst-verify`, run from the repository root. Every command below is literal
- Every kst invocation goes through `$H run <run> <label> -- <args>`. Never call `cli/target/release/kst` directly: it would use the real `HOME`
- Start each recipe from the baseline unless its preconditions say otherwise. Recipes that need a synced tree say "after `sync`"
- Assert on the exit code `run` returns and on files under the sandbox, not only the printed report
- `--json` output is the stable surface for assertions. The human report wording and glyphs change between releases

## Proof and Skip Reporting

- Mutations: `snapshot` before, the `run`, `snapshot` after, plus a read of the changed file or `kst list --json`
- Dry runs: `snapshot` before and after and a `diff` that says `identical`
- Report each entry point by name. An entry point that was not driven is reported as not verified, never as covered by a sibling path
- Local fixture paths prove nothing about remote URL sources (network fetch, refs, tokens, the source cache). Say so whenever a feature lists a remote entry point
- Record the run id and evidence dir with every claim

## Feature Entry Contract

Each feature file starts with an H1 title and one paragraph describing the user-visible behavior. It then uses exactly four H2 sections in this order:

1. `Sub-Features` lists short IDs with one line for each behavior
2. `How To Get To It (User POV)` lists every user entry point
3. `Driving It With kst-verify` starts with `Preconditions:` and pairs each user action with an exact command and observable result
4. `Gotchas` lists traps that can waste or invalidate a run

Keep implementation details out of the map: user paths, stable handles, required state, commands, observable proof.

## Features

Not mapped: `kst init`, `kst audit` (network: skills.sh, OSV, deps.dev), `kst completions`, and `kst self` (refused by the helper). A run touching only these is not covered by this map.

- [Sync](./sync.md) - install all five asset kinds from the config, idempotent re-sync, local-source updates, dry run, JSON report, global scope
- [Add and Remove](./add-remove.md) - edit the config from the CLI and sync it in or prune it out
- [Lock](./lock.md) - `kst lock`, `lock --check` drift detection, `sync --locked`
- [Inspect](./inspect.md) - `kst list` and `kst doctor` as read-only views of what is installed
- [Clean](./clean.md) - remove every tracked asset for a scope, plugins included, and reset the lock
- [Plugins](./plugins.md) - enable Claude Code marketplace plugins through `.claude/settings.json`, doctor's drift warning, and the missing-`codex` and Grok paths
