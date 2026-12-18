# Changelog

All notable changes to this project will be documented in this file.

## [site 1.3.0] - 2026-12-18

### Bug fixes

- [sync] Lead the scope refusal with the fix for a global config
- [instructions] Count a block marker only when it stands alone on its line
- [sync] Name the missing scope when two configs share the global lock
- [sync] Refuse a default-scope sync that would prune the global install
- [source] Refuse a missing local source instead of selecting nothing
- [sync] Save the lock when a later sync step errors
- [instructions] Strip only orphan blocks under names the lock owns and skip fenced markers
- [instructions] Rewrite blocks the lock moved past and strip blocks it no longer owns

### Documentation

- [sync] Say a failed config's lock still records what it installed
- [sync] Say what a failed config's lock holds after a batch

### Features

- [sync] Sync several configs in one run, each with its own lock

## [cli 3.18.0] - 2026-12-18

### Bug fixes

- [sync] Lead the scope refusal with the fix for a global config
- [instructions] Count a block marker only when it stands alone on its line
- [sync] Guard each config in a batch by its own scope
- [sync] Stop a batch before syncing when a config has no agent
- [sync] Name the missing scope when two configs share the global lock
- [sync] Refuse a default-scope sync that would prune the global install
- [source] Refuse a missing local source instead of selecting nothing
- [sync] Save the lock when a later sync step errors
- [instructions] Strip only orphan blocks under names the lock owns and skip fenced markers
- [instructions] Rewrite blocks the lock moved past and strip blocks it no longer owns

### Documentation

- [sync] Say a failed config's lock still records what it installed

### Features

- [sync] Sync several configs in one run, each with its own lock

## [cli 3.17.0] - 2026-12-13

### Build

- [cli] Fail install when Cargo.lock is stale

### Features

- [update] Check for updates at dl.kasetto.dev with a platform user agent

## [site 1.2.0] - 2026-12-13

### Bug fixes

- [mcps] Resolve remote pack secrets only for listed references
- [source] Send host tokens only to their provider's hosts
- [source] Skip link entries when extracting archives

### Build

- [deps] Bump dependencies

### Documentation

- Standardize contributing, docs, tool links and badges
- Move developer commands to CONTRIBUTING and CI/CD detail to docs

### Features

- [site] Redirect the installers and update check to dl.kasetto.dev

## [cli 3.16.2] - 2026-12-12

### Bug fixes

- [mcps] Resolve remote pack secrets only for listed references
- [source] Send host tokens only to their provider's hosts
- [source] Skip link entries when extracting archives

### Build

- [deps] Bump dependencies

### Documentation

- Standardize contributing, docs, tool links and badges
- Move developer commands to CONTRIBUTING and CI/CD detail to docs

## [site 1.1.0] - 2026-12-11

### Documentation

- [site] Simplify the docs pages and drop the sync flow diagrams

### Features

- [site] Share a compact footer and tidy docs and changelog

### Miscellaneous

- [site] Remove unused favicon, logo and semibold font

## [site 1.0.1] - 2026-12-11

### Build

- Refresh dependencies
- Bump pnpm to 12.29.0

### Documentation

- Describe release-cli, _release-tag and deploy-site
- [changelog] Put scopes in square brackets

### Features

- [site] Add a changelog page built from the cli releases
- [site] Add a teto easter egg

## [cli 3.16.1] - 2026-12-11

### Build

- Refresh dependencies
- [deps] Bump serde to 1.0.230

### Documentation

- Describe release-cli, _release-tag and deploy-site
- [changelog] Put scopes in square brackets
- Give the cli and the site their own agents and readme files
- [changelog] Label each entry with its unit

### Refactor

- Move the crate into cli

## [site 1.0.0] - 2026-12-11

### Bug fixes

- [sync] Run codex against the home a lock entry recorded
- [sync] Judge codex loadability from its own marketplace copy
- [lock] Keep a plugin marketplace hash when kst lock repins its ref
- [sync] Let --locked install pinned local-path sources
- [site] Trust vercel client ip header for stats
- [subagents] Warn on lost tool arguments and refetch refs kst lock moved
- [sync] Keep plugin ownership safe across renames, bad input, and failed edits
- [site] Hide the ribbon's see-all link on narrow screens
- [site] Tidy the landing on phone widths
- [site] Keep the production opengraph image
- [site] Allow eval under the csp in development so client bundles load
- [site] Close the gap between the docs link and the nav rule
- [site] Centre the nav rule, tighten heading word gaps, ground the cassette shadow
- [site] Derive the docs-domain redirects from meta.json
- [site] Refuse to proxy a failed install script download
- [audit] Address review findings
- [stats] Count weekly uniques with a week-stamped digest
- [stats] Report an unreachable store as 503 instead of 500
- [http] Trust the system CA store for TLS-intercepting proxies
- [site] Redirect the whole docs host to the canonical apex
- [site] Restore og:image and per-page twitter cards on docs pages
- [site] Stop the hero terminal from reflowing the page
- [site] Use canonical www host in metadata and llms.txt
- [ci] Ignore unfixable image-size advisories in pnpm audit
- [agents] Point the codex preset at .agents/skills
- [cli] Keep the arrow glyph in output, docs, and comments
- [site] Add titles to svg assets for accessibility
- [site] Derive agents-grid preset count from list length
- [site] Align demo status column for longer instruction slugs
- [site] Override js-yaml and dompurify to patch transitive vulns
- [site] Move pnpm onlyBuiltDependencies to workspace file

### Build

