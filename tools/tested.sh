#!/usr/bin/env bash
# Says whether a pull request's files were already tested in full. Prints the
# id of the run of check.yml on main that did it, or nothing, and why on stderr.
#
#   tools/tested.sh <folder>   # HEAD against main; needs gh and GITHUB_REPOSITORY
#
# It puts the `harness` program which that run built in <folder>: the records
# are still checked with it.
#
# Nearly every pull request here only adds review records, and running every
# test of the harness for them again took longer than all other checks of the
# review (2026-12-26: 265 of 328 runs in four days). So for a pull request CI
# leaves those tests out when all of this holds, and in any doubt runs them:
# - a run on main, where everything always runs, passed;
# - next to that run's commit, HEAD only adds record files under reviews/, so
#   no test, tool or eval and no record that a test names is different;
# - that was in the last 7 days, so a new runner image or action is noticed.
# Runs for a pull request are never asked: its author decides what they do.
set -euo pipefail
no() { echo "tested.sh: run everything: $1" >&2; exit 0; }
repo=${GITHUB_REPOSITORY:?} folder=${1:?a folder for the program}

since=$(date -u -d '7 days ago' +%Y-%m-%dT%H:%M:%SZ)
runs=$(gh api "repos/$repo/actions/workflows/check.yml/runs?branch=main&event=push&status=success&per_page=30" \
  --jq ".workflow_runs[] | select(.event == \"push\" and .head_branch == \"main\" and .conclusion == \"success\"
        and .created_at > \"$since\") | \"\(.id) \(.head_sha)\"") || no "GitHub doesn't say how main did"

# One line per file: old mode, new mode, blob ids, A for added, path.
added='^:000000 100644 0{40} [0-9a-f]{40} A	reviews/(approvals|batches|findings)/[A-Za-z0-9._-]+\.json$'
while read -r run commit; do
  [[ $run =~ ^[0-9]+$ && $commit =~ ^[0-9a-f]{40}$ ]] || continue
  changed=$(git -c core.quotePath=true diff --raw --no-renames --no-relative --no-abbrev "$commit" HEAD 2>/dev/null) || continue
  code=0
  [ -z "$changed" ] || grep -qvE "$added" <<<"$changed" || code=$?
  # grep: 0 found another line, 1 found none, 2 or more broke.
  [ -z "$changed" ] || [ "$code" = 1 ] || continue
  mkdir -p "$folder"
  gh run download "$run" --repo "$repo" --name harness --dir "$folder" >&2 && chmod +x "$folder/harness" ||
    no "run $run left no harness program"
  echo "tested.sh: only records were added since ${commit:0:9}, tested in run $run" >&2
  echo "$run"
  exit 0
done <<<"$runs"
no "more than added records since the runs on main that passed in the last 7 days"
