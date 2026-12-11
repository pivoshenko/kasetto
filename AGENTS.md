# AGENTS.md

Kasetto is a declarative AI agent environment manager written in Rust: a user declares skills, slash
commands, subagents, MCP servers, and instruction files in a `kasetto.yaml`, and `kst sync` pulls them from git
forges, transforms them into each agent's native format, installs them, and records exactly what was
installed in `kasetto.lock`. Its `plugins:` section is the exception that installs nothing: it enables
Claude Code marketplace plugins in the tool's settings and leaves the install to the tool (for Codex it
shells out to the `codex plugin` CLI, which installs). The repository is
one Rust crate at the root shipping two binaries (`kasetto` and its short alias `kst`, both calling
`kasetto::run()`) plus the documentation site at `site/`.

## Never

- Never hand-edit the generated config blocks in `README.md`, the docs, or the site hero.
  `kasetto.example.yaml` is the single source of truth; run `node scripts/sync-config-example.mjs`, then `just format-site`
- Never bump the version by hand. Releases are `workflow_dispatch`-only and git-cliff resolves the
  version, bumps `Cargo.toml`, tags, and publishes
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
- Never store a raw IP or a stable per-machine id in the site counters. `site/lib/stats.ts` hashes IP +
  user agent with the counted period inside the digest, so it rotates with that period. A distinct
  count needs a digest stable across the period it reports: unioning daily HyperLogLogs over a week
  counts one machine seven times, which is why the weekly figure has its own week-stamped key
- Never echo an installed MCP definition in an audit verdict. `audit/mcp.rs` reads it back from the agent
  config with secrets already resolved, so a summary names the rule and at most a host or package name,
  never an env value, header, URL path or query, or shell script
- Never cache a mutable ref. `fsops/cache.rs` caches extracted trees **only** for immutable refs (explicit
  tag or SHA); a branch or default ref can change upstream without the URL changing. Its `.complete`
  marker is written last and kept beside `tree/`, never inside it, so it cannot leak into hashed content

## Silent failure modes

- A new `site/content/docs/*.mdx` file is invisible in the site nav unless it is also added to the
  ordered `pages` array in `site/content/docs/meta.json`
- A site color lives twice: as a CSS token in `site/app/styles/tokens.css` and as raw hex in
  `site/lib/palette.ts`, which the next/og icon, Apple icon, and OG image renderers read because they
  cannot resolve CSS variables. Change one without the other and the favicons drift from the page
- The brand mark has one source, `site/lib/mark.ts`; the nav, favicons, and OG card render from it at
  runtime. `assets/*.svg`, `public/logo.svg`, and `public/favicon.svg` are hand-made exports, not built
  from it, and still carry the previous mark: change the mark and they stay stale until regenerated
- A `Callout` import in an MDX file shadows the site component mapped in `mdx-components.tsx`, so the
  docs render fumadocs' unstyled callout instead

## Commands

`just` is the task runner; every recipe is split `-package` (crate) / `-site` (Next.js app), with the bare
name running both - `just --list`, or the recipe table in `CONTRIBUTING.md`, for the full set. `just
check` is lint + audit + test + build over both halves, and CI runs exactly those recipes (`audit-leaks` runs in CI as the `ci-leaks` job and `audit-workflows` as
the `ci-workflows` job through zizmor-action), so a green `just
check` locally means a green CI. `audit-leaks` (betterleaks over the git history) and `audit-workflows` (zizmor over
`.github/workflows`, which accepts version-tag refs per `.github/zizmor.yaml`) are parts of their own beside package and site. The Rust suite is hermetic - no test issues a network request, so a
failure is a real failure, not a sandbox artifact.

```bash
cargo test resolve_config_path                 # by test-name substring
cargo test --lib commands::sync::skills        # by module path
cargo test -- --nocapture                      # keep stdout
```

Generation script, run after editing its inputs: `node scripts/sync-config-example.mjs`, then
`just format-site` (regenerates the example
config in `README.md`, the docs, and the site hero from `kasetto.example.yaml`; `node
scripts/sync-config-example.mjs --check` exits non-zero on drift).