- Add contact email to package.json author
- Drop unused package.json version fields
- [site] Bump fumadocs to 16.19.10
- [site] Rename vitest config to mts
- [site] Bump site dependencies
- [site] Upgrade to next 16, fumadocs 16 and tailwind 4
- [deps] Upgrade dependencies and mermaid to v12
- Standardize just recipes
- [deps] Update dependencies
- [site] Update dependencies and realign biome schema
- Update dependencies
- Update dependencies
- [site] Override nanoid to a patched version
- [deps] Override sharp to >=0.35.0 for libvips advisory
- [deps] Update dependencies
- [deps] Update dependencies
- [deps] Add next-themes
- [deps] Update dependencies

### CI/CD

- Fail the lint gate on formatting and import-order drift
- [site] Pin postcss>=8.5.10 to clear GHSA-qx2v-qp2m-jg93
- [site] AllowBuilds true for esbuild and sharp
- [site] Allowlist build scripts via pnpm-workspace.yaml
- [site] Declare packageManager and node engine in site package.json
- [release] Auto-generate changelog with git-cliff

### Design

- [site] Match the og image to the tiled wordmark
- [site] Square off the card frame corners
- [site] Draw the card frame solid at 4px
- [site] Match the og image to the social preview card
- [cli] Move sync status labels left of the asset name
- [site] Align table and block spacing with the prose rhythm
- [site] Drive docs page spacing from the layout gap
- [site] Tighten docs leading and page-action spacing
- [site] Tighten vertical rhythm across docs prose
- [site] Tighten spacing below docs headings
- [site] Tighten the gap under the docs page description
- Add Japanese-first logo pack and wire branding

### Documentation

- Give the cli and the site their own agents and readme files
- [changelog] Label each entry with its unit
- Tighten prose and fix stale lines in docs
- [plugins] Qualify codex ownership, upgrades and locked runs
- [plugins] Document codex as a plugin target
- Say commands rather than slash commands
- [site] Drop the site-wide meta description
- [site] Shorten the meta description
- Call MCP servers MCPs across the docs and site metadata
- Capitalize the Kasetto brand name in prose
- Show kst instead of kasetto in every command example
- Record the exit-code contract and the output conventions
- [configuration] Explain persisting a default remote config
- Fix heading case, em dashes, and wording in prose
- Standardize heading case, wording, and punctuation
- Use plain ASCII punctuation in README, docs, and site copy
- [secrets] Drop stale provider count in tagged-form intro
- [site] Tighten feature-tab copy
- [secrets] Document #json-key for gcp and az
- [secrets] Document aws, gcp, az, pass, and keychain sources
- [secrets] Flag that rotation requires --update
- [secrets] Document the KeePass (kp) secret source
- [secrets] Lowercase ${kst_…} grammar and env/crd source tags
- [secrets] Document op and vault external secret managers
- [secrets] Document ${KST_…} secret injection across README and site
- Correct inaccuracies found in a full docs audit
- Document source cache, sparse extraction, parallel fetch
- Document instructions as a first-class asset kind
- Showcase instructions in readme demo and hero terminal
- Use brew tap/trust/install for Homebrew instructions
- [site] Mirror sync -v run-length grouping in hero terminal
- [site] Align hero terminal with new uv-style sync output
- Align with cargo + uv CLI-only direction
- Document the lockfile contract
- Use namespaced command names in config examples
- [site] Rework feature cards, hero, and agent order
- Refine copy, terminology, and accuracy
- [site] Surface slash commands as third asset kind
- [site] Move backlinklog badge under footer social icons
- [site] Add backlinklog badge to footer

### Features

- [agent] Add grok support
- [lock] Pin every asset kind from source as a sync records it
- [site] Add daily and weekly series to stats endpoint
- [site] Retheme on the pivoshenko palette with the README wordmark hero
- [sync] Add subagents and Claude Code plugins
- [site] Rewrite the landing copy in plainer prose
- [site] Title the audit section as a security and audit layer
- [site] Retitle the audit and lock sections in plainer words
- [site] Retitle the secrets pane and drop its tag
- [site] Rule the docs link off from the repository block
- [site] Set the jump links apart from the agent ribbon
- [site] Move the docs link to the right of the nav
- [site] Send a content security policy
- [site] Keep the hero tagline on one line
- [site] Print MCPs on the cassette label
- [site] Set the jump links in title case with ampersands
- [site] Separate the jump links with vertical rules
- [site] Retitle the lock section around reproducibility
- [site] Retitle the sources section
- [site] Put audit before lock and name the jump links in full
- [site] Lay the vault roster out in two columns
- [site] Drop the CLI label from the vault roster
- [site] Enlarge the vault roster and move secrets under the forge section
- [site] Quiet the asset-kinds band to a dark pane with a label stripe
- [site] Print the asset kinds on a cassette-label band
- [site] Set asset kinds as an open legend row above the forge wall
- [site] Present asset kinds as plain cells without paths
- [site] Center the section jump links
- [site] Bring back the agent ribbon and add section jump links
- [site] Match hero buttons and pane heights, label private tokens and installers
- [site] Align the install section and pane heights with the feature rows
- [site] Pair the config with the sync terminal and group assets with forges
- [site] Pair each landing feature with a second visual, drop the bullets
- [site] Rework the landing with audit, secrets, and source walls
- [site] Rebrand the site around the cassette mark
- [site] Add security audit to the feature list
- [audit] Add deps.dev health signals for mcp packages
- [audit] Audit installed skills and mcp servers
- [stats] Count script installs and active installs
- [agent] Add MCP for Pi
- [source] Detect self-hosted gitea.* and forgejo.* hosts
- [lock] Pin inline MCP entries
- [mcps] Support inline MCP server definitions
- [sync] Add --update-local to re-resolve local-path sources
- [agent] Add pi support
- [cli] Show only the asset id in list rows
- [site] Make the site crawlable and add search-intent content
- [site] Serve docs pages as markdown for agents and LLMs
- Add zcode agent preset
- [doctor] Report untracked entries in managed install paths
- [site] Add secret-sources cards to the homepage
- [site] Add security headers, Analytics and Speed Insights
- [rules] Distribute agent rules across all agents
- [commands] Guard add --locked + split add/remove into separate demo screens
- [commands] Cargo/uv-style flags on add/remove/lock + two-scene demo
- [commands] Add cargo/uv-style add, remove, and lock subcommands
- [site] Show latest release next to stars and refresh og image
- [site] Replace fumadocs callout with kasetto-styled component
- [config] Prefer local kasetto.yaml over preferences source
- [site] Expand opengraph and twitter metadata
- [site] Add light theme with toggle
- [sync] Add slash commands as third asset kind
- [site] Align OG image with brand title and description
- [site] Refine link preview metadata and OG image typography
- [site] Add personal blog link to footer socials
- [site] Show favicon mark in top nav
- [cli] Notify when a new version is released
- [site] Show repo name and star count in topnav
- [site] Scroll cue, hero rebalance, unify warm accent to rust
- [site] Proper multi-column footer, polished navbar, wider hero demo
- [site] Typewriter command and per-row spinner in hero demo
- [site] Wire docs search, a11y polish, animated kst demo
- [site] Polish homepage hero and docs styling
- [site] Merge landing and docs into unified next.js site
- Bootstrap skills-manager MVP with sync engine, standards files, and landing page

