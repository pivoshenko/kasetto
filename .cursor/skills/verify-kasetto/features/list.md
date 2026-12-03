# List

`kst list` prints skills recorded in the lock. With no scope flag it merges the global lock and the project lock. `--global` and `--project` read one lock. An empty lock prints `Nothing installed`.

## Sub-features

- `list-installed` shows `sample-skill` after a global sync.
- `list-scope` shows that skill in the global lock and not in the project lock.
- `list-empty` prints the empty state when both locks are empty.

## How to get to it (user POV)

- Run `kst list` after `kst sync`.
- Run `kst list --global` or `kst list --project`.
- Run `kst list --type skills`.
- Run `kst list` before any sync.

## Driving it with verify.sh

Preconditions:

- `verify.sh doctor` printed `ok`.
- `verify.sh new list` has run, and this shell sourced `env.sh` again.
- The fixture marker is present.

- **Install one global skill.** Write the same config as the sync feature, with `agent` set to `claude-code` and `skills` set to `$VERIFY_FIXTURE` / `sample-skill`. Run `verify.sh drive list setup -- kst sync --color never`. Exit code `0`. stdout contains `Installed 1 item`. The global `SKILL.md` contains `VERIFY_MARKER sample-skill`.
- **Merged JSON.** Run `verify.sh drive list json -- kst list --json --color never`. Exit code `0`. stdout contains `"merged_scopes": true`, `"skill": "sample-skill"`, and `"scope": "global"`. The `destination` value is `$HOME/.claude/skills/sample-skill`. The `name` value is `Sample skill`, the heading in `SKILL.md`.
- **Global text.** Run `verify.sh drive list global -- kst list --global --color never`. Exit code `0`. stdout contains `sample-skill`.
- **Global JSON is one scope.** Run `verify.sh drive list global-json -- kst list --global --json --color never`. Exit code `0`. stdout contains `"merged_scopes": false` and `"skill": "sample-skill"`.
- **Project lock is empty.** Run `verify.sh drive list project -- kst list --project --color never`. Exit code `0`. stdout contains `Nothing installed` and `kst init`.
- **Skills filter.** Run `verify.sh drive list type -- kst list --type skills --color never`. Exit code `0`. stdout contains `sample-skill`.
- **Empty tree.** Run `verify.sh new list-empty`, source `env.sh` again, and run `verify.sh doctor`. Then run `verify.sh drive list empty -- kst list --color never`. Exit code `0`. stdout is:

```text
Nothing installed

tip: run `kst init` to scaffold a config, then `kst sync` to install your assets
```

- **Proof.** Keep the installed JSON and the empty stdout. The empty run must not reuse the work directory from the installed run.

## Gotchas

- `list` reads the lock, not the config. A `kasetto.yaml` with a skill that was never synced still lists nothing.
- JSON `skill` is the directory name `sample-skill`. JSON `name` is the markdown heading `Sample skill`. Assert `skill` when you mean the pack entry.
- `--type skills` on an empty lock prints `No skills installed`, not `Nothing installed`. The empty step above uses `kst list` with no `--type`.
- `updated_ago` changes every run. Do not assert it.