## Conventions

- Every module starts with a `//!` doc comment beginning "Module that contains ..." or, for a
  directory module, "Package that contains ..."
- Edition 2024 on the 1.96.0 toolchain pinned in `rust-toolchain.toml`. The lint policy lives in
  `Cargo.toml` `[lints]`: `clippy::all` is denied, `unwrap_used` / `expect_used` / `panic` are denied
  outside tests (`clippy.toml` allows them in tests), and `lint-package` runs Clippy with `-D warnings`,
  so a warning is a build failure. `unsafe_code` is `deny`, not `forbid`, because edition 2024 made
  `std::env::set_var` / `remove_var` unsafe: the only unsafe blocks are in `cli.rs::resolve_plain` and
  the test-only `fsops::set_test_env` / `remove_test_env`, each with a targeted `#[allow(unsafe_code)]`
  and a `// SAFETY:` comment
- Tests are inline `#[cfg(test)] mod tests` blocks next to the code they cover - there is no `tests/`
  directory. `fsops::temp_dir` is the shared helper for filesystem tests, and `fsops::set_test_env` /
  `remove_test_env` the only way a test changes an environment variable. The site's Vitest tests sit
  next to their module as `*.test.ts(x)`
- The crate is a single private module tree: everything is `pub(crate)` / `pub(super)`, and `lib.rs`
  exports only `run` and `Result`
- `run()` returns `ExitCode`, not `Result`, so a failure prints the CLI's own `error:` line instead of
  Rust's `Debug` rendering
- `commands::Outcome` separates "could not do the job" (an `Err`) from "did the job, found problems,
  should still exit non-zero" (`Outcome::Failure`) - a broken asset in `sync`, a failed check in `doctor`
- `colors.rs` is the only file holding hex values; it defines the semantic roles and call sites use those
  names. There is deliberately no "foreground" constant - body text inherits from the terminal. Color is
  gated on `color_stdout_enabled()`; `NO_COLOR` and piping drop it
- The site's colors live only in `site/app/styles/tokens.css` (the DOM) and `site/lib/palette.ts` (the
  next/og renderers, which cannot read CSS variables). Every other stylesheet and component reads a token
  and derives shades with `color-mix`, never a hex, `rgb()`, or a fallback literal
- Commits and branches follow `CONTRIBUTING.md`: Conventional Commits with a module/command scope
- Behavioral changes come with tests; interface changes update `site/content/docs/` alongside the code

## Cross-Cutting Changes

**Adding an agent** starts in `model/agent.rs` - one enum variant, and with it that agent's
skill/command/subagent/instruction/MCP/plugin paths and formats for both global and project scope. The roster is then
mirrored by hand and every copy has to move together, and a half-updated roster still compiles: the
README's agent table, `site/app/components/agents-grid.tsx`, its logo in `site/lib/agent-icons.ts`
(a missing entry falls back to a monogram), and the per-agent tables in
`site/content/docs/` (`agents.mdx`, `slash-commands.mdx`, `subagents.mdx`, `plugins.mdx`, `how-sync-works.mdx`). A new
MCP settings shape additionally needs an arm in `src/mcps/`, and a new subagent format an `AgentFormat`
variant plus a `spec()` arm in `src/subagents/transform.rs`.

**Adding a subcommand** touches the `Commands` enum in `cli.rs`, a new module under `commands/` declared
in `commands/mod.rs`, a dispatch arm plus a `should_suppress_notice` arm in `app.rs`, an `Outcome`
choice, the README's Commands table, and `site/content/docs/commands.mdx`.

**Adding anything for one asset kind** usually needs the same treatment in the other four (plugins
are not one of them, see Architecture). Skills,
commands, subagents, MCPs, and instructions are parallel concepts, each with its own config list, its
own discovery convention in a source repository, and its own per-agent destination and format.

## Architecture

