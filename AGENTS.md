# AGENTS.md

Kasetto is a declarative AI agent environment manager written in Rust: a user declares skills, slash
commands, subagents, MCP servers, and instruction files in a `kasetto.yaml`, and `kst sync` pulls them from git
forges, transforms them into each agent's native format, installs them, and records exactly what was
installed in `kasetto.lock`. The repository has two independent units, wired together only by the root
`justfile`, CI, and the files listed under Where the Units Meet:

- `cli/` - the Rust crate published to crates.io, shipping two binaries (`kasetto` and its short alias
  `kst`, both calling `kasetto::run()`). Its rules live in `cli/AGENTS.md`
- `site/` - kasetto.dev, the Next.js landing page and documentation site. Its rules live in `site/AGENTS.md`

This file holds the map and the rules that cross units.

## Docs

- `README.md` - the public product README, also the one crates.io shows (`readme = "../README.md"` in `cli/Cargo.toml`)
- `cli/AGENTS.md` - the crate's rules, conventions, and architecture: sync, plugins, config and scope, the
  lock, sources, transforms, secrets, and the security audit
- `site/AGENTS.md` - the site's rules and silent failure modes
- `cli/README.md` and `site/README.md` - how to build, run, and test each unit with `just`
- `CONTRIBUTING.md` - the full `just` recipe table, the CI and release workflows, tags and units, branch and
  commit conventions
- `site/content/docs/` - the user documentation published at kasetto.dev/docs

## Never

- Never hand-edit the generated config blocks in `README.md`, the docs, or the site hero.
  `cli/kasetto.example.yaml` is the single source of truth; run `node scripts/sync-config-example.mjs`, then `just site::format`
- Never bump a version by hand. Releases are `workflow_dispatch`-only and git-cliff resolves each
  unit's version from the commits under its folder, bumps `cli/Cargo.toml` for the CLI, tags, and publishes
- Never prefix a CLI tag. The CLI tags `v<version>`, because every installed copy reads GitHub's
  `releases/latest` (`kst self update` directly, the update notice through `site/lib/github.ts`) and
  strips only the `v`, both install scripts download from the tag it returns, and the Homebrew and Scoop
  URLs are built on `v<version>`
- Never mark a site release Latest. Release Site passes `--latest=false`; a Latest `site/v<version>`
  would hand that tag to every installed CLI
- Never rename `.github/workflows/release-cli.yaml`. crates.io trusted publishing is registered against that
  file, so a rename needs the trusted publisher updated on crates.io first
- Never move `scripts/install.sh` or `scripts/install.ps1`. `site/lib/install-script.ts` proxies their raw
  `main` URL, and the docs and the scripts' own headers publish it

## Where the Units Meet

- `scripts/sync-config-example.mjs` writes `cli/kasetto.example.yaml` into `README.md`,
  `site/content/docs/configuration.mdx`, and the hero in `site/app/components/feature-tabs.tsx`. Run it
  after editing the example, then `just site::format`; `--check` exits non-zero on drift
- `site/lib/changelog.ts` reads the `cli` entries of the root `CHANGELOG.md` from `main` for `/changelog`. It
  depends on the `## [cli <version>] - <date>` heading and the Features, Performance and Bug fixes group names
  in `cliff.toml`, so change those together. Those commit subjects are public copy, with no hand-edit layer
- The site's terminal mockups paint with the CLI's color roles from `cli/src/colors.rs`, mirrored by `cli`
  in `site/lib/palette.ts` and the CLI tokens in `site/app/styles/tokens.css`
- The agent roster, the subcommand list, and each asset kind's behavior are mirrored by hand in the README
  and `site/content/docs/`, see Cross-Cutting Changes

**Update check and site counters.** `cli/src/update_notifier.rs` asks `kasetto.dev/latest` (not the GitHub
API) for the newest version once per 24h, which is also the project's only active-install metric.
`cli/src/commands/self_update.rs` keeps its own `fetch_latest_release` against GitHub because it needs the release
asset list - the two are deliberately separate, so never collapse them. `KASETTO_NO_UPDATE_CHECK`
opts out. On the site, `site/lib/stats.ts` holds every counter (Upstash Redis via `KV_REST_API_*` or
`UPSTASH_REDIS_REST_*`), `/install` and `/install.ps1` count script downloads through
`site/lib/install-script.ts`, `/latest` counts CLI pings, and `/stats` reads them back. All of it
no-ops when no credentials are present, so previews and local dev still work.

## Commands

`just` is the task runner, and each unit has its own `justfile`: run `just cli::lint` from the root or
`just lint` inside `cli/`, and the same for `site`. The root recipes run both units - `just --list`, or the
recipe table in `CONTRIBUTING.md`, for the full set. `just check` is lint + audit + test over both units,
and CI runs exactly those recipes (CI CLI runs the `cli::` ones, CI Site the `site::` ones, and CI runs
`audit-leaks` as the `ci-leaks` job and `audit-workflows` as the `ci-workflows` job through zizmor-action),
so a green `just check` locally means a green CI. `audit-leaks` (betterleaks over the git history) and
`audit-workflows` (zizmor over `.github/workflows`, which accepts version-tag refs per
`.github/zizmor.yaml`) are root recipes of their own beside the units.

Releases: Release CLI (`release-cli.yaml`) and Release Site (`release-site.yaml`) each call the reusable
`_release-tag.yaml`, which bumps the unit's version, prepends a `[cli <version>]` or `[site <version>]` entry
to the one root `CHANGELOG.md`, and pushes the release commit and tag. A site release does not deploy:
Deploy Site (`deploy-site.yaml`) ships a released `site/v<version>` tag, the latest by default, to Vercel
production. Details in `CONTRIBUTING.md`.

## Conventions

- Commits and branches follow `CONTRIBUTING.md`: Conventional Commits with a module/command scope
- Behavioral changes come with tests; interface changes update `site/content/docs/` alongside the code

## Cross-Cutting Changes

**Adding an agent** starts in `cli/src/model/agent.rs` - one enum variant, and with it that agent's
skill/command/subagent/instruction/MCP/plugin paths and formats for both global and project scope. The roster is then
mirrored by hand and every copy has to move together, and a half-updated roster still compiles: the
README's agent table, `site/app/components/agents-grid.tsx`, its logo in `site/lib/agent-icons.ts`
(a missing entry falls back to a monogram), and the per-agent tables in
`site/content/docs/` (`agents.mdx`, `slash-commands.mdx`, `subagents.mdx`, `plugins.mdx`, `how-sync-works.mdx`). A new
MCP settings shape additionally needs an arm in `cli/src/mcps/`, and a new subagent format an `AgentFormat`
variant plus a `spec()` arm in `cli/src/subagents/transform.rs`.

**Adding a subcommand** touches the `Commands` enum in `cli/src/cli.rs`, a new module under `cli/src/commands/` declared
in `commands/mod.rs`, a dispatch arm plus a `should_suppress_notice` arm in `app.rs`, an `Outcome`
choice, the README's Commands table, and `site/content/docs/commands.mdx`.

**Adding anything for one asset kind** usually needs the same treatment in the other four (plugins
are not one of them, see Architecture). Skills,
commands, subagents, MCPs, and instructions are parallel concepts, each with its own config list, its
own discovery convention in a source repository, and its own per-agent destination and format.
