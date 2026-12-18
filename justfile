mod cli
mod site

default:
    @just --list

audit: cli::audit site::audit audit-leaks audit-workflows

check: lint audit test

format: cli::format site::format

install: cli::install site::install

lint: cli::lint site::lint

refresh: install update format check

test: cli::test site::test

update: cli::update site::update

audit-leaks:
    betterleaks git . --no-banner --redact --ignore-file .betterleaksignore

audit-workflows:
    zizmor .
