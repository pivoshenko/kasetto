# AGENTS.md

`cli/` is the Kasetto crate: edition 2024, published to [crates.io](https://crates.io) as `kasetto`, shipping two binaries
(`kasetto` and its short alias `kst`, both calling `kasetto::run()`). It is a standalone package with its
own `Cargo.lock`, toolchain pin, and `target/`.

`cli/justfile`, cargo, and [rustup](https://github.com/rust-lang/rustup) all resolve from this folder, since `Cargo.toml` and
`rust-toolchain.toml` sit here. A bare module path such as `model/types.rs` is under `cli/src/`, a bare
file such as `Cargo.toml` is in `cli/`, and a path like `site/...` starts at the repo root. The root
`AGENTS.md` holds the repo map, the docs list, and the rules that cross units; setup and the [`just`](https://github.com/casey/just)
recipes are in [`../CONTRIBUTING.md`](../CONTRIBUTING.md).

## Never

- Never let a resolved secret value reach the lock, the source cache, or the stage dir. Injection
  happens on the in-memory config and is written **only** to the agent destination; the lock hashes
  the placeholder source
- Never change the lock schema without bumping `LOCK_VERSION` in `model/types.rs`
- Never put machine- or run-specific data in `kasetto.lock`. It is committed and portable, so install
  paths are stored **relative to the scope root**
- Never read `destination:` outside the skills path. It redirects skills only; commands, subagents,
  instructions, MCPs, and plugins go through `resolve_command_targets`, `resolve_agent_targets`,
  `resolve_instruction_targets`, `resolve_mcp_settings_targets`, and `resolve_plugin_targets`, which
  always use the agent presets
- Never write a resolved commit SHA into a plugin marketplace's `ref`, and never overwrite an
  `extraKnownMarketplaces` entry Kasetto did not write. `plugins/mod.rs` passes the config's tag or
  branch through, because Claude Code before 2.1.324 hands `ref` to `git clone --branch` and drops the
  plugin silently on a SHA; a same-named entry with another source is reported broken, never replaced
- Never make `fsops/config_edit.rs` round-trip serde. It edits `kasetto.yaml` at the raw-line level
  because `add`/`remove` must preserve the user's comments and key order byte-for-byte. Keep it that way
- Never echo an installed MCP definition in an audit verdict. `audit/mcp.rs` reads it back from the agent
  config with secrets already resolved, so a summary names the rule and at most a host or package name,
  never an env value, header, URL path or query, or shell script
- Never cache a mutable ref. `fsops/cache.rs` caches extracted trees **only** for immutable refs (explicit
  tag or SHA); a branch or default ref can change upstream without the URL changing. Its `.complete`
  marker is written last and kept beside `tree/`, never inside it, so it cannot leak into hashed content

## Conventions

- Every module starts with a `//!` doc comment beginning "Module that contains ..." or, for a
  directory module, "Package that contains ..."
- Edition 2024 on the 1.96.0 toolchain pinned in `rust-toolchain.toml`. The lint policy lives in
  `Cargo.toml` `[lints]`: `clippy::all` is denied, `unwrap_used` / `expect_used` / `panic` are denied
  outside tests (`clippy.toml` allows them in tests), and `just lint` runs [Clippy](https://github.com/rust-lang/rust-clippy) with `-D warnings`,
  so a warning is a build failure. `unsafe_code` is `deny`, not `forbid`, because edition 2024 made
  `std::env::set_var` / `remove_var` unsafe: the only unsafe blocks are in `cli.rs::resolve_plain` and
  the test-only `fsops::set_test_env` / `remove_test_env`, each with a targeted `#[allow(unsafe_code)]`
  and a `// SAFETY:` comment
- Tests are inline `#[cfg(test)] mod tests` blocks next to the code they cover - there is no `tests/`
  directory. `fsops::temp_dir` is the shared helper for filesystem tests, and `fsops::set_test_env` /
  `remove_test_env` the only way a test changes an environment variable. The suite is hermetic - no
  test issues a network request, so a failure is a real failure, not a sandbox artifact
- The crate is a single private module tree: everything is `pub(crate)` / `pub(super)`, and `lib.rs`
  exports only `run` and `Result`
- `run()` returns `ExitCode`, not `Result`, so a failure prints the CLI's own `error:` line instead of
  Rust's `Debug` rendering
- `commands::Outcome` separates "could not do the job" (an `Err`) from "did the job, found problems,
  should still exit non-zero" (`Outcome::Failure`) - a broken asset in `sync`, a failed check in `doctor`
- `colors.rs` is the only file holding hex values; it defines the semantic roles and call sites use those
  names. There is deliberately no "foreground" constant - body text inherits from the terminal. Color is
  gated on `color_stdout_enabled()`; `NO_COLOR` and piping drop it

## Architecture

**Sync.** The five asset kinds meet in `commands/sync/`, one submodule per kind plus a shared `mod.rs`
holding `SyncContext`, `SyncMut`, the shared orphan-pruning pass `remove_stale`, and `sync_assets`, which runs
the legs and the audit gate and saves the lock before propagating any error, so an asset an earlier leg wrote is
never left on disk unrecorded and unprunable. Discovery
conventions live in `source/mod.rs`: skills are directories with a `SKILL.md`, commands are
`commands/**/*.md` with nesting namespaced by `:` (`commands/git/commit.md` -> `git:commit`),
instructions are `instructions/**/*.{md,mdc}` with the same namespacing, subagents are a flat
`agents/*.md` (no namespacing, name = file stem), MCPs are `mcps/<name>.json`. Subagents live in the
YAML `agents:` key, which deserializes into `Config.subagents` because `Config::agents()` already returns
the target tools from `agent:`; their parsing and per-tool transforms are in `cli/src/subagents/`, named so
to avoid reading as the `model::Agent` registry. A format a tool cannot fully carry drops the field and
warns, because the strict loaders (Gemini CLI, Codex, OpenHands) reject a whole definition over one
unknown key.

**Plugins.** `commands/sync/plugins.rs` is the one sync leg that installs no files itself: it reads
`.claude-plugin/marketplace.json` for the marketplace name (never the URL: `cursor/plugins` is
`cursor-plugins`), declares it under `extraKnownMarketplaces`, and sets `enabledPlugins["plugin@marketplace"]`
in the settings file from `Agent::plugins_global_target` / `plugins_project_target`; the tool clones and
installs at its next session start. `cli/src/plugins/` holds the parsing and the key-level settings merge.
Copilot CLI reads the same two keys with the same shape, so `claude-code` and `github-copilot` share one
writer (`PluginTarget::Settings`). Codex is `PluginTarget::Codex`, global scope only:
`cli/src/plugins/codex.rs` runs `codex plugin marketplace add` / `codex plugin add` behind the `CodexRunner`
trait (tests inject a fake; none spawns a process) and reads `$CODEX_HOME/config.toml`, the plugin
cache, and Codex's own copy of each marketplace (`unloadable_plugins`, what Codex can load) back, so an
unchanged sync spawns nothing and Codex drift never forces a fetch. `codex` missing, a git `sub-dir:`, a wildcard entry
Codex cannot load, and `--locked` are warnings; a failed command or conflict is broken. Every other
agent returns `None`. Three lock kinds back it: `plugin` (each enabled key, with every settings file it
went into, plus the Codex `config.toml` when Kasetto installed it there), `plugin-marketplace` (only an
entry Kasetto declared, hashed by its `source` object), and `codex-marketplace` (only a marketplace
Kasetto's `marketplace add` created, hashed by the table Codex wrote), so pruning removes a marketplace
only while its source still hashes to what Kasetto wrote and a hand-declared marketplace with the same
source is used but never recorded; an `enabledPlugins` key the user set first gets the same treatment,
so a hand `false` is never flipped. `ref` is never a SHA (see Never). Removing the keys only disables a
plugin; Claude Code keeps its clone and cache. Codex prune and clean run `codex plugin remove`, a real
uninstall.

**Config and scope.** Scope resolution is CLI override > config `scope:` > `Global`, and
`fsops::resolve_destinations` turns (config, scope) into the concrete skills dirs, an explicit
`destination:` winning outright. With `--config` omitted, `lib.rs::resolve_config_path` tries
`$KASETTO_CONFIG`, `./kasetto.yaml`, a `source:` key in the XDG preferences file `kasetto/config.yaml`,
then the global `kasetto/kasetto.yaml`. Every scope-less config shares the global lock, so a sync whose
scope is global only by default (`model::scope_defaults_to_global`: no flag, no `scope:`, a local file other
than `lib.rs::designated_config_path`) first dry-runs itself and is refused if it would remove anything.
Keep `Global` as the default: changing it breaks every scope-less global config. `model/extend.rs` implements `extends:` as a YAML-level merge
before deserialization: scalars replace, asset lists merge by identity tuple. Several `--config` values
go to `commands/sync/batch.rs`, which loads every config first, refuses two that resolve to one lock
(each sync prunes what its lock holds and its config lacks, so they would uninstall each other), then
syncs each as an independent unit and keeps going past one that fails while syncing (a load failure stops
the run before anything changes). `sync_unit` runs both protections for every unit, single or batched:
`sync_assets` and the default-scope refusal, the latter keyed on each unit's own config path in `load_unit`.
Kasetto deliberately stores no
list of projects; the list lives on the command line.

**Lock file and runtime state.** Deliberately two files: `kasetto.lock` (`lock.rs`) is the committed,
portable record, and `state.rs` holds machine-local runtime state (last run, latest `doctor` report) in
the cache dir, keyed by lock path, and is safe to delete. Lock location follows scope: `./kasetto.lock`
for project, `$XDG_DATA_HOME/kasetto/` for global. The `--locked` / `--frozen` / `--update` triad is the
main branching axis in sync: `--locked` forbids all network access and errors if the lock cannot satisfy
the config, `--update` re-resolves moving refs (optionally narrowed via `update_only`). They are mutually
exclusive and rejected up front. `kst lock` (`commands/lock.rs`) rebuilds every section but the plugin
kinds from a fresh resolve, building each non-skill entry through its leg's `lock_entries`, the same
`select` and entry code that leg records with after installing. A non-skill entry is also the sync's
record of what it installed, which `kst lock` can now move without installing: so a leg judges
"unchanged" by destination content (`command_installed`, `agent_installed`, `instruction_installed`),
`lock` clears a moved hash for a remote source, and an MCP entry keeps the server names last merged.
Plugins go through `lock_entries` too, over the entries the lock keeps and never dropping one (a sync
prunes keys by it): a new plugin entry claims no settings file, and a moved hash is cleared only on a
Codex install, the one plugin install a sync runs.

**Sources and caching.** `source/` fetches and extracts a repo tarball for a given ref. A local source
whose folder is missing is an error in `materialize_source`, never an empty selection: every leg turns it into a
`source_error`, which holds back the stale passes, so a `"*"` entry cannot prune what the folder installed. `source/hosts.rs`
classifies hosts for the URL layout only, and `source/auth.rs` decides credentials from the final fetch URL alone:
a token goes only to its provider's exact public hosts or a host listed in `KASETTO_GITHUB_HOSTS`,
`KASETTO_GITLAB_HOSTS` or `KASETTO_GITEA_HOSTS`, never over `http://`, and `UrlRequestAuth::get` follows
redirects by hand so a token never reaches another origin (reqwest keeps custom headers such as
`PRIVATE-TOKEN` across hosts). The opt-in lists are env vars, never config keys, because config merges remote
`extends:`. There is no login command or stored credential by design. Cache population in `fsops/cache.rs` is atomic via a private tmp dir renamed into
place under `$XDG_CACHE_HOME/kasetto/sources-v2/` (the `-v2` retires entries written before link entries were
skipped). `remote.rs::extract_tar` writes only regular files and directories, and `fsops/copy.rs::copy_dir`
skips a symlink that resolves outside the copied directory; `fsops/hash.rs` applies the same rule through
`resolve_link_within`, so a lock digest always covers exactly the files a copy installs.

**Transforms and secrets.** `instructions/` is the layer with a twist: some agents take a directory of
files, others an aggregate file (`CLAUDE.md`, `AGENTS.md`) that many instructions share, and aggregate
targets are written as managed `<!-- kasetto:instruction:ID ... -->` blocks so user hand-edits outside
the block survive a sync. The line under each START marker records the `source-sha256` the block was
rendered from, the hash the lock keeps for the instruction, so a sync that does not re-read the source
still rewrites a block the lock has moved past (`transform::dest_current`); a block written before that
line existed is re-read once to be checked, except under `--locked`. The block id hashes `source::name`,
so a source that moves leaves its old block under an id no lock entry owns: sync strips such blocks
from every aggregate file it writes or the lock names, and `clean` from every aggregate file of the scope
(`instructions::prune_unowned_blocks`). Only a block whose name the lock owns is stripped, so a user's
pasted example or another lock's block survives, and `transform::scan_managed_blocks` counts a marker
only alone on its own line, outside fenced code. Under `--locked` a remote source whose block is behind
the lock fails, since rewriting it needs a fetch. `secrets/` resolves `${kst_...}` and tagged `${kst:<source>:<ref>}` placeholders
at sync time from env vars, a `credentials.yaml`, or an external secret manager, by shelling out to the
user's existing CLI session. A pack from a remote source resolves only the references its `mcps[]` entry
lists under `secrets:` (`secrets::unlisted_refs`, exact match); `commands/sync/mcps.rs::pending_from_file`
drops any other server before classification, so a refused reference never reaches a provider CLI, the
lock, or a settings file. Local-path and inline packs resolve as written.

**Security audit.** `audit/` backs both `kst audit` and the post-install gate in `commands/sync/gate.rs`
(off unless `--audit [level]` or `audit.fail-on`; `--no-audit` wins). `audit::AuditThreshold` is the one
threshold type the CLI flags and `audit.fail-on` share, so `safe` is never a threshold. Targets come from
the lock: skills are looked up on skills.sh (`audit/skills_sh.rs`, `github.com` sources only, repo-level
verdicts), and each MCP server's definition is read back from the agent config and judged by the offline
rules in `audit/mcp.rs`; for the npm/[PyPI](https://pypi.org) package it launches, deps.dev (`audit/deps_dev.rs`) first
resolves the version a floating launch runs, then OSV (`audit/osv.rs`) is queried for that version and
deps.dev for deprecation and the source repo's Scorecard. Lookups run on a dedicated I/O pool, deduped
per package and per repo within a run, through a 24h TTL cache in `audit/cache.rs` that `kst clean`
clears. An asset that cannot be judged is unverified: it warns and never fails the gate unless
`fail-on-unverified` (config or flag) opts into failing closed. Subagents are listed but always
unverified ("no audit source for agents"), and so are plugins ("no audit source for plugins"):
skills.sh keys verdicts to one skill slug, so borrowing a
sibling skill's verdict would claim a judgement nobody made. The gate runs before the sync report is
rendered, so `sync --json` carries its verdict under `audit` and `doctor` sees a failed gate. It is the
one network call `--locked` still makes, because the user opted into it.
