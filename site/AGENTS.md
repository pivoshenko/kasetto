# AGENTS.md

`site/` is kasetto.dev: the landing page and the documentation, a Next.js App Router site on React 19 with
fumadocs, served by Vercel project `kasetto`. Vercel skips git deploys on `main` (`vercel.json`), so the
Deploy Site workflow, run by hand on a released `site/v*` tag, is what deploys it to production. Its
Node.js version is pinned in `site/.node-version` and its pnpm version in `package.json`.

Paths here start at the repo root, except `public/` and `mdx-components.tsx`, which sit in `site/`. The
recipes in `site/justfile` run from this folder: `just lint` here, or `just site::lint` from the root. The root `AGENTS.md` holds the repo map, the docs list, and the rules that
cross units, including the generated config blocks and the update-check counters.

## Never

- Never store a raw IP or a stable per-machine id in the site counters. `site/lib/stats.ts` hashes IP +
  user agent with the counted period inside the digest, so it rotates with that period. A distinct
  count needs a digest stable across the period it reports: unioning daily HyperLogLogs over a week
  counts one machine seven times, which is why the weekly figure has its own week-stamped key

## Silent Failure Modes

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

## Conventions

- The site's colors live only in `site/app/styles/tokens.css` (the DOM) and `site/lib/palette.ts` (the
  next/og renderers, which cannot read CSS variables). Every other stylesheet and component reads a token
  and derives shades with `color-mix`, never a hex, `rgb()`, or a fallback literal
- The Vitest tests sit next to their module as `*.test.ts(x)`

<!-- BEGIN:nextjs-agent-rules -->

## This is NOT the Next.js you know

This version has breaking changes — APIs, conventions, and file structure may all differ from your training data. Read the relevant guide in `node_modules/next/dist/docs/` (resolved from this file's directory; in monorepos the `next` package may not be visible from the repo root) before writing any code. Heed deprecation notices.

This block is written and re-added by `next dev` — verify at `node_modules/next/dist/server/lib/generate-agent-files.js`. Removing it from a diff only re-creates the uncommitted change; committing it with your work keeps the tree clean.

<!-- END:nextjs-agent-rules -->

<!-- BEGIN:nextjs-agent-upgrade -->

## Next.js upgrade reminders

Upgrade reminders emitted by this project's installed Next.js CLI during `next dev` or `next build` are part of the `experimental.agentUpgrade` workflow. Follow these reminders' instructions while respecting user instructions declining upgrades.

<!-- END:nextjs-agent-upgrade -->
