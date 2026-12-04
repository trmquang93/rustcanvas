#!/usr/bin/env bash
# Removes this repo's build output: .cache/ (cargo target, Xcode derived data, bench hosts) and the old pre-.cache target/.
#   scripts/clean-cache.sh              this checkout only
#   scripts/clean-cache.sh --worktrees  also every .claude/worktrees/*/.cache (and */target)
#   scripts/clean-cache.sh --dry-run    print the sizes, delete nothing (combine with --worktrees)
# Only the folders named above are removed, and only when they sit directly in a checkout root; source files are never touched.
set -euo pipefail
cd "$(dirname "$0")/.."
ROOT="$(pwd -P)"
WT=0 DRY=0
for a in "$@"; do
  case "$a" in
    --worktrees) WT=1 ;;
    --dry-run) DRY=1 ;;
    -h|--help) sed -n '2,6p' "$0"; exit 0 ;;
    *) echo "unknown option: $a (see --help)" >&2; exit 2 ;;
  esac
done

roots=("$ROOT")
if [ "$WT" = 1 ]; then
  # a worktree runs this script too: its worktrees live in the main checkout, found through the git common dir
  main="$(cd "$(git rev-parse --git-common-dir)/.." && pwd -P)"
  for w in "$main"/.claude/worktrees/*/; do [ -d "$w" ] && roots+=("$(cd "$w" && pwd -P)"); done
  roots=($(printf '%s\n' "${roots[@]}" | sort -u))
fi

total=0
for r in "${roots[@]}"; do
  for d in .cache target; do
    p="$r/$d"
    [ -d "$p" ] && [ ! -L "$p" ] || continue
    kb="$(du -sk "$p" | cut -f1)"
    total=$((total + kb))
    printf '%9.1f MB  %s\n' "$(echo "$kb / 1024" | bc -l)" "$p"
    [ "$DRY" = 1 ] || rm -rf "$p"
  done
done
printf '%9.1f MB  total %s\n' "$(echo "$total / 1024" | bc -l)" "$([ "$DRY" = 1 ] && echo '(dry run, nothing removed)' || echo freed)"
