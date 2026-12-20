# Clean

`kst clean` removes every asset Kasetto tracks for the scope - skills, MCP servers, commands, subagents, instructions and plugins - and resets the lock. The config file is kept, so `kst sync` restores everything.

## Sub-Features

- `clean-dry-run` lists what would go and writes nothing
- `clean-remove` removes every tracked asset and resets the lock
- `clean-keeps-user-content` leaves untracked files and text outside managed blocks alone
- `clean-restore` a following `sync` reinstalls everything

## How To Get To It (User POV)

- `kst clean`, `kst clean --dry-run`, `kst clean --json`, with `--project` / `--global` to pick the scope
- `kst self uninstall` runs the same teardown. The helper refuses it: report as not verified

## Driving It With kst-verify

Preconditions:

- Baseline sandbox after `$H run <run> sync -- sync` exited `0`
- Add a user file `<sandbox>/project/.claude/skills/mine/SKILL.md` and a line `User note` above the managed block in `<sandbox>/project/CLAUDE.md`, with plain shell under the sandbox path and before `pre-clean`, so the dry-run diff stays `identical`

- **Dry run.** Run `$H snapshot <run> pre-clean`, `$H run <run> clean-dry -- clean --dry-run`, `$H snapshot <run> post-clean-dry`, `$H diff <run> pre-clean post-clean-dry`. Exit `0`, stdout contains `Would remove 5 items`, diff `identical`
- **Clean.** Run `$H run <run> clean -- clean` then `$H snapshot <run> cleaned`. Exit `0`, `Removed 5 items`. `hello-verify`, `git/tidy.md` and `reviewer.md` are gone, `.mcp.json` parses to `{"mcpServers": {}}` (it is pretty-printed), `kasetto.lock` is `version: 4` with `skills: {}` and `assets: {}`, `kasetto.yaml` is unchanged
- **User content kept.** `project/.claude/skills/mine/SKILL.md` still exists and `project/CLAUDE.md` still contains `User note`, without the `kasetto:instruction` markers
- **Restore.** Run `$H run <run> resync -- sync`. Exit `0`, `5 added`, files back in place
- **Plugins too.** Run `$H run <run> add-plugin -- add @sandbox/market --plugin greeter`, then `$H run <run> clean-json-dry -- clean --dry-run --json`: exit `0`, every `*_removed` count is `1` including `plugins_removed`, and `"dry_run": true`. Then `$H run <run> clean-plugins -- clean`: exit `0`, `Removed 6 items`, `project/.claude/settings.json` is `{}`

## Gotchas

- With a config that fails to parse, `clean` exits `1` with `error: failed to parse config` and touches nothing (since #88). `Nothing to clean` with exit `0` there is a regression. An explicit `--project` or `--global` skips reading the config, so `clean --project` still removes everything and exits `0`
- Real clean deletes the runtime state file `home/.cache/kasetto/runtime/<hash>.json` and the audit cache, not the whole cache directory, so `doctor` loses its last sync report
- `clean` leaves emptied containers behind (`CLAUDE.md`, `.mcp.json`, `.claude/settings.json` as `{}`). Assert on their content, not on whether they exist
- After this journey `doctor` lists the user's `mine` skill as `! 1 untracked entry in managed paths`, an advisory row, and still says `healthy` with exit `0`. That is the documented contract: untracked entries never change the exit code
