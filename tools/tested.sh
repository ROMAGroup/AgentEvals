#!/usr/bin/env bash
# Says whether this checkout was already tested in full. Prints the id of the
# run of check.yml on main that did it, or nothing, and why on stderr.
#
#   tools/tested.sh <folder>   # HEAD against origin/main; needs gh and GITHUB_REPOSITORY
#
# It puts the `harness` program which that run built in <folder>: the records
# are still checked with it.
#
# Nearly every pull request here only adds review records, and running every
# test of the harness for them again took longer than all other checks of the
# review (2026-12-26: 265 of 328 runs in four days). So CI skips those tests
# when all of this holds, and in any doubt runs them:
# - since the last commit on main that changed something outside reviews/,
#   HEAD only adds record files under reviews/, so no test, tool or eval and
#   no record that a test names differs from that commit;
# - that commit's own run on main passed. It ran everything: the commit
#   changed something, so nothing could be skipped there;
# - that was in the last 7 days, so a new runner image or action is noticed.
# Runs for a pull request are never asked: its author decides what they do.
set -euo pipefail
no() { echo "tested.sh: run everything: $1" >&2; exit 0; }
repo=${GITHUB_REPOSITORY:?} folder=${1:?a folder for the program}

commit=$(git log -1 --first-parent --format=%H origin/main -- . ':(exclude)reviews') || no "no main to compare with"
[ -n "$commit" ] || no "no main to compare with"
[ "$commit" != "$(git rev-parse HEAD)" ] || no "this commit changes more than reviews/"
# One line per file: old mode, new mode, blob ids, A for added, path.
changed=$(git -c core.quotePath=true diff --raw --no-renames --no-abbrev "$commit" HEAD) || no "git can't compare"
added='^:000000 100644 0{40} [0-9a-f]{40} A	reviews/(approvals|batches|findings)/[A-Za-z0-9._-]+\.json$'
other=$(grep -vE "$added" <<<"$changed" | head -1) || true
[ -z "$other" ] || no "more than added records since ${commit:0:9}: ${other##*	}"

since=$(date -u -d '7 days ago' +%Y-%m-%dT%H:%M:%SZ)
run=$(gh api "repos/$repo/actions/workflows/check.yml/runs?head_sha=$commit&branch=main&event=push&status=success&per_page=5" \
  --jq "[.workflow_runs[] | select(.head_sha == \"$commit\" and .event == \"push\" and .head_branch == \"main\"
        and .conclusion == \"success\" and .created_at > \"$since\") | .id][0] // empty") || no "GitHub doesn't say how ${commit:0:9} did"
[[ $run =~ ^[0-9]+$ ]] || no "${commit:0:9} has no passed run on main from the last 7 days"
mkdir -p "$folder"
gh run download "$run" --repo "$repo" --name harness --dir "$folder" >&2 && chmod +x "$folder/harness" ||
  no "run $run left no harness program"
echo "tested.sh: only records were added since ${commit:0:9}, tested in run $run" >&2
echo "$run"
