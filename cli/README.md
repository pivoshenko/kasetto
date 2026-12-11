# Kasetto CLI

The Rust crate behind `kasetto` and its short alias `kst`, published to crates.io as `kasetto`. What the CLI does for its users is in the root [`README.md`](../README.md), which is also the README crates.io shows.

## Requirements

- rustup, which installs the Rust 1.96.0 toolchain pinned in `rust-toolchain.toml` (with rustfmt and Clippy) on first use
- [`just`](https://github.com/casey/just)
- `cargo-deny` for `just audit` (`cargo install cargo-deny`)

## Commands

Run these inside `cli/`, or from the repo root as `just cli::<recipe>`. The root `just lint` and `just test` run both units.

| Command        | What it does                                                                         |
| -------------- | ------------------------------------------------------------------------------------ |
| `just install` | Fetches the crate dependencies into the cargo cache                                  |
| `just format`  | Applies Clippy autofixes, then reformats the Rust sources in place                   |
| `just lint`    | Checks Rust formatting, then lints every target with Clippy, failing on any warning  |
| `just test`    | Runs the Rust test suite                                                             |
| `just audit`   | Checks licences, advisories, and banned crates with cargo-deny                       |
| `just update`  | Refreshes `Cargo.lock` to the newest versions the `Cargo.toml` requirements allow    |

The build lands in `target/`. The suite is hermetic: no test issues a network request.

## Layout

- `src/` - the crate, one private module tree behind `lib.rs`, with the binaries in `src/main.rs` and `src/bin/kst.rs`
- `kasetto.example.yaml` - the example config, written into the root README, the docs, and the site hero by `scripts/sync-config-example.mjs`
- `scripts/bench-sync.sh` - the cold-sync benchmark, driven by hyperfine
- `LICENSE`, `LICENSE-MIT`, `LICENSE-APACHE` - links to the root licence files, so `cargo package` ships them

## Shipping

The Release CLI workflow (`.github/workflows/release-cli.yaml`) tags `v<version>` with no unit prefix, writes the version into `Cargo.toml` and `Cargo.lock`, adds a `[cli <version>]` entry to the root `CHANGELOG.md`, then builds six targets, creates the GitHub release marked Latest, publishes to crates.io, and updates the Homebrew tap and the Scoop bucket. The version is never bumped by hand.

## Further Reading

- [`AGENTS.md`](AGENTS.md) - the rules, conventions, and architecture of the crate
- [`../CONTRIBUTING.md`](../CONTRIBUTING.md) - branches, commits, CI, releases, and the pull request gate
- [kasetto.dev/docs](https://kasetto.dev/docs) - the user documentation