### Miscellaneous

- Align gitignore with github/gitignore templates
- [site] Format the jump nav mask
- [assets] Rename social preview assets to kind-first names
- Repository housekeeping
- [site] Match the biome schema to the pinned CLI version
- Use apex url for the author blog link
- [deps] Update locked dependencies
- Update dependencies (cargo update, pnpm update)
- Update dependencies and migrate biome config
- [site] Reformat chip strip after fragment removal
- [site] Rename package to kasetto 1.0.0 and bump biome
- [site] Bump biome schema to 2.4.14
- [brand] Recolor logo Japanese subtitle to amber
- [brand] Align visual identity with cassette DNA
- [site] Disable vercel auto-deploy on push to main
- [docs] Remove mkdocs and finish migration to fumadocs
- Update chore files
- Remove Go migration leftovers and keep Rust-only docs

### Performance

- [site] Cache stats reads for an hour
- [site] Drop the unused archivo font and its stretch token
- [site] Bundle subsetted fonts for the og image

### Refactor

- Move the crate into cli
- [site] Drop comments that restate the code
- [site] Share one github client, stream nav stats, use next/link
- [assets] Name the social preview twins dark and light
- [site] Drop the cassette etymology line from the hero
- [site] Drop the secret-cards header bar
- [site] Drop redundant CLI label from secret cards, move above example
- Rename rules asset kind to instructions
- [site] Align palette and hero terminal mock with CLI
- [site] Drop theme toggle, commit to dark-only
- [site] Sort imports
- [site] Reorder footer socials and use globe icon
- Rename project from sukiru to kasetto
- Rename project, binary, and branding from sukiro to sukiru
- Rename project and CLI to sukiro

### Style

- [site] Sort imports
- Apply just format
- [site] Widen docs article column to 1120px
- [site] Drop explanatory comments from the seo changes
- Normalize unicode ellipsis to ASCII ... across docs, comments, and CLI help
- [site] Polish demo snippet, footer, and docs background
- [site] Swap Side B accent from rust to amber

### Testing

- [site] Add vitest suite

## [cli 3.16.0] - 2026-12-10

### Bug fixes

- [sync] Keep grok cleanup in step with other agents

### Documentation

- [verify-kasetto] Resync the feature map with the live cli
- [contributors] Add Grace Mejia

### Features

- [agent] Add grok support

### Testing

- [sync] Cover grok cleanup edge cases

## [cli 3.15.0] - 2026-12-08

### Build

- Add contact email to Cargo.toml author
- [just] Trim the justfile to the base recipe set
- [just] Scan git history for leaks with betterleaks
- Update cargo dependencies
- Update cargo dependencies

### CI/CD

- Add betterleaks secret scan job

### Design

- [assets] Drop the tagline from the social preview

### Documentation

- [readme] Shrink the social preview card
- Tighten prose and fix stale lines in docs
- Document the audit-leaks recipe

### Features

- [lock] Pin every asset kind from source as a sync records it

### Miscellaneous

- Match editorconfig blocks to the languages in the repo
- Track the verify-kasetto project skill
- Drop incompatible cargo upgrade from the update recipe
- Align gitignore with github/gitignore templates

### Testing

- [remove] Cover an add then remove round trip with no sync

## [cli 3.14.0] - 2026-12-03

### Bug fixes

- [sync] Run codex against the home a lock entry recorded
- [sync] Judge codex loadability from its own marketplace copy
- [lock] Keep a plugin marketplace hash when kst lock repins its ref
- [doctor] Say codex installs plugins during sync, not at session start
- [sync] Keep a plugin codex cannot load enabled for the other tools
- [sync] Retry codex installs that failed and re-add a lost marketplace
- [sync] Let --locked install pinned local-path sources
- [config] Fail instead of falling back to global scope on an unloadable config
- [doctor] Mark untracked entries advisory instead of failed
- [cli] Drop forced color from help so pipes and NO_COLOR get plain text
- [cli] Honor NO_COLOR in the add and remove --no-sync tips

### Documentation

- [plugins] Document codex as a plugin target

### Features

- [doctor] Treat codex as a global plugin target and check its drift
- [clean] Uninstall codex plugins and marketplaces kasetto added
- [sync] Install plugins in codex through its cli

