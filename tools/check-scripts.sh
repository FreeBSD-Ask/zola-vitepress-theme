#!/usr/bin/env bash
# Syntax-check the repository's shell scripts without touching them.
# Run from anywhere: bash tools/check-scripts.sh (or via the test suite).
set -eu

root="$(cd "$(dirname "$0")/.." && pwd)"
fail=0
for file in "$root"/scripts/*.sh; do
  if bash -n "$file"; then
    echo "ok   $(basename "$file")"
  else
    echo "FAIL $(basename "$file")"
    fail=1
  fi
done
# build-site.sh is POSIX sh and runs as /bin/sh in generated sites.
if sh -n "$root/scripts/build-site.sh"; then
  echo "ok   build-site.sh (sh)"
else
  echo "FAIL build-site.sh (sh)"
  fail=1
fi
exit "$fail"
