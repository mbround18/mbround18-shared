#!/usr/bin/env bash
# Remove the Docker test containers this repository started, plus their anonymous volumes.
#
# Every testcontainer started by this workspace carries the label below (see the testkit
# crates). Containers without it are never touched, so other projects' containers and
# Compose stacks are safe. Hygiene must never fail a build: this script always exits 0.
#
# Usage: scripts/clean-house.sh [--dry-run] [--force] [--quiet]
#   --dry-run  list what would be removed
#   --force    remove even while a test binary from this repo is still running
#   --quiet    print only when something was removed or skipped
set -u

LABEL="org.mbround18.shared=test"
repo="$(cd "$(dirname "$0")/.." && pwd -P)"
dry=0 force=0 quiet=0
for arg in "$@"; do
  case "$arg" in
    --dry-run) dry=1 ;;
    --force) force=1 ;;
    --quiet) quiet=1 ;;
    *) echo "clean-house: unknown argument $arg" >&2; exit 0 ;;
  esac
done

say() { [ "$quiet" -eq 1 ] || echo "clean-house: $*"; }

if ! command -v docker >/dev/null 2>&1 || ! docker info >/dev/null 2>&1; then
  say "Docker is not running; nothing to clean"
  exit 0
fi

# A test binary still running from this checkout may own one of the containers.
if [ "$force" -eq 0 ] && pgrep -f "^$repo/target/[^ ]*/deps/" >/dev/null 2>&1; then
  echo "clean-house: tests from this repo are still running; skipped (use --force to override)"
  exit 0
fi

mapfile -t ids < <(docker ps -aq --filter "label=$LABEL")
if [ "${#ids[@]}" -eq 0 ]; then
  say "no test containers to remove"
  exit 0
fi

if [ "$dry" -eq 1 ]; then
  echo "clean-house: would remove ${#ids[@]} test container(s):"
  docker ps -a --filter "label=$LABEL" --format '  {{.ID}} {{.Image}} {{.Status}}'
  exit 0
fi

# -v removes only the anonymous volumes these containers created; named volumes stay.
if docker rm -f -v "${ids[@]}" >/dev/null 2>&1; then
  echo "clean-house: removed ${#ids[@]} test container(s)"
else
  echo "clean-house: some test containers could not be removed; see docker ps -a --filter label=$LABEL"
fi
exit 0
