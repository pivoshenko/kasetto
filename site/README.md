# Kasetto Site

The source of [kasetto.dev](https://kasetto.dev): the landing page and the documentation. It is a [Next.js](https://github.com/vercel/next.js) App Router site on React 19 with fumadocs, served by Vercel. What Kasetto does for its users is in the root [`README.md`](../README.md).

## Layout

- `app/` - the routes, components, and styles, including `/changelog`. `next.config.mjs` redirects `/install`, `/install.ps1`, and `/latest` to `dl.kasetto.dev`
- `content/docs/` - the documentation pages, ordered by `content/docs/meta.json`
- `lib/` - the GitHub, changelog, palette, and brand-mark helpers

## Further Reading

- [`AGENTS.md`](AGENTS.md) - the rules for changing the site
- [`../CONTRIBUTING.md`](../CONTRIBUTING.md) - requirements, setup, the [`just`](https://github.com/casey/just) recipes, branches, commits, and the pull request gate
- [`../docs/deployment/ci_cd.md`](../docs/deployment/ci_cd.md) - CI, tags, releases, and the Deploy Site workflow
