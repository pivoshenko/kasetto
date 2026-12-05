default:
    @just --list

audit: audit-package audit-site audit-leaks audit-workflows

check: lint audit test

format: format-package format-site

install: install-package install-site

lint: lint-package lint-site

refresh: install update format check

test: test-package test-site

update: update-package update-site

audit-package:
    cargo deny check

audit-site:
    cd site && pnpm audit

audit-leaks:
    betterleaks git . --no-banner --redact

audit-workflows:
    zizmor .

format-package:
    cargo clippy --fix --allow-dirty --allow-staged --workspace --all-targets
    cargo fmt --all

format-site:
    cd site && pnpm format

install-package:
    cargo fetch

install-site:
    cd site && pnpm install

lint-package:
    cargo fmt --all --check
    cargo clippy --workspace --all-targets -- -D warnings

lint-site:
    cd site && pnpm lint
    cd site && pnpm typecheck

run-dev-server:
    cd site && pnpm dev

test-package:
    cargo test --workspace

test-site:
    @cd site && pnpm test

update-package:
    cargo update

update-site:
    cd site && pnpm update