**Sync.** The five asset kinds meet in `commands/sync/`, one submodule per kind plus a shared `mod.rs`
holding `SyncContext`, `SyncMut`, and the shared orphan-pruning pass `remove_stale`. Discovery
conventions live in `source/mod.rs`: skills are directories with a `SKILL.md`, commands are
`commands/**/*.md` with nesting namespaced by `:` (`commands/git/commit.md` -> `git:commit`),
instructions are `instructions/**/*.{md,mdc}` with the same namespacing, subagents are a flat
`agents/*.md` (no namespacing, name = file stem), MCPs are `mcps/<name>.json`. Subagents live in the
YAML `agents:` key, which deserializes into `Config.subagents` because `Config::agents()` already returns
the target tools from `agent:`; their parsing and per-tool transforms are in `src/subagents/`, named so
to avoid reading as the `model::Agent` registry. A format a tool cannot fully carry drops the field and
warns, because the strict loaders (Gemini CLI, Codex, OpenHands) reject a whole definition over one
unknown key.

**Plugins.** `commands/sync/plugins.rs` is the one sync leg that installs no files itself: it reads
`.claude-plugin/marketplace.json` for the marketplace name (never the URL: `cursor/plugins` is
`cursor-plugins`), declares it under `extraKnownMarketplaces`, and sets `enabledPlugins["plugin@marketplace"]`
in the settings file from `Agent::plugins_global_target` / `plugins_project_target`; the tool clones and
installs at its next session start. `src/plugins/` holds the parsing and the key-level settings merge.
Copilot CLI reads the same two keys with the same shape, so `claude-code` and `github-copilot` share one
writer (`PluginTarget::Settings`). Codex is `PluginTarget::Codex`, global scope only:
`src/plugins/codex.rs` runs `codex plugin marketplace add` / `codex plugin add` behind the `CodexRunner`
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
then the global `kasetto/kasetto.yaml`. `model/extend.rs` implements `extends:` as a YAML-level merge
before deserialization: scalars replace, asset lists merge by identity tuple.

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

**Sources and caching.** `source/` fetches and extracts a repo tarball for a given ref. `source/hosts.rs`
classifies hosts and `source/auth.rs` maps them to env-var tokens; there is no login command or stored
credential by design. Cache population in `fsops/cache.rs` is atomic via a private tmp dir renamed into
place under `$XDG_CACHE_HOME/kasetto/sources/`.

**Transforms and secrets.** `instructions/` is the layer with a twist: some agents take a directory of
files, others an aggregate file (`CLAUDE.md`, `AGENTS.md`) that many instructions share, and aggregate
targets are written as managed `<!-- kasetto:instruction:ID ... -->` blocks so user hand-edits outside
the block survive a sync. `secrets/` resolves `${kst_...}` and tagged `${kst:<source>:<ref>}` placeholders
at sync time from env vars, a `credentials.yaml`, or an external secret manager, by shelling out to the
user's existing CLI session.

**Security audit.** `audit/` backs both `kst audit` and the post-install gate in `commands/sync/gate.rs`
(off unless `--audit [level]` or `audit.fail-on`; `--no-audit` wins). `audit::AuditThreshold` is the one
threshold type the CLI flags and `audit.fail-on` share, so `safe` is never a threshold. Targets come from
the lock: skills are looked up on skills.sh (`audit/skills_sh.rs`, `github.com` sources only, repo-level
verdicts), and each MCP server's definition is read back from the agent config and judged by the offline
rules in `audit/mcp.rs`; for the npm/PyPI package it launches, deps.dev (`audit/deps_dev.rs`) first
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

**Update check and site counters.** `update_notifier.rs` asks `kasetto.dev/latest` (not the GitHub
API) for the newest version once per 24h, which is also the project's only active-install metric.
`self_update.rs` keeps its own `fetch_latest_release` against GitHub because it needs the release
asset list - the two are deliberately separate, so never collapse them. `KASETTO_NO_UPDATE_CHECK`
opts out. On the site, `site/lib/stats.ts` holds every counter (Upstash Redis via `KV_REST_API_*` or
`UPSTASH_REDIS_REST_*`), `/install` and `/install.ps1` count script downloads through
`site/lib/install-script.ts`, `/latest` counts CLI pings, and `/stats` reads them back. All of it
no-ops when no credentials are present, so previews and local dev still work.