### Refactor

- [model] Turn PluginTarget into an enum

### Testing

- [sync] Pin the real plugin hash in the codex --locked test
- [sync] Cover a sync after kst lock repins a marketplace ref
- [sync] Cover --locked install and drift for local sources
- [config] Cover resolve_scope with an unloadable default config

## [cli 3.13.3] - 2026-11-28

### Build

- [just] Audit the whole repository with zizmor
- [just] Add audit, refresh and site test recipes
- Add cargo-deny policy
- [deps] Bump rust dependencies
- Migrate to rust edition 2024 and tighten lints
- [deps] Bump url to 2.5.9 for RUSTSEC-2026-0592

### CI/CD

- Run release build steps under bash on every runner
- Harden workflows and add zizmor audit job

### Documentation

- Update toolchain, audit and ci notes

### Miscellaneous

- [skills] Remove kst-ai-assets-usage skill

## [cli 3.13.1] - 2026-11-20

### Build

- [justfile] Rename rust recipes to package parts
- [deps] Upgrade dependencies and mermaid to v12

### CI/CD

- Always run every part and standardize the release

## [cli 3.13.0] - 2026-11-15

### Bug fixes

- [subagents] Warn on lost tool arguments and refetch refs kst lock moved
- [sync] Keep plugin ownership safe across renames, bad input, and failed edits
- [justfile] Build the site before run-prod-server

### Build

- [justfile] Add an audit recipe for known dependency vulnerabilities
- [justfile] Build the whole cargo workspace
- Standardize just recipes
- [deps] Update dependencies

### Documentation

- [skills] Retheme kst-ai-assets-usage and document the excluded asset kinds
- Say run-prod-server builds the site first
- Describe the standardized recipes
- Say commands rather than slash commands

### Features

- [site] Retheme on the pivoshenko palette with the README wordmark hero
- [sync] Add subagents and Claude Code plugins

### Testing

- [plugins] Normalize the expected local marketplace path like the source
- [plugins] Compare the local marketplace path with the platform separator

## [cli 3.12.0] - 2026-10-28

### Bug fixes

- [audit] Address review findings
- [audit] Keep resolved secrets out of package lookups

### Documentation

- Make AGENTS.md the instruction file and drop CLAUDE.md
- Call MCP servers MCPs across the docs and site metadata

### Features

- [site] Rebrand the site around the cassette mark
- [audit] Add deps.dev health signals for mcp packages
- [audit] Audit installed skills and mcp servers

## [cli 3.11.0] - 2026-10-15

### Bug fixes

- [stats] Count weekly uniques with a week-stamped digest
- [update-check] Honor the opt-out for an already-cached notice

### CI/CD

- Fail the lint gate on formatting and import-order drift

### Documentation

- Drop comments that restate the code

### Features

- [stats] Count script installs and active installs

### Refactor

- [mcps] Extract sync_mcps phases into named helpers

### Style

- Apply just format

## [cli 3.10.2] - 2026-10-15

### Bug fixes

- [sync] Keep a dropped server another mcp pack still declares
- [sync] Prune servers dropped from an mcp pack
- [http] Trust the system CA store for TLS-intercepting proxies

## [cli 3.10.1] - 2026-10-15

### Features

- [agent] Add MCP for Pi
- [source] Detect self-hosted gitea.* and forgejo.* hosts

### Testing

- [source] Trim self-hosted gitea coverage to what the prefix rule changes

## [cli 3.10.0] - 2026-10-07

### Documentation

- [contributors] Add misha kolesnik

### Features

- [lock] Pin inline MCP entries
- [mcps] Support inline MCP server definitions

## [cli 3.9.2] - 2026-09-29

### Bug fixes

- [sync] Keep desired commands and instructions when a pack changes source
- [sync] Keep desired mcp servers when a pack changes source

### Documentation

- [readme] Shrink teto artwork to an inline icon
- [readme] Add kasane teto as a second name origin
- [contributors] List both of xavier's handles
- [contributors] Use the handle linked to the commit author
- [contributors] Add xavier francisco

### Features

- [sync] Add --update-local to re-resolve local-path sources

## [cli 3.9.1] - 2026-09-28

### Bug fixes

- [fsops] Normalize lock destination separators to slashes
- [fsops] Satisfy windows clippy in the copy path
- [fsops] Resolve the home dir from USERPROFILE on windows
- [fsops] Hash symlinks the same way copy resolves them

### CI/CD

- [rs] Run the suite on windows and macos

### Miscellaneous

- [justfile] Drop the .no-tests sentinel from test-rs

## [cli 3.9.0] - 2026-09-20

### Build

- [site] Update dependencies and realign biome schema
- Update dependencies
- Update dependencies

### CI/CD

- Drop label sync in favor of terraform
- Publish to crates.io via trusted publishing instead of a token

### Documentation

- Use absolute raw urls for social preview images
- [readme] Condense commands into a table and trim sections
- [skills] Align kst-ai-assets-usage trigger phrases with new name
- Rewrite CLAUDE.md from scratch
- Regenerate CLAUDE.md and add AGENTS.md
- [release] Drop trusted publishing header comments
- Add contributors list

### Features

- [skills] Add kst-usage asset telemetry skill

### Miscellaneous

- [assets] Rename social preview assets to kind-first names
- Repository housekeeping
- Symlink AGENTS.md to CLAUDE.md

### Refactor

- [skills] Rename kst-usage to kst-ai-assets-usage
- [justfile] Standardize recipe names and ordering

## [cli 3.8.0] - 2026-08-25

### Bug fixes

- [agent] Honor empty pi agent directory override

