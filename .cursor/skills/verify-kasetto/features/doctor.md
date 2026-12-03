# Doctor

`kst doctor` reports the version, the scope, the lock path, and whether every locked skill is on disk. Exit 0 means no failed assets and no missing locked skills. It does not mean a skill is installed. An empty lock is healthy.

## Sub-features

- `doctor-installed` describes the global sample skill after sync.
- `doctor-empty` describes a root with no lock entries.
- `doctor-alias` reports the same version from `kst` and `kasetto`.

## How to get to it (user POV)

- Run `kst doctor`.
- Run `kst doctor --json`.
- Run `kst doctor --project` or `kst doctor --global`.
- Run `kasetto doctor` for the same report.

## Driving it with verify.sh

Preconditions:

- `verify.sh doctor` printed `ok`.
- `verify.sh new doctor` has run, and this shell sourced `env.sh` again.
- The fixture marker is present.

- **Install one global skill.** Write the sync feature's config (`claude-code`, `$VERIFY_FIXTURE`, `sample-skill`). Run `verify.sh drive doctor setup -- kst sync --color never`. Exit code `0`. The global `SKILL.md` contains the marker.
- **JSON report.** Run `verify.sh drive doctor json -- kst doctor --json --color never`. Exit code `0`. `"version"` equals the version token in `kst --version` (`kasetto <version>`). `"scope"` is `global`. `"skills"` contains `sample-skill`. `"missing_skills"` and `"failures"` are empty arrays. `"installation_path"` is `$VERIFY_HOME/.claude/skills`. `"lock_file"` is `$XDG_DATA_HOME/kasetto/kasetto.lock`. `"update_check"` has `"status": "unknown"`.
- **Human report.** Run `verify.sh drive doctor human -- kst doctor --color never`. Exit code `0`. stdout contains `healthy`, `Scope`, `global`, `Skills`, and `All locked skills present on disk`. The install path line contains `.claude/skills`.
- **Alias.** Run `verify.sh drive doctor kasetto-json -- kasetto doctor --json --color never`. Exit code `0`. Its `"version"` equals the `kst doctor` version. Run `verify.sh drive doctor version-kst -- kst --version` and `verify.sh drive doctor version-kasetto -- kasetto --version`. Both stdout lines are `kasetto <version>` and they match each other.
- **Empty root.** Run `verify.sh new doctor-empty`, source `env.sh`, and run `verify.sh doctor`. Then run `verify.sh drive doctor empty-json -- kst doctor --json --color never`. Exit code `0`. `"skills"` is empty, `"installation_path"` is `none`, `"missing_skills"` is empty, `"last_sync"` is null, and `"update_check"` status is `unknown`. Run `verify.sh drive doctor empty-human -- kst doctor --color never`. Exit code `0`. stdout contains `healthy` and `Last sync` with `none`.
- **Proof.** Keep both JSON reports and the two `--version` stdout files.

## Gotchas

- `update_check.status` is `unknown` because this run sets `KASETTO_NO_UPDATE_CHECK=1`. That is the isolated result. Do not start a network update check to force `up_to_date`.
- Doctor exits 0 when nothing is installed. Install proof is the skills array and the `SKILL.md` file, not the exit code alone.
- With no scope flag, doctor uses the config in the work directory when that file exists, otherwise the global default. These steps pass `--json` after a config that has no `scope:` key, so the report scope is `global`.
- The human install path is shown relative to HOME (`~/.claude/skills`). The JSON path is absolute. Assert the absolute path on the JSON report.
