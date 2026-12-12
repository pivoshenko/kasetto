# Contributing

- [Contributing](#contributing)
  - [Reporting Bugs](#reporting-bugs)
    - [How to Submit a Bug Report](#how-to-submit-a-bug-report)
  - [Suggesting Enhancements](#suggesting-enhancements)
    - [How to Submit an Enhancement](#how-to-submit-an-enhancement)
  - [Code Contributions](#code-contributions)
    - [Local Development](#local-development)
    - [Branches](#branches)
    - [Commits](#commits)
    - [Pull Requests](#pull-requests)

Thank you for taking the time to contribute.

These guidelines are intended to make contributions consistent and easy to review across repositories. They are guidance, not hard instructions, and maintainers may adapt them when needed.

## Reporting Bugs

Before creating a bug report, search existing issues to avoid duplicates.

When opening a bug report, include enough context for someone else to reproduce the issue and understand the impact.

> [!NOTE]
> If you find a closed issue that looks similar, open a new issue and link the previous one.

### How to Submit a Bug Report

Open a bug report and provide the following:

- A clear, descriptive title
- Reproduction steps (minimal and reliable if possible)
- Current behavior and expected behavior
- Relevant environment details (for example OS, runtime, browser, framework versions)
- Logs, stack traces, screenshots, or recordings when useful

If the issue is intermittent, describe how often it happens and known triggers. If the issue appeared after a change, mention the last known working version or commit if available.

## Suggesting Enhancements

Before submitting an enhancement, check whether a similar request already exists.

Enhancement requests can include new features, changes to existing behavior, usability improvements, or performance improvements.

### How to Submit an Enhancement

Open a feature request and provide the following:

- A clear problem statement
- The proposed solution
- Alternatives considered or current workarounds
- Expected impact (who benefits and how)

Concrete examples, API sketches, UI mockups, or references are helpful when relevant.

## Code Contributions

### Local Development

This project needs [rustup](https://github.com/rust-lang/rustup) and [`cargo-deny`](https://github.com/EmbarkStudios/cargo-deny) for the CLI, [Node.js](https://nodejs.org) 26 and [pnpm](https://pnpm.io) for the site, and [`betterleaks`](https://github.com/betterleaks/betterleaks) and [`zizmor`](https://github.com/zizmorcore/zizmor) for the repository-wide audits. The repository has two units, each with its own `justfile`, `AGENTS.md` and `README.md`: `cli/` is the Rust crate and `site/` the kasetto.dev [Next.js](https://github.com/vercel/next.js) app. rustup installs the Rust 1.96.0 toolchain pinned in `cli/rust-toolchain.toml` (with [rustfmt](https://github.com/rust-lang/rustfmt) and [Clippy](https://github.com/rust-lang/rust-clippy)) on first use, and `cargo-deny` is installed with `cargo install cargo-deny` for `just cli::audit`. Node.js is pinned in `site/.node-version` and pnpm by `packageManager` in `site/package.json`. Install the audit tools with `brew install betterleaks zizmor`.

This project uses [`just`](https://github.com/casey/just) as its task runner. Run a unit's recipe from the root as `just cli::<recipe>` or `just site::<recipe>`, or as `just <recipe>` inside that folder. Run `just --list` for the full set; these are the ones you need day to day:

| Command                     | What it does                                                                    |
| --------------------------- | ------------------------------------------------------------------------------- |
| `just install`              | Runs `cli::install` and `site::install`                                         |
| `just cli::install`         | Fetches the crate dependencies                                                  |
| `just site::install`        | Installs the site's Node dependencies                                           |
| `just format`               | Runs `cli::format` and `site::format`                                           |
| `just cli::format`          | Applies Clippy fixes and rustfmt in place                                       |
| `just site::format`         | Applies [Biome](https://github.com/biomejs/biome) fixes and formatting in place |
| `just lint`                 | Runs `cli::lint` and `site::lint`                                               |
| `just cli::lint`            | Checks rustfmt and Clippy, failing on any warning                               |
| `just site::lint`           | Checks Biome and `tsc` without writing                                          |
| `just test`                 | Runs `cli::test` and `site::test`                                               |
| `just cli::test`            | Runs the Rust test suite                                                        |
| `just site::test`           | Runs the site's [Vitest](https://github.com/vitest-dev/vitest) suite            |
| `just audit`                | Runs `cli::audit`, `site::audit`, `audit-leaks`, and `audit-workflows`          |
| `just cli::audit`           | Checks licences, advisories, and banned crates with cargo-deny                  |
| `just site::audit`          | Checks the site's Node dependencies for known vulnerabilities                   |
| `just audit-leaks`          | Scans the git history for leaked secrets with betterleaks                       |
| `just audit-workflows`      | Audits `.github/workflows` with zizmor                                          |
| `just check`                | Runs `lint`, `audit`, and `test`                                                |
| `just refresh`              | Runs `install`, `update`, `format`, then `check`                                |
| `just update`               | Runs `cli::update` and `site::update`                                           |
| `just cli::update`          | Refreshes `cli/Cargo.lock` within the `Cargo.toml` requirements                 |
| `just site::update`         | Upgrades the site's Node dependencies                                           |
| `just site::run-dev-server` | Serves the site locally in development mode                                     |

cargo and rustup run from `cli/`, where `cli/rust-toolchain.toml` pins the toolchain, and the build lands in `cli/target/`. The Rust suite is hermetic: no test issues a network request, so a failure is a real failure, not a sandbox artifact. To run part of it, from `cli/`:

```bash
cargo test resolve_config_path                 # by test-name substring
cargo test --lib commands::sync::skills        # by module path
cargo test -- --nocapture                      # keep stdout
```

`cli/kasetto.example.yaml` is the single source of truth for the config blocks in `README.md`, `site/content/docs/configuration.mdx`, and the site hero in `site/app/components/feature-tabs.tsx`. After editing it, run `node scripts/sync-config-example.mjs` from the root, then `just site::format`; `node scripts/sync-config-example.mjs --check` exits non-zero on drift.

1. Fork the repository and clone your fork locally
2. Create a branch using the naming pattern described below
3. Run `just install`, make your changes, then run `just check` before opening a pull request

> [!IMPORTANT]
> Behavioral code changes should include or update tests.

What CI runs, how the CLI and the site are tagged, released and deployed, and the audit exceptions are in [`docs/deployment/ci_cd.md`](docs/deployment/ci_cd.md).

### Branches

Branch names follow the pattern `<type>/<short-description>` using the same type prefixes as commits. The description should be lowercase kebab-case, brief, and specific enough to identify the change at a glance.

Examples:

```
feat/github-token-refresh
fix/private-repo-archive-auth
docs/update-sync-flow-diagram
refactor/mcps-schema-alignment
```

A branch covering multiple unrelated changes should be split. One concern per branch makes review and bisect much easier.

### Commits

Use clear, focused commits with descriptive messages.

This project follows [Conventional Commits](https://www.conventionalcommits.org/en/v1.0.0/).

**Format**

```
<type>(<scope>): <subject>

[optional body]
```

- **type** - one of the prefixes from the table below
- **scope** - the module, command, or area being changed (e.g. `sync`, `cli`, `site`, `mcps`, `github`, `config`); omit when the change is truly cross-cutting
- **subject** - imperative mood, lowercase, no trailing period, 72 characters or fewer
- **body** - optional; use it to explain _why_, not _what_; wrap at 72 characters

**Type prefixes**

| Prefix     | When to use                                                                                             |
| ---------- | ------------------------------------------------------------------------------------------------------- |
| `feat`     | A new feature or user-facing capability                                                                 |
| `fix`      | A bug fix that corrects incorrect behavior                                                              |
| `docs`     | Changes to documentation only (README, comments, guides)                                                |
| `refactor` | Code restructuring that does not change external behavior (renaming, extracting functions, simplifying) |
| `test`     | Adding, updating, or fixing tests without changing production code                                      |
| `chore`    | Maintenance tasks that don't affect source code or tests (dependency bumps, config tweaks, .gitignore)  |
| `ci`       | Changes to CI/CD configuration and scripts (GitHub Actions, workflows, pipelines)                       |
| `build`    | Changes to the build system or external dependencies (manifests, build scripts, justfile)               |
| `perf`     | A code change that improves performance without altering functionality                                  |
| `style`    | Formatting-only changes (whitespace, semicolons, linting) with no logic changes                         |
| `design`   | Changes to visual or UI design assets and layout                                                        |
| `revert`   | Reverts a previous commit (reference the reverted commit hash in the body)                              |
| `release`  | The version and changelog commit the Release workflow creates; never written by hand                    |

**Examples**

```
feat(sync): support skills source sub-directory selection
fix(github): url-encode git refs in API tarball endpoint
refactor(mcps): align mcps[] schema with skills[]
docs(config): document browser URL auto-rewriting for --config
```

### Pull Requests

- Fill out the pull request template completely
- Keep the pull request focused and scoped to one change set
- Ensure tests and checks pass before requesting review
- CI must be green before a pull request is merged
- Update documentation when behavior or interfaces change
- Respond to review feedback and keep the branch up to date with the target branch

Maintainers may ask for changes, additional tests, or scope adjustments before merging.