### Design

- [readme] Tile the wordmark blocks on the social preview

### Features

- [agent] Add pi support

### Miscellaneous

- [rust] Satisfy updated clippy lint

### Testing

- [mcps] Cover pi-only cleanup transition

## [cli 3.7.1] - 2026-08-21

### Design

- [readme] Hug the card frame to its content
- [readme] Balance the card's vertical margins
- [readme] Add a light-theme twin of the social preview card
- [readme] Drop the card background so it takes the github theme
- [site] Square off the card frame corners
- [site] Draw the card frame solid at 4px

### Documentation

- Capitalize the Kasetto brand name in prose
- Show kst instead of kasetto in every command example
- [readme] Scale the social preview card to 800px
- [readme] Lead with the social preview card
- Record the release version input and its bare form

### Refactor

- [assets] Match the rasterized card to its source name
- [assets] Name the social preview twins dark and light

## [cli 3.7.0] - 2026-08-16

### Bug fixes

- [cli] Gate the list empty state, clean tip, and sync report on the tty
- [cli] Keep the clean tree after the lock is reset
- [cli] Suppress the update notice on a failed run
- [cli] Let a resolved plain outrank an inherited CLICOLOR_FORCE
- [cli] Label locked_error rows like every other failure
- [cli] Render errors in the CLI's own palette and grammar
- [cli] Name the relative sub-dir in source sub-dir errors
- [ui] Align tree columns and keep right-column gutters

### Design

- [cli] Move sync status labels left of the asset name

### Documentation

- Record the exit-code contract and the output conventions
- Add pull request template
- Regenerate CLAUDE.md
- Document the module doc comment convention
- Normalize module and package doc comments
- [configuration] Explain persisting a default remote config
- Fix heading case, em dashes, and wording in prose
- Drop trailing periods from inline code comments
- Standardize heading case, wording, and punctuation

### Features

- [cli] Exit non-zero when a command reports problems
- [cli] Show only the asset id in list rows
- [cli] Add a broken chip to the sync summary strip
- [site] Make the site crawlable and add search-intent content
- [site] Serve docs pages as markdown for agents and LLMs

### Miscellaneous

- Ignore the local kasetto.yaml
- [deps] Update locked dependencies
- Update dependencies (cargo update, pnpm update)
- Update dependencies and migrate biome config

### Style

- [cli] Grey the init step numbers
- [cli] Always set a tip off with a blank line
- [cli] Grey the doctor panel values
- [cli] One space between a label and its trailing value
- [cli] Give every command the same section and row grammar

### Testing

- [commands] Drop redundant cleanup comment

## [cli 3.6.2] - 2026-08-04

### Bug fixes

- [agents] Point the codex preset at .agents/skills
- [cli] Count every asset kind in lock and uninstall summaries
- [sync] Name every failed asset, not just skills
- [cli] Correct stale claims in output and module docs
- [cli] Describe all four asset kinds in help and diagnostics
- [cli] Keep the arrow glyph in output, docs, and comments
- [cli] Normalize terminal output and help text to plain ASCII

### Documentation

- Use plain ASCII punctuation in README, docs, and site copy

## [cli 3.6.1] - 2026-08-04

### Bug fixes

- [cli] Align short about line with the actual scope

### Build

- [deps] Update dependencies
- [deps] Update dependencies

### Miscellaneous

- Add editorconfig

## [cli 3.6.0] - 2026-07-17

### Build

- Bump crossbeam-epoch to 0.9.20 for RUSTSEC-2026-0204

### Features

- Add zcode agent preset

## [cli 3.5.0] - 2026-06-28

### Bug fixes

- [deps] Bump quinn-proto to 0.11.15 for RUSTSEC-2026-0185
- [lock] Record every skill destination in the lock rebuild
- [sync] Track every skill destination to stop multi-agent data loss
- [secrets] Scope --update rotation per file, not per source

### Documentation

- [readme] List secret managers and broaden positioning
- [lock] Note the comma-in-path limitation of the destination CSV
- [secrets] Document #json-key for gcp and az
- [secrets] Document aws, gcp, az, pass, and keychain sources
- [secrets] Flag that rotation requires --update
- [secrets] Document the KeePass (kp) secret source
- [secrets] Lowercase ${kst_…} grammar and env/crd source tags
- [secrets] Document op and vault external secret managers
- [secrets] Document ${KST_…} secret injection across README and site

### Features

- [doctor] Report untracked entries in managed install paths
- [secrets] Support #json-key extraction for gcp and az
- [secrets] Add aws, gcp, az, pass, and keychain sources
- [secrets] Harden injection per design review
- [secrets] Resolve ${kst:kp:…} via the KeePassXC CLI
- [secrets] Lowercase sentinel and explicit env/crd source tags
- [secrets] Resolve ${KST:op:…} and ${KST:vault:…} via the op/vault CLIs
- [secrets] Inject ${KST_…} placeholders into MCP configs at sync time

### Refactor

- Dedup path-set helpers and share MCP JSON object parsing
- [secrets] Derive vault_path_field from split_field
- [sync] Extract classify_mcp_file from sync_mcps
- [sync] Bundle per-skill install args into SkillJob

### Style

- Normalize unicode ellipsis to ASCII ... across docs, comments, and CLI help
- Collapse single-line use import in sync/skills

## [cli 3.4.0] - 2026-06-21

### Bug fixes

- [commands] Resolve commands from source_root, not cleanup_dir
- [cache] Fall back to direct extract when the cache dir is unwritable
- [mcps] Resolve MCP files from source_root, not cleanup_dir

### Documentation

- Correct inaccuracies found in a full docs audit
- Document source cache, sparse extraction, parallel fetch

