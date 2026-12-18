# Shortcuts for local development. Run `make` to list them.

.PHONY: help hooks up run run-neon seed-neon

help:
	@echo "make hooks      enable the git hooks in .githooks (run once per clone)"
	@echo "make up         start local Postgres (dev + test) and Redis in docker"
	@echo "make run        run the server against local docker Postgres"
	@echo "make run-neon   run the server against the Neon branch in .neon (dev)"
	@echo "make seed-neon  fill the Neon branch in .neon with fake data"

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

# Fails before building if .env.local is missing (run `neon checkout dev`).
run-neon:
	@url="$$(./dev/neon-database-url.sh)" && DATABASE_URL="$$url" $(LOCAL_ENDPOINTS) cargo run -p server

seed-neon:
	@url="$$(./dev/neon-database-url.sh)" && DATABASE_URL="$$url" cargo run -p seed
