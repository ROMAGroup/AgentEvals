#!/usr/bin/env bash
# Parity check: runs every ported command with both the Python harness and
# the Rust binary, on this repo and on edge-case fixtures, and diffs stdout
# and exit code. Exits non-zero on any difference.
#
#   crates/harness/parity.sh            # from the repo root, after a release build
#   HARNESS_BIN=path/to/harness PYTHON=python3.12 crates/harness/parity.sh
set -euo pipefail
cd "$(dirname "$0")/../.."
repo=$PWD
python=${PYTHON:-python3}
bin=${HARNESS_BIN:-$repo/crates/harness/target/release/harness}
bin=$(cd "$(dirname "$bin")" && pwd)/$(basename "$bin")
[ -x "$bin" ] || { echo "no binary at $bin; run: cargo build --release --manifest-path crates/harness/Cargo.toml"; exit 2; }
export PYTHONDONTWRITEBYTECODE=1
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

commands=("list" "report" "report --regressions" "report --reg")
fail=0 runs=0

# compare <label> <root>: Python runs from <root> (its harness/ copy finds
# the root by its own location); Rust gets AGENTEVALS_ROOT, except for this
# repo, where it finds the root from the working directory.
compare() {
  local label=$1 root=$2 c py rs
  for c in "${commands[@]}"; do
    py=$(cd "$root" && { "$python" -m harness $c 2>/dev/null; echo "exit $?"; })
    if [ "$root" = "$repo" ]; then
      rs=$(cd "$root" && { "$bin" $c 2>/dev/null; echo "exit $?"; })
    else
      rs=$(cd "$root" && { AGENTEVALS_ROOT=$root "$bin" $c 2>/dev/null; echo "exit $?"; })
    fi
    runs=$((runs + 1))
    if [ "$py" != "$rs" ]; then
      fail=1
      echo "DIFF  $label: $c"
      diff <(echo "$py") <(echo "$rs") | sed 's/^/      /' || true
    else
      echo "same  $label: $c ($(echo "$py" | tail -1))"
    fi
  done
}

fixture() { mkdir -p "$tmp/$1"; cp -r "$repo/harness" "$tmp/$1/harness"; echo "$tmp/$1"; }

compare repo "$repo"

# edge: hidden and non-ASCII names, a folder named eval.toml, a broken
# symlink, int/float/bool versions and scores, supersedes, isolated,
# a missing model, a hidden result file and a real regression.
f=$(fixture edge)
mkdir -p "$f"/evals/{a/y,a/.hidden,b/x,_template,c/dir/eval.toml,jeux/é,a/noeval}
touch "$f"/evals/{a/y,a/.hidden,b/x,_template,jeux/é}/eval.toml "$f/evals/a/file.txt"
ln -s /nonexistent "$f/evals/c/broken" 2>/dev/null || true
mkdir -p "$f/evals/c/link" && ln -s /nonexistent "$f/evals/c/link/eval.toml"
mkdir -p "$f/results"
r() { printf '%s\n' "$2" > "$f/results/$1"; }
r a.json '{"eval_id":"x/y","eval_version":1,"runner":"claude","model":"m","setup":"claude","scores":[1,0.5,0.25],"status":"complete","flagged_trials":[2],"date":"2026-01-01"}'
r b.json '{"eval_id":"x/y","eval_version":1.0,"runner":"claude","model":"m","setup":"claude","scores":[0.1,0.2,0.3],"status":"partial","date":"2026-01-02"}'
r c.json '{"eval_id":"x/y","eval_version":2,"runner":"reference","model":null,"setup":null,"isolated":true,"scores":[],"status":"complete","date":"2026-01-01"}'
r d.json '{"eval_id":"x/z","eval_version":1,"runner":"codex","model":"g","setup":"","scores":[0.7],"status":"complete","supersedes":"e.json","date":"2026-01-02"}'
r e.json '{"eval_id":"x/z","eval_version":1,"runner":"codex","model":"g","setup":"","scores":[0],"status":"complete","date":"2026-01-01"}'
r f.json '{"eval_id":"jeux/é","eval_version":3,"runner":"gemini","model":"gm","setup":"w","scores":[1,1,1,1,1],"status":"complete","flagged_trials":"ab","date":"2026-01-01"}'
r g.json '{"eval_id":"jeux/é","eval_version":3,"runner":"gemini","model":"gm","setup":"w","scores":[0,0,0,true,false],"status":"complete","date":"2026-01-03"}'
r .h.json '{"eval_id":"a/b","eval_version":1,"runner":"claude","model":"m","setup":"s","scores":[0.1,0.1,0.1,0.1,0.1,0.1,0.1,0.1,0.1,0.1],"status":"complete","flagged_trials":[],"date":"2026-01-01"}'
r notes.txt 'not a result'
compare edge "$f"

# empty: no evals/ and no results/ at all.
compare empty "$(fixture empty)"

# bad: a result that is not valid JSON.
f=$(fixture bad); mkdir -p "$f/results"; echo '{' > "$f/results/bad.json"
compare bad "$f"

# mixed: model null and a string under the same eval; Python can't sort them.
f=$(fixture mixed); mkdir -p "$f/results"
r a.json '{"eval_id":"x","eval_version":1,"runner":"r","model":null,"scores":[1],"status":"complete","date":"d"}'
r b.json '{"eval_id":"x","eval_version":1,"runner":"r","model":"m","scores":[1],"status":"complete","date":"d"}'
compare mixed "$f"

# nostatus: report needs status, --regressions does not.
f=$(fixture nostatus); mkdir -p "$f/results"
r a.json '{"eval_id":"x","eval_version":1,"runner":"r","model":"m","scores":[1],"date":"d"}'
compare nostatus "$f"

if [ $fail -ne 0 ]; then echo "parity FAILED"; exit 1; fi
echo "parity passed: $runs runs with $($python --version), stdout and exit code identical"