### Performance

- Sparse-extract sub-dir sources and stream archive bodies
- Download source archives in parallel during skill sync
- Cache extracted source trees for immutable refs

### Bench

- Add hyperfine cold-sync benchmark

## [cli 3.3.1] - 2026-06-18

### Bug fixes

- [instructions] Honor sub-dir, prune targetless reconfig, normalize extension names

## [cli 3.3.0] - 2026-06-18

### Bug fixes

- [site] Align demo status column for longer instruction slugs

### Documentation

- Document instructions as a first-class asset kind
- Showcase instructions in readme demo and hero terminal
- Use brew tap/trust/install for Homebrew instructions

### Features

- [rules] Distribute agent rules across all agents

### Refactor

- Rename rules asset kind to instructions

## [cli 3.2.0] - 2026-06-12

### Bug fixes

- [fsops] Preserve file permissions in copy_file
- [update-notifier] Propagate cache serialization errors
- [fsops] Make wildcard skill selection deterministic
- [fsops] Expand only a leading tilde in resolve_path

### CI/CD

- Fix action versions and test recipe failures
- Drop hashFiles guard; move .no-tests sentinel handling into justfile
- Flatten to one job per language
- Bump action versions to latest major
- Standardize workflow to per-language parallel pipelines on ubuntu-24.04-arm

### Documentation

- Refresh CLAUDE.md for current justfile + CI shape

### Performance

- [sync] Hash each skill destination once per run
- Drop redundant clones and allocations

### Refactor

- [sync] Add skill_key helper for lock keys
- [fsops] Rename now_iso to now_unix_str
- [mcps] Drop dead quote-trim on codex env values

### Testing

- Share one race-free temp_dir helper across modules

## [cli 3.1.0] - 2026-06-04

### Bug fixes

- [commands] Match remove by sub-dir from deep browse URLs

### CI/CD

- Rename Deploy Site workflow to Site
- Drop manual site deploy workflow and rename labels workflow

### Documentation

- [assets] Tighten social preview centering
- [assets] Drop terminal chrome from social preview, center wordmark
- [assets] Restore ascii wordmark in social preview, use jetbrains mono
- [assets] Redesign social preview with clean wordmark
- [readme] Color inline status words (updated/added/removed) in demo svg
- [readme] Bust camo cache for demo svg
- [readme] Reflow demo svg into two columns for shorter full-width display
- [readme] Scale demo svg to 50% width, centered
- [readme] Shrink demo svg further (376h, 12px font, 11px rows)
- [readme] Compress demo svg vertically, restore full width
- [readme] Shrink demo svg to 720px and center
- [readme] Split about-the-name into its own paragraph
- [readme] Drop resolving spinner, move name blurb below demo
- [readme] Compress demo svg vertically
- [readme] Add resolving spinner, rename to demo.svg, span full width
- [readme] Fix mock totals and hoist the demo above why-kasetto
- [readme] Swap static mock for animated svg
- [readme] Mirror the site's sync output mock

### Features

- [commands] Guard add --locked + split add/remove into separate demo screens
- [commands] Cargo/uv-style flags on add/remove/lock + two-scene demo
- [commands] Add cargo/uv-style add, remove, and lock subcommands

### Reverts

- [readme] Drop two-column demo layout, restore single column

## [cli 3.0.0] - 2026-06-01

### Bug fixes

- [sync] Refetch when the configured ref or branch changes
- [sync] Defer stale-removal when any source failed
- [lock] Stamp current schema version when saving

### Build

- Drop crossterm dependency and TUI scaffolding
- [deps] Update cargo lockfile

### CI/CD

- Point pnpm/action-setup at site/package.json
- Split workflow into rs and next jobs with audit

### Documentation

- Align with cargo + uv CLI-only direction
- Sync CLAUDE.md with justfile and ci updates
- [github] Simplify pull request template
- [ci] Document required secrets at top of workflow files
- Document the lockfile contract

### Features

- [ui] Add eprint_warn and eprint_error stderr prefixes
- [sync] Plumb -v / -vv verbosity levels through sync
- [ui] Add tip: prefix helper and use in empty kst list
- [cli] Add --color flag and deprecate --plain
- [sync] Uv-style past-tense summary with elapsed timing
- [cli] Count-action -q and -v for verbosity granularity
- [config] Prefer local kasetto.yaml over preferences source
- [sync] Make kasetto.lock authoritative with --update and --locked
- [lock] Make kasetto.lock portable and commit-friendly

### Miscellaneous

- [github] Remove issue templates
- [justfile] Rename site recipes to next and add install/audit

### Refactor

- [cli] Unify section header grammar across commands
- [src] Consolidate sync cleanup, split fsops, drop dead code
- [cli] Reduce palette to 7 semantic roles, standardize verb headers
- [init] Tighten next-steps prose
- [clean] Adopt sync's glyph + summary pattern
- [list] Short source URLs and unify with sync formatting
- [sync] Run-length-group source URL on per-row labels
- [sync] Drop per-row green verb, color glyph only
- [doctor] Bold-aligned panels and grouped sections
- [colors] Drop popil truecolor for operational ANSI 16-color
- [output] Drop ✓/✗ symbols for uv-style past-tense lines
- [output] Adopt uv prefixes for errors and field labels
- [sync] Drop status-chip backgrounds for uv prefix glyphs
- [colors] Centralize color-stdout gating in ui
- [colors] Adopt popil palette as kasetto's color anchor
- [cli] Show banner only on help and init
- [list] Replace interactive browser with uv-style tables
- [cli] Drop interactive home screen for bare invocation
- Apply formatter to sync modules
- Tighten clippy lints, drop dead code, document internals

