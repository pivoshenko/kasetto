# Kasetto CLI

The Rust crate behind `kasetto` and its short alias `kst`, published to [crates.io](https://crates.io) as `kasetto`. What the CLI does for its users is in the root [`README.md`](../README.md), which is also the README crates.io shows.

## Layout

- `src/` - the crate, one private module tree behind `lib.rs`, with the binaries in `src/main.rs` and `src/bin/kst.rs`
- `kasetto.example.yaml` - the example config, written into the root README, the docs, and the site hero by the root `scripts/sync-config-example.mjs`
- `scripts/bench-sync.sh` - the cold-sync benchmark, driven by [hyperfine](https://github.com/sharkdp/hyperfine)
- `LICENSE`, `LICENSE-MIT`, `LICENSE-APACHE` - links to the root licence files, so `cargo package` ships them

## Further Reading

- [`AGENTS.md`](AGENTS.md) - the rules, conventions, and architecture of the crate
- [`../CONTRIBUTING.md`](../CONTRIBUTING.md) - requirements, setup, the [`just`](https://github.com/casey/just) recipes, branches, commits, and the pull request gate
- [`../docs/deployment/ci_cd.md`](../docs/deployment/ci_cd.md) - CI, tags, and releases
- [kasetto.dev/docs](https://kasetto.dev/docs) - the user documentation
