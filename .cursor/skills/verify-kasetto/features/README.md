# Kasetto verification map

This directory is the source for verifying the user-facing Kasetto CLI. Read this index, then follow one feature file.

## Baseline preconditions

- Run `launch`, source the printed `env.sh`, and require `verify.sh doctor` to print `ok`.
- Start every feature with `verify.sh new <work-name>`, then source `env.sh` again.
- The fixture is `$VERIFY_FIXTURE/sample-skill/SKILL.md` and contains `VERIFY_MARKER sample-skill`.
- `HOME` is `$VERIFY_ROOT/home`. Do not drive a shell whose `HOME` is the operator home.
- `KASETTO_NO_UPDATE_CHECK` is `1`. `KASETTO_CONFIG` is unset.
- One run owns one root. Do not source another run's `env.sh`.

## Driving conventions

- Start from the baseline above. A feature that needs an install creates it inside the feature.
- Invoke `kst` and `kasetto` only through `verify.sh drive`.
- Treat every command as literal. Keep flags and the fixture path unchanged.
- After `new`, source `env.sh` before reading `$VERIFY_WORK`, `$HOME`, or `$VERIFY_FIXTURE` in your shell.
- Pass `--color never` only to commands that accept it. `init` does not.
- Default `drive` uses a closed stdin. Prompt steps use `--tty`.
- Leave evidence in `$VERIFY_EVIDENCE`. Cleanup removes the root only.

## Proof and skip reporting

- Record the command, stdout, stderr, and the exit code from the `drive` line.
- For a write or delete, also record the file that changed. A summary line is not enough.
- Sync proof is the installed `SKILL.md` plus the lock file. Remove proof is the absence of that `SKILL.md`.
- Report an unreachable step with the command you ran and the unmet precondition.
- Do not report a skipped entry point as verified through a different command.

## Feature entry contract

Each feature file has an H1, one paragraph, and these H2 sections in order.

1. `Sub-features`
2. `How to get to it (user POV)`
3. `Driving it with verify.sh`
4. `Gotchas`

## Features

- [Init](./init.md) writes a starter `kasetto.yaml` locally and globally, and refuses to overwrite it.
- [Sync](./sync.md) installs the local sample skill for Claude Code, globally by default and into the project with `--project`.
- [List](./list.md) prints installed skills from the lock, including an empty lock.
- [Doctor](./doctor.md) reports version, scope, lock path, and whether locked skills are on disk.
- [Add and remove](./add-remove.md) edits `kasetto.yaml` and installs or prunes the sample skill.