## [cli 2.12.0] - 2026-05-25

### Build

- [deps] Update dependencies

### Documentation

- Use namespaced command names in config examples
- Refine copy, terminology, and accuracy
- Reorder readme badges
- Add backlinklog badge and tweak rust badge color
- Describe github workflows in CLAUDE.md

### Features

- [site] Add single-source config example sync
- [sync] Add slash commands as third asset kind

## [cli 2.11.0] - 2026-05-19

### Features

- [tui] Tint banner subtitle amber and drop star animation

### Performance

- [tui] Redraw home and list browser on events only

## [cli 2.10.0] - 2026-05-18

### Bug fixes

- [tui] Drop amber tint from banner subtitle

### Documentation

- Capitalize Skills in tagline
- Streamline README install and getting started
- Simplify README for landing-page shape

### Refactor

- [list] Inline tab counts and drop separate header row

## [cli 2.9.1] - 2026-05-12

### Bug fixes

- [tui] Paint banner Japanese subtitle in amber Side B

### Documentation

- Remove demo tapes
- [demo] Add hero demo tape and screen-recording script
- Link readme logo to kasetto.dev

### Miscellaneous

- [tests] Silence field-reassign and useless-vec clippy lints
- [brand] Recolor logo Japanese subtitle to amber
- Update name of demo scripts
- [brand] Align visual identity with cassette DNA
- [gitignore] Ignore macos .ds_store files and local .claude/ config

### Refactor

- [list] Extract draw_tab_content to dedupe tab arms
- [list] Split run into load and print helpers
- [clean] Split run into removal and report helpers
- [tui] Drop unused crossterm SUCCESS and WARNING consts
- [tui] Migrate palette to brand RGB and add Side B accent

## [cli 2.9.0] - 2026-05-10

### Features

- [cli] Notify when a new version is released

## [cli 2.8.1] - 2026-05-10

### Bug fixes

- Update keywords
- [site] Allow site directory in vercel deployment

### Documentation

- Document the site subproject in claude.md

### Features

- [site] Scroll cue, hero rebalance, unify warm accent to rust
- [site] Merge landing and docs into unified next.js site

### Miscellaneous

- Remove stale example
- [ci] Rename vercel project secret variable
- [docs] Remove mkdocs and finish migration to fumadocs

## [cli 2.7.0] - 2026-05-09

### Documentation

- Expand example config with real-world skill packs
- Remove roadmap section

### Features

- [config] Add extends for config inheritance

## [cli 2.6.1] - 2026-05-07

### Bug fixes

- [sync] Resolve skill path relative to source root
- [docs] Fix uv venv build command for Vercel
- [docs] Pin Python 3.12 for Vercel build

### Documentation

- Add real-world config example link

## [cli 2.6.0] - 2026-05-04

### Bug fixes

- [landing] Shorten etymology line
- [landing] Mention mcp sources in etymology line
- [landing] Version badge inherits text color
- [landing] Version badge same amber as star count
- [landing] Use accent purple for version badge
- [landing] Vertically align version and star count in action label
- [landing] Show version after stars, match label font size
- [landing] Softer warm off-white light mode palette

### Build

- Update dev dependencies

### Documentation

- Remove --yes and MCP confirmation gate references
- [readme] Reformat tables; update etymology wording
- Mention MCP sources in name etymology

### Features

- [sync] Remove MCP confirmation prompt
- [sync] Add --force flag and surface skipped MCPs
- [landing] Add name etymology under tagline
- [landing] Show latest release version next to GitHub row

### Miscellaneous

- [justfile] Add update-next, update-docs, split update into sub-recipes

### Refactor

- [sync] Remove --force flag

### Style

- [landing] Apply formatter line wrap

## [cli 2.5.1] - 2026-05-04

### Bug fixes

- [landing] Add type=button; fix biome suppression for theme script
- [landing] Prevent theme icon flash on light-mode; trim trailing blank line
- [mcps] Stale mcp/ hint, extension check, init template, mcp/-rename warning

### CI/CD

- Run landing deploy from repo root; rootDirectory handled by Vercel project settings
- Add manual landing deploy workflow
- Simplify docs deploy — let Vercel build from docs/ via vercel.json
- Use venv instead of --system to avoid permission denied on runner
- Add --break-system-packages for uv on ubuntu-latest
- Update job names
- Update job names
- Move VERCEL_TOKEN to env block to prevent argv leak (bug_007)

### Documentation

- Add missing mcps: field to Quick Start MCP example (bug_017)

## [cli 2.5.0] - 2026-05-03

### Bug fixes

- [mcps] Report broken entries individually; reject non-'*' wildcards
- [tests] Serialize env-var-touching tests with a mutex to prevent races
- [tests] Fix without-token test assertions and add env var cleanup
- [github] Url-encode git refs in API tarball endpoint
- [tests] Update github archive URL assertions to match API endpoint
- [github] Use API endpoint for private repo archive downloads
- [github] Url-encode git refs in API tarball endpoint
- [github] Use API endpoint for private repo archive downloads
- [config] Clean up rebase conflict resolution

### CI/CD

- Add manual docs deploy workflow; disable Vercel auto-deploy

### Documentation

- [contributing] Add branch naming and expand commit message standards
- Add Mermaid sync-flow diagram page; fix MkDocs setup
- Update all prose docs for new mcps[] schema

### Features

