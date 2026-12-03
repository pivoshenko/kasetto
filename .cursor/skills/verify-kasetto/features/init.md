# Init

`kst init` writes a commented starter config. With no flags it writes `./kasetto.yaml`. With `--global` it writes `$XDG_CONFIG_HOME/kasetto/kasetto.yaml`. A second run does not overwrite the file unless the user passes `--force` or answers the terminal prompt with yes.

## Sub-features

- `init-local` creates `./kasetto.yaml` from an empty work directory.
- `init-refuse-pipe` leaves the file unchanged when stdin is not a terminal.
- `init-refuse-tty` leaves the file unchanged when the user answers the prompt with `n`.
- `init-force` overwrites the file when `--force` is set.
- `init-global` creates the XDG config and refuses a second piped run.

## How to get to it (user POV)

- Run `kst init` in a directory with no `kasetto.yaml`.
- Run `kst init --global` to write the config under `$XDG_CONFIG_HOME/kasetto/`.
- Run `kst init --force` or `kst init --global --force` to replace an existing file.
- Run `kasetto init` for the same local file. `kasetto` and `kst` are the same program.

## Driving it with verify.sh

Preconditions:

- `verify.sh doctor` printed `ok` for this root.
- `verify.sh new init` has run, and this shell sourced `env.sh` again.
- `$VERIFY_WORK` has no `kasetto.yaml`.
- `$XDG_CONFIG_HOME/kasetto/kasetto.yaml` does not exist.

- **Create the local file.** Run `verify.sh drive init create -- kst init`. Exit code `0`. stdout contains `Created kasetto.yaml`, `NEXT STEPS`, and `Run kst sync to install`. `$VERIFY_WORK/kasetto.yaml` contains the lines `# scope: project` and `# agent: claude-code`.
- **Refuse when stdin is closed.** Copy the file with `cp "$VERIFY_WORK/kasetto.yaml" "$VERIFY_WORK/kasetto.yaml.before"`. Run `verify.sh drive init refuse-pipe -- kst init`. Exit code `1`. stderr contains `kasetto.yaml already exists (use --force to overwrite)`. stdout is empty. `cmp "$VERIFY_WORK/kasetto.yaml.before" "$VERIFY_WORK/kasetto.yaml"` exits 0.
- **Refuse at the prompt.** Run `verify.sh drive --tty --until 'Overwrite?' --send n init refuse-tty -- kst init`. Exit code `0`. stdout contains `Overwrite?`, `[y/N]`, and `Cancelled.`. stderr contains `warning: kasetto.yaml already exists`. `cmp "$VERIFY_WORK/kasetto.yaml.before" "$VERIFY_WORK/kasetto.yaml"` exits 0.
- **Overwrite with --force.** Run `verify.sh drive init force -- kst init --force`. Exit code `0`. stdout contains `Created kasetto.yaml`. The file still contains `# agent: claude-code`.
- **Create the global file.** Run `verify.sh drive init global -- kst init --global`. Exit code `0`. stdout contains `Created` and the path `$XDG_CONFIG_HOME/kasetto/kasetto.yaml`. That file exists and contains `# agent: claude-code`. `$VERIFY_WORK/kasetto.yaml` is still the local file.
- **Refuse a second global write.** Copy the global file with `cp "$XDG_CONFIG_HOME/kasetto/kasetto.yaml" "$XDG_CONFIG_HOME/kasetto/kasetto.yaml.before"`. Run `verify.sh drive init global-pipe -- kst init --global`. Exit code `1`. stderr contains `already exists (use --force to overwrite)` and the global path. `cmp "$XDG_CONFIG_HOME/kasetto/kasetto.yaml.before" "$XDG_CONFIG_HOME/kasetto/kasetto.yaml"` exits 0.
- **Proof.** Keep the `drive` lines, both config files, and the copy used for `cmp`.

## Gotchas

- `kst init` has no `--color` flag. Adding `--color never` exits `2` and writes nothing.
- A closed stdin exits `1` with `error:`. A terminal prompt answered `n` exits `0` and prints `Cancelled.`. Those are different results. Do not treat the prompt path as a failure.
- The prompt line still contains ANSI codes when `NO_COLOR=1`. Assert the words `Overwrite?`, `[y/N]`, and `Cancelled.`.
- `--global` writes under `XDG_CONFIG_HOME` for this run. Later commands in a work directory with no `./kasetto.yaml` will read that global file. `new` deletes it.
- `kasetto init` writes the same local template as `kst init`. `verify.sh doctor` already requires both `--version` lines to match.
