# Sync

`kst sync` reads `kasetto.yaml` and installs the selected skills into the agent directory. With no `scope:` key and no `--project` flag, the install is global, under `$HOME/.claude/skills` for `claude-code`. `--project` installs into `$VERIFY_WORK/.claude/skills` and writes `$VERIFY_WORK/kasetto.lock`. The global lock is `$XDG_DATA_HOME/kasetto/kasetto.lock`.

## Sub-features

- `sync-dry-run` reports the install and writes no skill file and no lock.
- `sync-install` copies `sample-skill` into the global Claude Code skills directory and writes the global lock.
- `sync-again` reports the same skill as unchanged.
- `sync-project` installs a second copy into the work directory without removing the global copy.

## How to get to it (user POV)

- Edit `./kasetto.yaml` so `agent` includes `claude-code` and `skills` names the local pack and `sample-skill`.
- Run `kst sync --dry-run`.
- Run `kst sync`.
- Run `kst sync` again.
- Run `kst sync --project`.

## Driving it with verify.sh

Preconditions:

- `verify.sh doctor` printed `ok`.
- `verify.sh new sync` has run, and this shell sourced `env.sh` again.
- `$VERIFY_FIXTURE/sample-skill/SKILL.md` contains `VERIFY_MARKER sample-skill`.
- No `kasetto.yaml` exists in `$VERIFY_WORK` yet.

- **Write the config the user would save.** Run this in the shell. The unquoted `EOF` is required so `$VERIFY_FIXTURE` expands.

```bash
cat > "$VERIFY_WORK/kasetto.yaml" <<EOF
agent:
  - claude-code
skills:
  - source: $VERIFY_FIXTURE
    skills:
      - sample-skill
EOF
```

- **Dry run.** Run `verify.sh drive sync dry-json -- kst sync --dry-run --json --color never`. Exit code `0`. stdout contains `"dry_run": true`, `"status": "would_install"`, and `"skill": "sample-skill"`. The `"destination"` value ends with `/.claude/skills` and starts with `$VERIFY_HOME`. `$HOME/.claude/skills/sample-skill/SKILL.md` does not exist. `$XDG_DATA_HOME/kasetto/kasetto.lock` does not exist.
- **Dry run, human text.** Run `verify.sh drive sync dry-human -- kst sync --dry-run --color never`. Exit code `0`. stdout contains `Would install 1 item`. The skill file is still absent.
- **Install.** Run `verify.sh drive sync install-json -- kst sync --json --color never`. Exit code `0`. stdout contains `"dry_run": false` and `"status": "installed"`. `$HOME/.claude/skills/sample-skill/SKILL.md` contains `VERIFY_MARKER sample-skill`. The global lock contains `skill: sample-skill`, `scope: global`, and `source_revision: local`.
- **Install, human text.** Run `verify.sh drive sync install-human -- kst sync --color never`. Exit code `0`. stdout contains `Unchanged 1 item`.
- **Project dry run.** Run `verify.sh drive sync project-dry -- kst sync --project --dry-run --json --color never`. Exit code `0`. stdout contains `"dry_run": true` and `"status": "would_install"`. The `"destination"` value starts with `$VERIFY_WORK` and ends with `/.claude/skills`. `$VERIFY_WORK/.claude/skills/sample-skill/SKILL.md` does not exist. `$VERIFY_WORK/kasetto.lock` does not exist. The global `SKILL.md` is still present.
- **Project install.** Run `verify.sh drive sync project -- kst sync --project --json --color never`. Exit code `0`. stdout contains `"dry_run": false` and `"status": "installed"`. `$VERIFY_WORK/.claude/skills/sample-skill/SKILL.md` contains `VERIFY_MARKER sample-skill`. `$VERIFY_WORK/kasetto.lock` contains `scope: project`. The global `SKILL.md` still contains the marker.
- **Proof.** Keep the JSON stdout files and both `SKILL.md` paths.

## Gotchas

- A config with no `scope:` key installs globally. `--project` is what installs into the work directory. The global copy stays.
- The dry-run tree line contains `added`. The summary line says `Would install`. The skill file must be absent or the dry run did not stay dry.
- `destination:` in `kasetto.yaml` redirects skills only. This map does not set it. The proof path is the Claude Code preset, `.claude/skills/sample-skill`.
- The second global sync is unchanged only when the fixture bytes match the installed copy. `new` restores the fixture. Do not edit the installed file and then expect `unchanged`.
- `--json` prints one JSON document. `summary.installed` is `1` on the first install and `0` on the unchanged run. Assert `status` as well as the file.