- [landing] Add dark/light theme toggle; refresh code block and grid bg
- [cli] Add config source management commands (#26)
- [search] Add SkillsMP marketplace search command
- [config] Support remote preset configs
- [config] Support reusable skill presets

### Refactor

- [mcps] Align mcps[] schema with skills[] — drop path: field

### Reverts

- Roll back to ab457a1 (before config presets and search features)

### Style

- Run formatters

## [cli 2.4.0] - 2026-04-26

### Documentation

- [config] Document browser URL auto-rewriting for --config

### Features

- [config] Rewrite browser URLs to raw content for --config

## [cli 2.3.0] - 2026-04-23

### Bug fixes

- [sync] Harden skill discovery
- [sync] Follow symlinked directories in skill copy
- [sync] Discover root-level skill packs

### Documentation

- [sync] Document root skill and sub-dir discovery
- [roadmap] Add library crate extraction
- Soften dark theme text colors to match landing page palette
- Use full banner logo in header and link to landing page
- Replace landing page with quick start as docs index
- [roadmap] Add audit command and smart URL rewriting

### Features

- [sync] Support skills source sub-dir selection
- [security] Add self-update checksum verification and MCP approval gate

## [cli 2.1.0] - 2026-04-19

### Bug fixes

- [lint] Use sort_by_key instead of sort_by for clippy 1.95 compatibility

### CI/CD

- Move site_dir outside docs_dir to fix mkdocs nested build error
- Set docs_dir to current directory in mkdocs.yml
- Correct custom_dir path in mkdocs.yml
- Use uv pip install --system for mkdocs build on Vercel
- Scope lint and build steps to Rust-only recipes
- Extend list of commands
- Add .gitignore

### Documentation

- Update startup routing diagram after root-level sync flag removal
- Update Vercel config
- Unify install URLs and fix doc alignment
- Extend "Why Kasetto" section
- Add landing page

### Features

- [config] Add KASETTO_CONFIG env var, preferences file, and rename global config
- [init] Add --global config scaffold option
- [config] Add global default config fallback

### Refactor

- [cli] Remove root-level sync flags, always show TUI on bare kst
- Run linters

### Style

- Run formatters

### Testing

- [config] Add unit tests for config resolution priority logic

## [cli 2.0.1] - 2026-04-06

### Miscellaneous

- Rebrand description and bump version to 2.0.1

## [cli 2.0.0] - 2026-04-06

### Build

- Update dev dependencies
- Update dependencies

### Documentation

- Update sections
- Update notes
- Update descriptions
- Add icons into cards
- Add authentication, skill format, multi-agent, and git host docs
- Update documentation to match current codebase

### Features

- Add init, clean, uninstall, completions commands and MCP support

### Miscellaneous

- [deps] Bump unicode-width from 0.1.14 to 0.2.2
- [deps] Bump actions/download-artifact from 4 to 8
- [deps] Bump actions/upload-artifact from 4 to 7

### Refactor

- Run linters
- Update flags
- Align Home and List TUIs
- Rename config example

### Style

- Run formatters
- Run formatters

## [cli 1.2.1] - 2026-03-20

### Documentation

- Add usage descriptions for each commit prefix in contribution guidelines

### Performance

- Use mimalloc, fat LTO, streaming I/O, and SQLite tuning

## [cli 1.2.0] - 2026-03-20

### Features

- Add Windows builds and Scoop distribution

## [cli 1.1.0] - 2026-03-20

### Bug fixes

- [ci] Add git-cliff binary to PATH after installation
- [ci] Install git-cliff binary for release workflow
- [install] Match archive naming to release artifacts
- Resolve clippy collapsible-if warnings

### CI/CD

- [labels] Add workflow_dispatch trigger

### Documentation

- Add Vercel deployment config and rename Manifest-backed to Traceable
- Add mkdocs-material documentation site
- Cleanup

### Features

- Add shell completions and auto version bumping

### Style

- [ci] Capitalize step names in workflows

## [cli 1.0.0] - 2026-03-19

### Bug fixes

- [ci] Tag even when version already matches Cargo.toml
- [branding] Center ASCII logo within border
- Correct Japanese branding to スキル

### CI/CD

- Combine tag and release into single workflow, fix formatting
- Add tag workflow for version releases
- Fix release workflow and enable CI on push
- [release] Auto-generate changelog with git-cliff
- Disable automatic workflow triggers

### Design

- Update logo subtitle to KASETTO
- Update logo subtitle to SUKIRU
- Enlarge Japanese logo accent and tighten edge alignment
- Center branding and add colorful logo variants
- Add Japanese-first logo pack and wire branding

### Documentation

- [readme] Fix license badge and clarify Vercel Skills comparison
- [readme] Humanize copy and reorder sections
- Align rust badge styling with license badge
- Make rust stable badge green
- Reorder badges in requested order
- Align short description with Rust-first positioning
- Add flat-style badges to README

### Features

- Add self-update command, install scripts, icon, and rewrite README
- [branding] Replace logo
- [branding] Replace logo with ascii banner mark
- [cli] Add interactive startup flow
- [cli] Revamp sync/list ui and add doctor diagnostics
- [cli] Add kst alias and themed banner
- Add premium animated sync UX with plain and verbose modes
- Support remote config URLs for sync and hooks
- Add sukiro startup banner with Japanese label
- Add session-start hook installer for Claude and Cursor
- Bootstrap skills-manager MVP with sync engine, standards files, and landing page

### Miscellaneous

- Update version to 1.0.0 and improve spinner feedback
- Update chore files
- [deps] Bump actions/checkout from 4 to 6
- Remove Go migration leftovers and keep Rust-only docs
- Productionize repo with CI/CD, Homebrew formula, and governance docs

### Refactor

- [commands] Split sync list doctor into modules
- Rename project from sukiru to kasetto
- Rename project, binary, and branding from sukiro to sukiru
- Migrate sukiro core from Go to Rust
- Rename project and CLI to sukiro

### Testing

- [core] Expand coverage for fsops profile and ui

