---
name: verify-kasetto
description: Drive the Kasetto CLI (kst and kasetto) the way a user does. Build the debug binaries, isolate HOME and XDG directories, and prove init, sync, list, doctor, add, and remove against a local skill pack. Use when a Kasetto change needs a real binary run.
---

# Verify Kasetto

Prove Kasetto by running the `kst` and `kasetto` binaries. The user runs the CLI. The docs site is out of this skill. Read [features/README.md](features/README.md) before driving a feature, then follow that feature file.

This map covers the getting-started loop for a local skill pack and the `claude-code` agent. It does not cover remote git sources, `kst audit`, `kst lock`, `kst clean`, `kst completions`, `kst self update`, `kst self uninstall`, or asset kinds other than skills. A run of this map has not proved those commands. Do not report them as verified.

`kst clean`, `kst self update`, and `kst self uninstall` are out of the map. `self uninstall` deletes the binary. Do not run them.

## Launch

From the repo root, with `cargo` on `PATH`:

```bash
ENV_FILE=$(.cursor/skills/verify-kasetto/scripts/verify.sh launch)
source "$ENV_FILE"
```

`launch` runs `cargo build --bins --locked` and records `target/debug/kst` and `target/debug/kasetto`. Stdout is the `env.sh` path. Stderr ends with `ready kasetto <version>`.

Then:

```bash
.cursor/skills/verify-kasetto/scripts/verify.sh doctor
```

Doctor must print `ok` and exit 0 before the first drive.

Each feature starts with a fresh isolated tree. `new` deletes the run's HOME, XDG directories, and work directories, recreates the local fixture, and leaves evidence in place.

```bash
.cursor/skills/verify-kasetto/scripts/verify.sh new <work-name>
source "$ENV_FILE"
```

Source `env.sh` again after every `new`. `drive` reads `env.sh` itself. Your shell does not, so `$VERIFY_WORK` and `$HOME` stay stale until you source it.

Ready means `doctor` prints `ok`, `$KST` and `$KASETTO` run, and `$HOME` is `$VERIFY_ROOT/home`. A second `launch` while a root is active exits non-zero. Use `launch --replace` only when you intend to discard that root.

Set `KST_BIN` and `KASETTO_BIN` together to skip the build and drive those executables instead. Leave both unset to build the checkout.

The fixture is `$VERIFY_FIXTURE/sample-skill/SKILL.md`. It contains the line `VERIFY_MARKER sample-skill`. `new` rewrites it. Do not point a drive at a pack outside this fixture.

## Doctor

Run `verify.sh doctor` before the first drive of a feature, and again after a drive that failed or timed out. It is read-only.

It exits 0 only when all of these hold:

- `kst` and `kasetto` are the recorded executables, and `command -v kst` is `$KST`.
- `kst --version` and `kasetto --version` print the same line.
- `HOME` is `$VERIFY_ROOT/home` and is not the operator's home from launch.
- `XDG_CONFIG_HOME`, `XDG_DATA_HOME`, and `XDG_CACHE_HOME` are under `$VERIFY_ROOT/xdg`.
- `KASETTO_NO_UPDATE_CHECK` is `1` and `KASETTO_CONFIG` is unset.
- `$VERIFY_WORK` exists.

Anything else exits 1 and prints `FAIL`. Do not drive that root.

## Drive

Every `kst` or `kasetto` invocation goes through `drive`. Each drive starts a tmux session on a private socket (`-L` named for the run) and then kills that session. The private socket is not the operator's tmux server.

```bash
.cursor/skills/verify-kasetto/scripts/verify.sh drive <feature> <step> -- kst <args>
```

Default drives attach stdin to `/dev/null`, so Kasetto sees a pipe, not a terminal. Use `--tty` when the step must see a terminal prompt.

```bash
.cursor/skills/verify-kasetto/scripts/verify.sh drive --tty --until 'Overwrite?' --send n <feature> <step> -- kst init
```

`--until` waits until that exact string appears in stdout. `--send` writes those keys and Enter.

On success, `drive` prints one line and exits 0 even when Kasetto exited non-zero:

```text
exit=<n> stdout=<file> stderr=<file>
```

`<n>` is Kasetto's status. Read it from that line or from the `exit_code` file. `drive` exits non-zero only when it could not capture the command (tmux failed, the `--until` text never appeared, or the command exceeded `VERIFY_DRIVE_TIMEOUT` seconds, default 60).

Captured stdout and stderr are files, not terminals. Kasetto turns color off for those streams. `NO_COLOR=1` is also set. Assert the words in the files, not ANSI sequences. The init overwrite prompt is the exception. It still embeds ANSI around `Overwrite?` and `Cancelled.`

Pass `--color never` on commands that accept it (`sync`, `add`, `remove`, `list`, `doctor`). `kst init` rejects `--color` and exits 2.

File checks (`test`, `grep`, `cmp`) run in your shell after you source `env.sh`. They are observations. They are not a second way to invoke Kasetto.

## Evidence

`drive` writes `$VERIFY_EVIDENCE/<feature>/<step>/`:

- `command.txt` is the argv.
- `stdout.txt`, `stderr.txt`, and `exit_code` are the process streams and status.
- `pane.txt` is the tmux pane when the session still exists at capture time. It may be empty because stdout is redirected to `stdout.txt`.
- `wrapper-error.txt` is present only when `drive` itself failed.

`$VERIFY_EVIDENCE` is `/tmp/kasetto-verify-evidence/<run-id>/`. It is outside `$VERIFY_ROOT`.

A proof of a mutation needs the command output and a second look at the files Kasetto wrote or deleted. A status line alone is not enough. For sync, the second look is `SKILL.md` on disk and `kasetto.lock`. For init, it is `kasetto.yaml`. For remove, it is the absence of that `SKILL.md` and of the skill name in the config.

`audit` in sync JSON stays `null` on these runs. The gate is off unless the command passes `--audit`. Do not treat `null` as a security verdict.

The local fixture never contacts a git host. `KASETTO_NO_UPDATE_CHECK=1` skips the version check. If a drive's stderr shows a network error, the run left the isolated config. Stop and doctor.

## Cleanup

```bash
.cursor/skills/verify-kasetto/scripts/verify.sh cleanup
```

Stdout is the evidence directory. Stderr names the removed root. Cleanup kills tmux sessions started by this run, kills the private tmux server for this run's socket, and deletes `$VERIFY_ROOT`. It does not delete `$VERIFY_EVIDENCE`. After cleanup, `test ! -d "$VERIFY_ROOT"` and `test -d` on the printed evidence path. Both must hold. A cleanup that removes the evidence has failed.

Run cleanup after a failed attempt too, so a broken root does not stay active and block the next `launch`.

## Helpers

The only helper is `scripts/verify.sh`. Run it from the repo root. Subcommands:

- `launch [--replace]` builds the binaries and prints the `env.sh` path.
- `new [work-name]` resets HOME, XDG, and work, recreates the fixture, and prints the work directory.
- `fixture` rewrites the fixture and prints its directory.
- `doctor` prints the read-only check and exits 0 or 1.
- `drive [--tty --until TEXT --send KEYS] <feature> <step> -- <command>` runs one command and prints `exit=`.
- `cleanup` removes the root and prints the evidence directory.

## Keep the map

When Kasetto's commands or install paths change, run `/maintain-verification-skill` so this map stays honest. Do not add a feature by weakening an existing step until it passes.
