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

The repository has two units, each with its own `justfile`, `AGENTS.md` and `README.md`: `cli/` is the Rust crate and `site/` the kasetto.dev Next.js app.
The CLI needs rustup, which installs the Rust 1.96.0 toolchain pinned in `cli/rust-toolchain.toml` (with rustfmt and Clippy) on first use, and the site needs Node.js 26 (pinned in `site/.node-version`) and pnpm.
This project uses [`just`](https://github.com/casey/just) as its task runner. Run a unit's recipe from the root as `just cli::<recipe>` or `just site::<recipe>`, or as `just <recipe>` inside that folder. Run `just --list` for the full set; these are the ones you need day to day:

| Command | What it does |
| --- | --- |
| `install` | Runs `cli::install` and `site::install` |
| `cli::install` | Fetches the crate dependencies into the cargo cache |
| `site::install` | Installs the site's Node dependencies with pnpm |
| `format` | Runs `cli::format` and `site::format` |
| `cli::format` | Applies Clippy autofixes, then reformats the Rust sources in place |
| `site::format` | Applies Biome fixes and reformats the site sources in place |
| `lint` | Runs `cli::lint` and `site::lint` |
| `cli::lint` | Checks Rust formatting, then lints every target with Clippy, failing on any warning |
| `site::lint` | Checks the site sources for formatting, lint, and import order then type-checks them with `tsc`, without writing |
| `test` | Runs `cli::test` and `site::test` |
| `cli::test` | Runs the Rust test suite |
| `site::test` | Runs the site's Vitest suite |
| `audit` | Runs `cli::audit`, `site::audit`, `audit-leaks`, and `audit-workflows` |
| `cli::audit` | Checks licences, advisories, and banned crates with cargo-deny |
| `site::audit` | Checks the site's Node dependencies for known vulnerabilities with pnpm |
| `audit-leaks` | Scans the git history for leaked secrets with betterleaks; known false positives are listed in `.betterleaksignore`, and a new one takes an inline `betterleaks:allow` comment; needs `betterleaks` (`brew install betterleaks`) |
| `audit-workflows` | Audits `.github/workflows` with zizmor and fails on any finding; needs `zizmor` (`brew install zizmor`) |
| `check` | Runs `lint`, `audit`, and `test` |
| `refresh` | Runs `install`, `update`, `format`, then `check` |
| `update` | Runs `cli::update` and `site::update` |
| `cli::update` | Refreshes `cli/Cargo.lock` to the newest versions the `Cargo.toml` requirements allow |
| `site::update` | Upgrades the site's Node dependencies |
| `site::run-dev-server` | Serves the site locally in development mode |

1. Fork the repository and create a branch for your change
2. Set up the project with `just install`, then make your change
3. Run `just check` and fix anything it reports before opening a pull request

> [!IMPORTANT]
> Behavioral code changes should include or update tests.

### CI/CD

Workflows live in `.github/workflows`:

| Workflow | Trigger | What it does |
| --- | --- | --- |
| CI | Push to `main`, pull requests, `workflow_dispatch` | Two repo-wide jobs on `ubuntu-26.04-arm`: `ci-leaks` checks out the full history, installs just and the pinned betterleaks 1.10.1 release (its SHA-256 checked), then runs `just audit-leaks`; `ci-workflows` runs zizmor over `.github/workflows` with zizmorcore/zizmor-action |
| CI CLI | Push to `main` and pull requests that touch `cli/**`, the root `justfile` or the workflow, `workflow_dispatch` | `ci-cli` runs on `ubuntu-26.04-arm`, `macos-26` and `windows-2025`: installs stable Rust with rustfmt and Clippy, which cargo swaps for the 1.96.0 toolchain pinned in `cli/rust-toolchain.toml`, over a cargo cache keyed on `cli/`, then runs `just cli::install`, `just cli::lint`, `just cli::audit` (cargo-deny, Linux leg only) and `just cli::test` |
| CI Site | Push to `main` and pull requests that touch `site/**`, the root `justfile` or the workflow, `workflow_dispatch` | `ci-site` runs on `ubuntu-26.04-arm`: sets up pnpm and the Node version pinned in `site/.node-version`, then runs `just site::install`, `just site::lint`, `just site::audit` and `just site::test` |
| Release CLI | `workflow_dispatch` (optional `version` input) | File `release-cli.yaml`, a name crates.io trusted publishing is registered against. `tag` calls Release Tag for the `cli` unit; `build` adds each target to the pinned toolchain from `cli/` with `rustup target add` (the target installed on stable has no std for 1.96.0), and cross-compiles release binaries in `cli/` for six targets (`x86_64` and `aarch64` for `unknown-linux-gnu` on `ubuntu-latest`, `apple-darwin` on `macos-latest`, `pc-windows-msvc` on `windows-latest`), packaging `kasetto` and `kst` into a per-target `.tar.gz` or `.zip`; `release` publishes the GitHub Release marked Latest with the notes, every archive and a `checksums.txt`; then `publish-crates` runs `cargo publish` from `cli/`, and `update-homebrew` and `update-scoop` push a refreshed `Formula/kasetto.rb` to `pivoshenko/homebrew-tap` and a refreshed `kasetto.json` to `pivoshenko/scoop-bucket`, both with `releases/download/v<version>/` URLs |
| Release Site | `workflow_dispatch` (optional `version` input) | `tag` calls Release Tag for the `site` unit; `release` creates the GitHub Release with `--latest=false`. It does not deploy, run Deploy Site for that |
| Deploy Site | `workflow_dispatch` (optional `version` input) | Resolves `site/v<version>`, or the highest `site/v*` tag when `version` is empty, and fails if it does not exist; checks out that tag and deploys it to Vercel production with `npx vercel deploy --prod` from the repository root, using the `VERCEL_TOKEN`, `VERCEL_ORG_ID` and `VERCEL_SITE_PROJECT_ID` secrets. Runs in its own `deploy-site` concurrency group, never from `main` |
| Release Tag | `workflow_call` from Release CLI and Release Site, file `_release-tag.yaml` | Checks out the tip of `main` rather than the dispatched commit, so a release queued behind the other unit's tags what is now on `main`; resolves the unit's next version with git-cliff from the commits under its folder, or takes the `version` input; fails if the tag already exists; for the CLI writes the version into `cli/Cargo.toml` and refreshes `cli/Cargo.lock`; prepends the unit's entry to `CHANGELOG.md`, commits `release(<unit>): v<version>`, pushes `main` and the tag, and hands the release notes to the caller as an artifact |

CI must be green before a pull request is merged.

#### Tags and Units

The CLI and the site release on their own. Each one has its own tags, its own GitHub Release and its own entries in the one root `CHANGELOG.md`, headed `[cli <version>]` or `[site <version>]` and generated by git-cliff from the commits under its folder. Both units also read `CHANGELOG.md` as part of their path, because git-cliff ignores a tag on a commit outside the path and a site release commit changes only that file. `cliff.toml` skips `release` commits, so one unit's release never shows up in the other's notes.

The CLI tags stay `v<version>` with no prefix, continuing the tags from before the split. Every installed copy reads GitHub's `releases/latest` and strips only the `v`, and the Homebrew, Scoop and install-script URLs are built on `releases/download/v<version>/`. The site tags `site/v<version>`, starting at `site/v1.0.0`, and its GitHub Release is never marked Latest. Both release workflows share the `release` concurrency group, so two releases never push to `main` at once.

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
- **scope** - the module, command, or area being changed (e.g. `sync`, `mcps`, `github`, `landing`, `config`); omit when the change is truly cross-cutting.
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
