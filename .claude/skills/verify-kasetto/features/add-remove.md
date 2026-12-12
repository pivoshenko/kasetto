# Add and Remove

`kst add <source>` appends a source to `kasetto.yaml` and syncs it in. `kst remove <source>` (alias `rm`) drops the source from the config and prunes the assets it provided. Both edit the YAML at the line level, so the user's comments and key order survive.

## Sub-Features

- `add-sync` adds a source with named assets and installs them
- `add-no-sync` edits the config only
- `add-dry-run` previews the edit and writes nothing
- `remove-prune` removes a source and its installed assets
- `remove-dry-run` previews the removal and writes nothing
- `edit-preserves-comments` keeps comments and key order in `kasetto.yaml`, including comments inside a section
- `remove-json` prints the config edit as JSON

## How To Get To It (User POV)

- `kst add <path-or-url> --skill <name>` (also `--command`, `--mcp`, `--instruction`, `--agent`, `--plugin`, each repeatable, `"*"` for all)
- `kst add <path> --sub-dir <dir>` works against a local path (`add @sandbox --sub-dir extra --skill extra-verify`)
- `kst add <url>@<ref>`, `--ref`, `--branch` pin a remote fetch. The fetch is not drivable offline: report it as not verified. With a local path the pin is still written to the config (`add @sandbox/extra --skill extra-verify --ref v1 --no-sync` adds `ref: v1`), a following `sync` installs from the local path regardless, and `remove @sandbox/extra --ref v1` picks that entry while `--ref v2` exits `1` with `not found in any list`
- `kst remove <path-or-url>` or `kst rm <path-or-url>`, with the same kind flags to drop single names, plus `--no-sync`, `--dry-run`, `--json`, and `--ref` / `--branch` / `--sub-dir` to pick one of several entries for the same source
- Not driven by this map, report as not verified: `add --json`, `add --no-verify`, `--config`, `--project` / `--global`, `--locked` on `remove` (see `lock.md`), `-q`, `--color`

## Driving It With kst-verify

Preconditions:

- Baseline sandbox after `$H run <run> sync -- sync` exited `0`
- Add a comment line `# keep me` at the top of `<sandbox>/project/kasetto.yaml` before the first step

- **Dry add.** Run `$H snapshot <run> pre-add`, `$H run <run> add-dry -- add @sandbox/extra --skill extra-verify --dry-run`, `$H snapshot <run> post-add-dry`, `$H diff <run> pre-add post-add-dry`. Exit `0`, stdout `Would add <sandbox>/extra to skills`, diff `identical`
- **Add and sync.** Run `$H run <run> add -- add @sandbox/extra --skill extra-verify`. Exit `0`, report shows `+ added     extra-verify` under `<sandbox>/extra`. `project/.claude/skills/extra-verify/SKILL.md` exists, `kasetto.yaml` has a new `skills:` entry for `@sandbox/extra` and still starts with `# keep me`
- **Remove.** Run `$H run <run> remove -- remove @sandbox/extra`. Exit `0`, report shows `removed   extra-verify` on the `extra-verify` line. `project/.claude/skills/extra-verify` is gone, `hello-verify` is still installed, the lock has no `extra-verify`, `kasetto.yaml` no longer names `@sandbox/extra` and still starts with `# keep me`
- **Add without sync.** Run `$H run <run> add-nosync -- add @sandbox/extra --skill extra-verify --no-sync`. Exit `0`, the config gains the entry, `project/.claude/skills/extra-verify` does not exist
- **Dry remove.** Run `$H snapshot <run> pre-rm`, `$H run <run> rm-dry -- rm @sandbox/extra --dry-run`, `$H snapshot <run> post-rm-dry`, `$H diff <run> pre-rm post-rm-dry`. Exit `0`, stdout `Would remove <sandbox>/extra from skills`, diff `identical`
- **Remove as JSON.** Run `$H run <run> rm-json -- remove @sandbox/extra --no-sync --json`. Exit `0`, stdout is JSON with `"action": "removed"` and one item in `"section": "skills"`
- **Comments inside a section.** Write a config whose `skills:` section ends with an indented comment, a blank line and a top-level comment before `commands:`, copy it aside, then `add @sandbox/extra --skill extra-verify --no-sync` and `remove @sandbox/extra --no-sync`. Exit `0` both times and the config is byte-identical to the copy

## Gotchas

- Always name the asset (`--skill extra-verify`) so the journey states exactly what it expects to land
- Blank and comment lines trailing an item belong to what follows it, so `add` inserts above them and `remove` keeps them. A removal that deletes them is a regression. The `# keep me` line at the top of the file sits outside every section and cannot catch this: the Comments inside a section step does
- `add --dry-run` returns before it checks the named assets exist: `--skill bogus --dry-run` exits `0`. A dry add proves nothing about names
- The duplicate check runs before the dry-run return, so `add --dry-run` of a source already listed exits `1` too, even with a bogus `--skill`
- Adding a source that is already listed exits `1` with ``is already in `skills:`; edit it directly or `kst remove` it first``. Run steps in order: re-running an add needs the remove in between
- `@sandbox` is expanded before kst sees it, so the config and the evidence `.out` files hold the absolute sandbox path. Only the screen copy shows `<sandbox>`
- `remove` matches the source string exactly. `remove @sandbox/extra/` (trailing slash) exits `1` with stderr starting ``error: `<path>/` not found in any list``
- `remove --skill <name>` cannot drop one name from a wildcard entry. Every baseline `@sandbox/pack` entry is `"*"`, so `remove @sandbox/pack --skill hello-verify --no-sync` exits `1` with ``uses a wildcard in `skills:`; remove the whole entry with `--skill "*"` ``. Drop single names only from an entry that lists them
- The `--no-sync` tip must carry no ANSI bytes in a pipe or under `NO_COLOR` (fixed in #88). Escape bytes in `NNN-add-nosync.out` are a regression
- After `add --no-sync`, the lock is stale: `lock --check` fails until `kst lock` or `kst sync` (see `lock.md`)
