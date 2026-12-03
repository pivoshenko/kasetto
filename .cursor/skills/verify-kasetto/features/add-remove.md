# Add and remove

`kst add` appends a source to `kasetto.yaml` and then syncs it. `kst remove` drops that source and syncs again, which deletes the installed skill. `kst rm` is the same command as `kst remove`. The config must already name an agent or the sync after `add` fails after the file edit.

## Sub-features

- `add-dry-run` prints `would_add` and does not create `kasetto.yaml`.
- `add-no-agent` writes the skills entry and exits 1 because no agent is set.
- `add-missing` rejects a skill name that is not in the pack and does not edit a config that already has an agent.
- `add-install` installs `sample-skill` after the user sets `agent` to `claude-code`.
- `remove-prune` deletes that skill from disk and from the config.

## How to get to it (user POV)

- Run `kst add <pack> --skill sample-skill --dry-run`.
- Run `kst add <pack> --skill sample-skill` in a directory with no config.
- Edit the starter config so the agent is `claude-code`, then run `kst add <pack> --skill sample-skill`.
- Run `kst remove <pack>`.
- Run `kst rm <pack>` for the same edit.

## Driving it with verify.sh

Preconditions:

- `verify.sh doctor` printed `ok`.
- `verify.sh new add-remove` has run, and this shell sourced `env.sh` again.
- The fixture marker is present.
- `$VERIFY_WORK` has no `kasetto.yaml`.

- **Dry run.** Run `verify.sh drive add-remove dry -- kst add "$VERIFY_FIXTURE" --skill sample-skill --dry-run --json --color never`. Exit code `0`. stdout contains `"action": "would_add"` and `"dry_run": true`. `$VERIFY_WORK/kasetto.yaml` does not exist.
- **Add with no agent.** Run `verify.sh drive add-remove no-agent -- kst add "$VERIFY_FIXTURE" --skill sample-skill --color never`. Exit code `1`. stdout contains `Adding` and the fixture path. stderr contains `config must define either destination or a supported agent preset`. The yaml contains `sample-skill` and the fixture path. `$HOME/.claude/skills/sample-skill/SKILL.md` does not exist.
- **Reset.** Run `verify.sh new add-remove`, source `env.sh`, and run `verify.sh doctor`. The failed config must not remain for the next step.
- **Set the agent the template only comments.** Run `verify.sh drive add-remove init -- kst init`. Exit code `0`. Then replace the line `# agent: claude-code` with a real agent list:

```bash
tmp=$(mktemp)
while IFS= read -r line; do
	if [[ "$line" == "# agent: claude-code" ]]; then
		printf 'agent:\n  - claude-code\n'
	else
		printf '%s\n' "$line"
	fi
done < "$VERIFY_WORK/kasetto.yaml" > "$tmp"
mv "$tmp" "$VERIFY_WORK/kasetto.yaml"
```

The file contains a line `agent:` and a line `  - claude-code`, and it no longer contains `# agent: claude-code`. If that comment is missing, stop. Do not invent a different config to hide the miss.

- **Reject an unknown skill.** Run `verify.sh drive add-remove missing -- kst add "$VERIFY_FIXTURE" --skill does-not-exist --no-sync --color never`. Exit code `1`. stderr contains `does-not-exist` and `not found`. The yaml does not contain `does-not-exist`.
- **Add and install.** Run `verify.sh drive add-remove add -- kst add "$VERIFY_FIXTURE" --skill sample-skill --color never`. Exit code `0`. stdout contains `Adding` and `Installed 1 item`. The yaml contains `sample-skill` and the fixture path, and it still contains `claude-code`. `$HOME/.claude/skills/sample-skill/SKILL.md` contains `VERIFY_MARKER sample-skill`. The global lock contains `skill: sample-skill`.
- **Remove and prune.** Run `verify.sh drive add-remove remove -- kst remove "$VERIFY_FIXTURE" --color never`. Exit code `0`. stdout contains `Removing` and `Removed 1 item`. The yaml does not contain `sample-skill`. It still contains `claude-code`. `$HOME/.claude/skills/sample-skill/SKILL.md` does not exist.
- **List is empty.** Run `verify.sh drive add-remove list -- kst list --global --color never`. Exit code `0`. stdout contains `Nothing installed`.
- **Alias edits the config only.** Run `verify.sh drive add-remove readd -- kst add "$VERIFY_FIXTURE" --skill sample-skill --no-sync --json --color never`. Exit code `0`. stdout contains `"action": "added"`. The skill file is still absent. Run `verify.sh drive add-remove rm-alias -- kst rm "$VERIFY_FIXTURE" --no-sync --json --color never`. Exit code `0`. stdout contains `"action": "removed"`. The yaml does not contain `sample-skill`.
- **Proof.** Keep the no-agent stderr, the install stdout, the removed-file check, and the `rm` JSON.

## Gotchas

- `add` writes the yaml before it syncs. A failed sync still leaves the new entry. A second `add` of the same source exits with `already in` until you `remove` it or sync after fixing the config.
- The init template's agent line is a comment. `add` on that file, or on an empty directory, does not choose an agent for you.
- Pass the same fixture path to `add` and `remove`. A different string does not match the entry.
- `--no-sync` changes the yaml only. The proof that the skill is gone is the missing `SKILL.md`, after a remove that is allowed to sync, not after `--no-sync`.
- `--dry-run` on `add` does not create a missing `kasetto.yaml`.
