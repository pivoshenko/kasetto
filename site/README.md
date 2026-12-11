# Kasetto Site

The source of [kasetto.dev](https://kasetto.dev): the landing page and the documentation. It is a Next.js App Router site on React 19 with fumadocs, served by Vercel. What Kasetto does for its users is in the root [`README.md`](../README.md).

## Requirements

- Node.js, at the version pinned in `.node-version`
- pnpm, at the version pinned in `package.json`
- [`just`](https://github.com/casey/just)

## Commands

Run these inside `site/`, or from the repo root as `just site::<recipe>`. The root `just lint` and `just test` run both units.

| Command               | What it does                                           |
| --------------------- | ------------------------------------------------------ |
| `just install`        | Installs the dependencies with pnpm                    |
| `just run-dev-server` | Serves the site locally with hot reload                |
| `just format`         | Applies Biome fixes and reformats the sources in place |
| `just lint`           | Runs Biome, then type-checks with `tsc`                |
| `just test`           | Runs the Vitest suite                                  |
| `just audit`          | Checks the dependencies for known vulnerabilities      |
| `just update`         | Updates the dependencies                               |

## Layout

- `app/` - the routes, components, and styles, including `/changelog`, `/install`, `/install.ps1`, `/latest`, and `/stats`
- `content/docs/` - the documentation pages, ordered by `content/docs/meta.json`
- `lib/` - the GitHub, changelog, install-script, stats, palette, and brand-mark helpers

## Shipping

Vercel project `kasetto` skips git deploys on `main` (`vercel.json`). The Release Site workflow (`.github/workflows/release-site.yaml`) tags `site/v<version>`, adds a `[site <version>]` entry to the root `CHANGELOG.md`, then creates a GitHub release that is never marked Latest, so installed CLIs never take a site tag for their own. The Deploy Site workflow (`.github/workflows/deploy-site.yaml`) then deploys a released tag, the latest `site/v*` unless given a version, to Vercel production.

`/changelog` is the exception to tag deploys: it reads the root `CHANGELOG.md` from `main` and revalidates hourly, so a CLI release appears on the page within the hour without a site deploy.

## Further Reading

- [`AGENTS.md`](AGENTS.md) - the rules for changing the site
- [`../CONTRIBUTING.md`](../CONTRIBUTING.md) - branches, commits, CI, releases, and the pull request gate
