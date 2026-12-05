default:
    @just --list

audit: audit-package audit-site audit-leaks audit-workflows

audit-package:
    cargo deny check

audit-site:
    cd site && pnpm audit

audit-leaks:
    betterleaks git . --no-banner --redact

audit-workflows:
    zizmor .

benchmark-sync:
    ./scripts/bench-sync.sh

build: build-package build-site

build-package:
    cargo build --release --workspace

build-site:
    cd site && pnpm build

check: lint audit test build

format: format-package format-site

format-package:
    cargo clippy --fix --allow-dirty --allow-staged --workspace --all-targets
    cargo fmt --all

format-site:
    cd site && pnpm format

generate-config-docs:
    node scripts/sync-config-example.mjs
    cd site && pnpm exec biome format --write app/components/feature-tabs.tsx

generate-social-preview:
    rsvg-convert -b '#1f1f1e' --page-width 1280 --page-height 640 --top 41 \
      -w 1280 -h 558 assets/preview_social_dark.svg -o assets/preview_social_dark.png

install: install-package install-site

install-package:
    cargo fetch

install-site:
    cd site && pnpm install

lint: lint-package lint-site

lint-package:
    cargo fmt --all --check
    cargo clippy --workspace --all-targets -- -D warnings

lint-site:
    cd site && pnpm lint
    cd site && pnpm typecheck

refresh: install update format check

run-dev-server:
    cd site && pnpm dev

run-prod-server: build-site
    cd site && pnpm start

test: test-package test-site

test-package:
    cargo test --workspace

test-site:
    @cd site && pnpm test

update: update-package update-site

update-package:
    cargo update

update-site:
    cd site && pnpm update

