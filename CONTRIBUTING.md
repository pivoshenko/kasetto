# Contributing

- [Contributing](#contributing)
  - [Reporting Bugs](#reporting-bugs)
    - [How to Submit a Bug Report](#how-to-submit-a-bug-report)
  - [Suggesting Enhancements](#suggesting-enhancements)
    - [How to Submit an Enhancement](#how-to-submit-an-enhancement)
  - [Code Contributions](#code-contributions)
    - [Local Development](#local-development)
    - [CI/CD](#cicd)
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

If the issue is intermittent, describe how often it happens and known triggers.
If the issue appeared after a change, mention the last known working version or commit if available.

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

This project needs rustup for the CLI, which installs the Rust 1.96.0 toolchain pinned in `rust-toolchain.toml` (with rustfmt and Clippy) on first use, and a Node.js 26 (pinned in `.node-version`) and pnpm toolchain for the `site/` app.
This project uses [`just`](https://github.com/casey/just) as its task runner. Run `just --list` for the full set; these are the ones you need day to day:

| Command | What it does |
| --- | --- |
| `install` | Runs `install-package` and `install-site` |
| `install-package` | Fetches the crate dependencies into the cargo cache |
| `install-site` | Installs the `site/` app's Node dependencies with pnpm |
| `format` | Runs `format-package` and `format-site` |
| `format-package` | Applies Clippy autofixes, then reformats the Rust sources in place |
| `format-site` | Applies Biome fixes and reformats the `site/` sources in place |
| `lint` | Runs `lint-package` and `lint-site` |
| `lint-package` | Checks Rust formatting, then lints every target with Clippy, failing on any warning |
| `lint-site` | Checks the `site/` sources for formatting, lint, and import order then type-checks them with `tsc`, without writing |
| `test` | Runs `test-package` and `test-site` |
| `test-package` | Runs the Rust test suite across the workspace |
| `test-site` | Runs the `site/` app's Vitest suite |
| `audit` | Runs `audit-package`, `audit-site`, `audit-leaks`, and `audit-workflows` |
| `audit-package` | Checks licences, advisories, and banned crates with cargo-deny |
| `audit-site` | Checks the `site/` app's Node dependencies for known vulnerabilities with pnpm |
| `audit-leaks` | Scans the git history for leaked secrets with betterleaks; known false positives are listed in `.betterleaksignore`, and a new one takes an inline `betterleaks:allow` comment; needs `betterleaks` (`brew install betterleaks`) |
| `audit-workflows` | Audits `.github/workflows` with zizmor and fails on any finding; needs `zizmor` (`brew install zizmor`) |
| `check` | Runs `lint`, `audit`, `test`, and `build` |
| `refresh` | Runs `install`, `update`, `format`, then `check` |
| `update` | Runs `update-package`, `update-site` |
| `update-package` | Bumps every `Cargo.toml` dependency to its latest release, breaking ones included, then refreshes the lockfile; needs `cargo-edit` (`cargo install cargo-edit`) |
| `update-site` | Upgrades the `site/` app's Node dependencies |
| `build` | Runs `build-package` and `build-site` |
| `build-package` | Builds the optimized release binaries |
| `build-site` | Builds the production bundle for the `site/` app |
| `run-dev-server` | Serves the `site/` app locally in development mode |
| `run-prod-server` | Builds the `site/` app, then serves the production build locally |
| `generate-config-docs` | Regenerates the example config in the README and docs, then reformats the affected site file |
| `generate-social-preview` | Rasterizes the social preview SVG into a 1280x640 PNG via `rsvg-convert` |
| `benchmark-sync` | Runs the cold-sync benchmark script |

1. Fork the repository and create a branch for your change
2. Set up the project with `just install`, then make your change
3. Run `just check` and fix anything it reports before opening a pull request

> [!IMPORTANT]
> Behavioral code changes should include or update tests.

### CI/CD

Workflows live in `.github/workflows`:

| Workflow | Trigger | What it does |
| --- | --- | --- |
| CI | Push to `main`, pull requests, `workflow_dispatch` | Four parallel jobs run on every trigger, all on `ubuntu-24.04-arm`: `ci-package` installs stable Rust with rustfmt and Clippy, which cargo swaps for the 1.96.0 toolchain pinned in `rust-toolchain.toml`, over a cached cargo registry, then installs, lints, audits, tests and builds the crate; `ci-site` sets up pnpm with the Node version pinned in `.node-version` (24), then installs, lints, audits, tests and builds the `site/` app; `ci-leaks` checks out the full history, installs just and the pinned betterleaks 1.10.1 release (its SHA-256 checked), then runs `just audit-leaks`; `ci-workflows` runs zizmor over `.github/workflows` with zizmorcore/zizmor-action; there is no separate audit job for the crate or the site: each part runs its audit recipe as a step right after linting (`just audit-package`, installing cargo-deny and run on the Linux leg only, and `just audit-site`) |
| Release | `workflow_dispatch` (optional `version` input) | Six chained jobs: `tag` (`ubuntu-24.04-arm`) resolves the next version from the commit history with git-cliff or from the optional input, bumps the version in `Cargo.toml` and the lockfile, regenerates `CHANGELOG.md`, then commits and pushes `main` with the `v<version>` tag, and hands the generated release notes to the `release` job as an artifact; `build` needs `tag`, adds each target to the pinned toolchain with `rustup target add` (the target installed on stable has no std for 1.96.0), and cross-compiles release binaries for six targets (`x86_64` and `aarch64` for `unknown-linux-gnu` on `ubuntu-latest`, `apple-darwin` on `macos-latest`, `pc-windows-msvc` on `windows-latest`), packaging `kasetto` and `kst` into a per-target `.tar.gz` or `.zip`; `release` needs `tag` and `build` and publishes the GitHub Release with those notes, every archive and a `checksums.txt`; then `publish-crates`, `update-homebrew` and `update-scoop` (all `ubuntu-24.04-arm`, each needing `tag` and `release`) publish the crate to Crates.io, push a refreshed `Formula/kasetto.rb` to `pivoshenko/homebrew-tap`, and push a refreshed `kasetto.json` to `pivoshenko/scoop-bucket` |
| Site | `workflow_dispatch` | Single `deploy` job on `ubuntu-latest`; deploys the `site/` app to Vercel production using the `VERCEL_TOKEN`, `VERCEL_ORG_ID` and `VERCEL_SITE_PROJECT_ID` secrets |

CI must be green before a pull request is merged.

### Branches

Branch names follow the pattern `<type>/<short-description>` using the same type prefixes as commits.
The description should be lowercase kebab-case, brief, and specific enough to identify the change at a glance.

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
- **scope** - the module, command, or area being changed (e.g. `sync`, `mcps`, `github`, `landing`, `config`); omit when the change is truly cross-cutting
- **subject** - imperative mood, lowercase, no trailing period, 72 characters or fewer
- **body** - optional; use it to explain *why*, not *what*; wrap at 72 characters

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
| `build`    | Changes to the build system or external dependencies (Cargo.toml, build scripts, Makefile)              |
| `perf`     | A code change that improves performance without altering functionality                                  |
| `style`    | Formatting-only changes (whitespace, semicolons, linting) with no logic changes                         |
| `design`   | Changes to visual or UI design assets and layout                                                        |
| `revert`   | Reverts a previous commit (reference the reverted commit hash in the body)                              |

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
- Update documentation when behavior or interfaces change
- Respond to review feedback and keep the branch up to date with the target branch

Maintainers may ask for changes, additional tests, or scope adjustments before merging.
