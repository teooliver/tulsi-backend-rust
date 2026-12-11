#!/bin/sh
# Prints the Neon connection URL for the branch in .neon, ready for DATABASE_URL.
#
# Reads DATABASE_URL_UNPOOLED from the git-ignored .env.local that
# `neon checkout <branch>` writes, and:
# - uses the direct URL, not the pooled one: migrations run on startup and
#   take an advisory lock that PgBouncer's transaction mode breaks;
# - switches sslmode=require to verify-full, so the server's certificate is checked;
# - drops channel_binding, which sqlx doesn't know and only warns about.
# See docs/deployment.md, "Local development against the `dev` branch".
set -eu

env_file="$(dirname "$0")/../.env.local"

if [ ! -f "$env_file" ]; then
    echo "No .env.local. Run: neon checkout dev" >&2
    exit 1
fi

url="$(grep '^DATABASE_URL_UNPOOLED=' "$env_file" | cut -d= -f2- | tr -d '"')"

if [ -z "$url" ]; then
    echo "No DATABASE_URL_UNPOOLED in .env.local. Run: neon checkout dev" >&2
    exit 1
fi

printf '%s\n' "$url" | sed \
    -e 's/sslmode=require/sslmode=verify-full/' \
    -e 's/channel_binding=require&//' \
    -e 's/&channel_binding=require//'
