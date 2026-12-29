# Shortcuts for local development. Run `make` to list them.

.PHONY: help hooks up run run-local seed-local run-neon seed-neon

help:
	@echo "make hooks      enable the git hooks in .githooks (run once per clone)"
	@echo "make up         start local Postgres (dev + test) and Redis in docker"
	@echo "make run        run the server against DATABASE_URL, or local docker Postgres if unset"
	@echo "make run-local  run the server against local docker Postgres, ignoring DATABASE_URL"
	@echo "make seed-local add fake data to local docker Postgres (use with make run-local)"
	@echo "make run-neon   run the server against the Neon branch in .neon (dev)"
	@echo "make seed-neon  add fake data to the Neon dev branch (use with make run-neon)"

# Git doesn't share hooks through the repo, so each clone opts in here. The
# pre-commit hook refuses unformatted code (cargo fmt --all --check).
hooks:
	git config core.hooksPath .githooks

up:
	docker compose up -d db db-test redis

# The *_ENABLED switches are set so the server doesn't warn that they're unset
# (ADR 0006); production sets both to false. Registration is closed unless
# REGISTRATION_ENABLED=true, so local runs open it.
LOCAL_ENDPOINTS = METRICS_ENABLED=true API_DOCS_ENABLED=true REGISTRATION_ENABLED=true

run:
	$(LOCAL_ENDPOINTS) cargo run -p server

# Always the local database, even if DATABASE_URL is set in the shell, so it
# can't connect to Neon by mistake. Needs `make up` first.
run-local:
	@echo "Running against local docker Postgres"
	@env -u DATABASE_URL $(LOCAL_ENDPOINTS) cargo run -p server

# Always the local database, even if DATABASE_URL is set in the shell. Each run
# adds more data. Needs the tables, which the server creates: run
# `make run-local` once first.
seed-local:
	@echo "Seeding local docker Postgres"
	@env -u DATABASE_URL cargo run -p seed

# Fails before building if .env.local is missing (run `neon checkout dev`).
run-neon:
	@url="$$(./dev/neon-database-url.sh)" && DATABASE_URL="$$url" $(LOCAL_ENDPOINTS) cargo run -p server

# Only the dev branch: the seed user's password is public, so it must never
# reach production.
seed-neon:
	@grep -Eq '"branch": *"dev"' .neon || { echo "The branch in .neon isn't dev. Run: neon checkout dev" >&2; exit 1; }
	@echo "Seeding the Neon dev branch"
	@url="$$(./dev/neon-database-url.sh)" && DATABASE_URL="$$url" cargo run -p seed
