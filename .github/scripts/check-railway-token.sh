#!/usr/bin/env bash
# Stops a deploy whose RAILWAY_TOKEN belongs to another Railway environment. The
# token alone decides where `railway up` deploys, and the command doesn't say
# where that was.
#
# Usage: RAILWAY_TOKEN=... check-railway-token.sh <environment>
#
# If Railway doesn't answer the question, this only warns:
# check-deployed-version.sh still catches a wrong token after the deploy.
set -euo pipefail

expected="$1"
: "${RAILWAY_TOKEN:?Set it as a secret of the $expected environment}"
api="${RAILWAY_API_URL:-https://backboard.railway.com/graphql/v2}"

# The header goes in through stdin, so the token isn't in the process list.
response="$(printf 'Project-Access-Token: %s\n' "$RAILWAY_TOKEN" \
  | curl --silent --show-error --max-time 20 --retry 3 \
      --header @- --header 'Content-Type: application/json' \
      --data '{"query":"query { projectToken { environment { name } } }"}' \
      "$api" || true)"
actual="$(jq -r '.data.projectToken.environment.name // empty | ascii_downcase' <<<"$response" 2>/dev/null || true)"

if [[ -z "$actual" ]]; then
  echo "::warning::Railway didn't say which environment RAILWAY_TOKEN is for. Deploying anyway; the version check afterwards still applies."
elif [[ "$actual" != "$expected" ]]; then
  echo "::error::RAILWAY_TOKEN is for Railway's '$actual' environment, not '$expected'. Nothing was deployed."
  exit 1
else
  echo "RAILWAY_TOKEN is for Railway's '$actual' environment."
fi
