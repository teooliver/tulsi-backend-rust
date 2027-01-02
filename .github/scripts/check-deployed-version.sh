#!/usr/bin/env bash
# Waits until the API says it was built from the given commit and release, and
# fails if it doesn't within the time limit. `railway up --ci` can succeed
# without changing this address, if its token is for another environment. It polls
# because the old version may still answer for a moment after the deploy.
#
# Usage: check-deployed-version.sh <base URL> <commit> [release]
#
# Without a release, as on staging, the API must report that it has none.
# CHECK_SECONDS changes how long to wait.
set -euo pipefail

url="$1/version"
commit="$2"
release="${3:-}"
limit="${CHECK_SECONDS:-420}"
expected="${release:-no release}, commit $commit"

deadline=$((SECONDS + limit))
last=""
while true; do
  # Without --fail: a version from before /version answers 401, worth showing.
  # The status goes on a last line of its own.
  answer="$(curl --silent --max-time 10 --write-out '\n%{http_code}' "$url" || true)"
  status="${answer##*$'\n'}"
  body="${answer%$'\n'*}"
  if [[ "$status" == 200 ]] && jq --exit-status --arg commit "$commit" --arg release "$release" \
    '.commit == $commit and (.release // "") == $release' <<<"$body" >/dev/null 2>&1; then
    echo "$url reports $expected."
    exit 0
  fi
  seen="$(tr '\r\n' '  ' <<<"${body:0:200}")(HTTP $status)"
  if [[ "$seen" != "$last" ]]; then
    echo "Waiting for $expected. $url answers: $seen"
    last="$seen"
  fi
  if ((SECONDS >= deadline)); then
    break
  fi
  sleep 5
done

echo "::error::$url didn't report $expected within $limit seconds. Last answer: $last. The deploy failed to start, or went to another environment: look at the deployments in Railway."
exit 1
