#!/usr/bin/env bash
# Waits until the API says it was built from the given commit, and fails if it
# doesn't within the time limit. `railway up --ci` can succeed without changing
# this address, if its token is for another environment. It polls because the old
# version may still answer for a moment after the deploy.
#
# Usage: check-deployed-version.sh <base URL> <commit> [seconds to wait]
set -euo pipefail

url="$1/version"
expected="$2"
limit="${3:-420}"

deadline=$((SECONDS + limit))
last=""
while true; do
  # Without --fail: a version from before /version answers 401, worth showing.
  answer="$(curl --silent --max-time 10 --write-out ' (HTTP %{http_code})' "$url" || true)"
  if [[ "$answer" == "$expected (HTTP 200)" ]]; then
    echo "$url reports $expected."
    exit 0
  fi
  if [[ "$answer" != "$last" ]]; then
    echo "Waiting for $expected. $url answers: ${answer:0:200}"
    last="$answer"
  fi
  if ((SECONDS >= deadline)); then
    break
  fi
  sleep 5
done

echo "::error::$url didn't report $expected within $limit seconds. Last answer: $(tr '\r\n' '  ' <<<"${last:0:200}"). The deploy failed to start, or went to another environment: look at the deployments in Railway."
exit 1
