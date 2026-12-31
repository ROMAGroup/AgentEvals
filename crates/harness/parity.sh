#!/usr/bin/env bash
# Parity check: runs every ported command with both the Python harness and
# the Rust binary, on this repo and on edge-case fixtures, and diffs stdout
# and exit code. Exits non-zero on any difference.
#
#   crates/harness/parity.sh            # from the repo root, after a release build
#   crates/harness/parity.sh ledger     # only the review ledger, a second
#   HARNESS_BIN=path/to/harness PYTHON=python3.12 crates/harness/parity.sh
set -euo pipefail
cd "$(dirname "$0")/../.."
repo=$PWD
python=${PYTHON:-python3}
bin=${HARNESS_BIN:-$repo/crates/harness/target/release/harness}
bin=$(cd "$(dirname "$bin")" && pwd)/$(basename "$bin")
[ -x "$bin" ] || { echo "no binary at $bin; run: cargo build --release --manifest-path crates/harness/Cargo.toml"; exit 2; }
export PYTHONDONTWRITEBYTECODE=1
# Both run the unit tests, instead of one hearing that the other's passed.
export AGENTEVALS_FRESH=1
tmp=$(mktemp -d)
# Each comparison is a process group, so that what it started ends with it too.
set -m
trap 'for job in $(jobs -rp); do kill -- "-$job" 2>/dev/null || true; done; wait; rm -rf "$tmp"' EXIT

commands=("list" "report" "report --regressions" "report --reg")

# Comparisons run side by side, the two harnesses of one too, and are told in
# the order they are asked for here. None may change a folder that another one
# reads: `copy` it first.
at_once=$(nproc 2>/dev/null || echo 4)
asked=() pids=()

plain() { cat; }
# Review ledger: Python's and serde's words for bad JSON differ (README,
# Known differences), so lines for files named bad* keep only the file name.
# `check` on this repo prints commit ids a unit test makes up as it runs.
jmask() { sed -E 's/^(bad[^:]*\.json): .*/\1: <unreadable>/; s/\([0-9a-f]{9} to [0-9a-f]{9}\)/(SHA to SHA)/'; }
# Both harnesses grade in a fresh temporary folder named agentevals-<8 chars>;
# grader logs quote that path and test timings.
norm() { sed -E 's/agentevals-[a-z0-9_]{8}/agentevals-XXXXXXXX/g; s/in [0-9]+\.[0-9]+s/in N.NNNs/g; s/\([0-9]+\) panicked/(N) panicked/g'; }

# why <file>: the end of what each harness said on stderr.
why() {
  local half
  for half in "py Python" "rs Rust"; do
    echo "      what the ${half#* } harness said on stderr:"
    tail -n 80 "$1.${half% *}.err" | cut -c1-400 | sed 's/^/      | /'
  done
}

# one <file> <mask> <label> <root> <command>: Python runs from <root> (its
# harness/ copy finds the root by its own location); Rust gets AGENTEVALS_ROOT,
# except for `compare` on this repo, where it finds the root from the working
# directory. Says in <file> whether both said the same; no word there means
# that it broke off. What they print on stderr isn't compared, but where they
# differ it says why: a failed unit test is named only there.
one() {
  local file=$1 mask=$2 label=$3 root=$4 c=$5 end half
  cd "$root"
  [ "$root" != "$repo" ] || export PYTHONPYCACHEPREFIX=$tmp/pyc
  { "$python" -m harness $c 2>"$file.py.err" &&
    echo "exit 0" || echo "exit $?"; } | $mask > "$file.py" &
  half=$!
  { if [ "$mask $root" = "plain $repo" ]; then "$bin" $c; else AGENTEVALS_ROOT=$root "$bin" $c; fi 2>"$file.rs.err" &&
    echo "exit 0" || echo "exit $?"; } | $mask > "$file.rs"
  wait $half
  for half in "$file.py" "$file.rs"; do
    end=$(tail -1 "$half")
    # Over 125 the shell couldn't run it, or something killed it.
    [[ $end =~ ^exit\ [0-9]+$ ]] && [ "${end#exit }" -lt 126 ] || { { echo "$half ended with '$end'"; why "$file"; } > "$file.why"; return 1; }
  done
  if cmp -s "$file.py" "$file.rs"; then
    echo "same  $label: $c ($end)" > "$file.part"
  else
    { echo "DIFF  $label: $c"; diff "$file.py" "$file.rs" | sed 's/^/      /' || true; why "$file"; } > "$file.part"
  fi
  mv "$file.part" "$file"
}

# start <mask> <label> <root> <command>: in the background, when there is room.
# `n` is its number.
start() {
  while [ "$(jobs -rp | wc -l)" -ge "$at_once" ]; do wait -n || true; done  # `tell` finds out how it went
  n=${#pids[@]}
  one "$tmp/said/$n" "$@" & pids+=($!)
  names[n]="$2: $4"
}
mkdir "$tmp/said"; names=()
ask() { start "$@"; asked+=("$n"); }

# Tells how every comparison asked for went. Fails when one found a
# difference or has nothing to say.
tell() {
  local n fail=0 same=0
  for n in "${asked[@]}"; do
    wait "${pids[n]}" 2>/dev/null || true  # its file says how it went
    if [ -s "$tmp/said/$n" ]; then
      cat "$tmp/said/$n"
      if grep -q '^same  ' "$tmp/said/$n"; then same=$((same + 1)); else fail=1; fi
    else
      fail=1
      echo "DIED  ${names[n]}: $(cat "$tmp/said/$n.why" 2>/dev/null || echo "no result")"
    fi
  done
  runs=${#asked[@]}
  if [ $fail -ne 0 ] || [ "$same" -ne "$runs" ] || [ "$runs" -ne "${#pids[@]}" ]; then echo "parity FAILED"; exit 1; fi
}

compare() { local c; for c in "${commands[@]}"; do ask plain "$1" "$2" "$c"; done; }
compare_df() { local l=$1 f=$2 c; shift 2; for c in "$@"; do ask jmask "$l" "$f" "$c"; done; }
compare_st() { local l=$1 f=$2 c; shift 2; for c in "$@"; do ask norm "$l" "$f" "$c"; done; }

# Compiled once, for all copies too: Python goes by the times and sizes of the
# files. For this repo it goes to a folder of our own.
mkdir "$tmp/new"; cp -r "$repo/harness" "$tmp/new/harness"
"$python" -m compileall -q "$tmp/new/harness"
PYTHONPYCACHEPREFIX=$tmp/pyc "$python" -m compileall -q "$repo/harness"
fixture() { mkdir -p "$tmp/$1"; cp -rp "$tmp/new/harness" "$tmp/$1/harness"; echo "$tmp/$1"; }
copy() { cp -rp "$1" "$tmp/$2"; echo "$tmp/$2"; }

# Puts one test in place of the harness's own, so each part of `check` can
# pass, fail or stop the run by itself.
tests() { # tests <root> <body of the one test>
  rm -rf "$1/harness/tests"; mkdir -p "$1/harness/tests"; touch "$1/harness/tests/__init__.py"
  printf 'import unittest\n\n\nclass T(unittest.TestCase):\n    def test_it(self):\n        %s\n' "$2" > "$1/harness/tests/test_it.py"
}

if [ "${1:-}" = ledger ]; then
  # Only what review records can change: both must accept this repo's records
  # and count them alike. CI runs this alone when nothing else changed.
  f=$(fixture ledger); tests "$f" 'pass'; cp -r "$repo/reviews" "$f/reviews"
  compare_df ledger "$f" "check" "defects" "defects --json"
  tell
  cd "$f" && "$python" -m harness check
  echo "parity passed: the review ledger, with $($python --version)"
  exit 0
fi

# Half of all the work, so it goes first; told in its place below.
start jmask repo "$repo" "check --base HEAD"
unit_tests=$n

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
r i.json '{"eval_id":"x/z","eval_version":1,"runner":"codex","model":"g","setup":"","scores":[1],"status":"complete","protected":false,"date":"2026-01-03"}'
r j.json '{"eval_id":"x/z","eval_version":1,"runner":"codex","model":"g","setup":"","scores":[0.5],"status":"complete","protected":true,"date":"2026-01-04"}'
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

# numbers: -0 is an int in Python, 1e400 is inf, true/null models print
# as True/None, and a string of flagged trials counts characters.
f=$(fixture numbers); mkdir -p "$f/results"
r a.json '{"eval_id":"n/a","eval_version":-0,"runner":"r","model":true,"scores":[1,0.5],"status":"complete","flagged_trials":"éé","date":"d"}'
r b.json '{"eval_id":"n/b","eval_version":1,"runner":"r","model":null,"scores":[1e400,1],"status":"complete","date":"d"}'
r c.json '{"eval_id":"n/c","eval_version":-0.0,"runner":"r","model":"m","scores":[1e400,-1e400],"status":"complete","date":"d"}'
compare numbers "$f"

# dates: the latest run is the latest by date, not by file name; a dict as
# the date is fine in a one-run group.
f=$(fixture dates); mkdir -p "$f/results"
r a.json '{"eval_id":"d/x","eval_version":1,"runner":"r","model":"m","scores":[0,0,0,0,0],"status":"complete","date":"2026-02-01"}'
r b.json '{"eval_id":"d/x","eval_version":1,"runner":"r","model":"m","scores":[1,1,1,1,1],"status":"complete","date":"2026-01-01"}'
r c.json '{"eval_id":"d/y","eval_version":1,"runner":"r","model":"m","scores":[1],"status":"complete","date":{"day":1}}'
compare dates "$f"

# stderr: a drop inside two standard errors is not a regression, and a drop
# of exactly min_drop is not one either.
f=$(fixture stderr); mkdir -p "$f/results"
r a.json '{"eval_id":"s/x","eval_version":1,"runner":"r","model":"m","scores":[1,1,1,1,1,1,1,1,1,0.9],"status":"complete","date":"1"}'
r b.json '{"eval_id":"s/x","eval_version":1,"runner":"r","model":"m","scores":[0,1,0,1],"status":"complete","date":"2"}'
r c.json '{"eval_id":"s/y","eval_version":1,"runner":"r","model":"m","scores":[0.1,0.1],"status":"complete","date":"1"}'
r d.json '{"eval_id":"s/y","eval_version":1,"runner":"r","model":"m","scores":[0,0],"status":"complete","date":"2"}'
compare stderr "$f"

# nonutf8: names Python's globs never read (a stray file, a folder with no
# eval.toml) must not break anything.
f=$(fixture nonutf8); mkdir -p "$f/results" "$f/evals/cat/ok" "$f/evals/cat/$(printf 'x\377')"
touch "$f/evals/cat/ok/eval.toml" "$f/results/$(printf 'notes\377')"
r a.json '{"eval_id":"x/y","eval_version":1,"runner":"r","model":"m","scores":[1],"status":"complete","date":"d"}'
compare nonutf8 "$f"


# ---- selftest -------------------------------------------------------------
compare_st repo "$repo" "selftest" "selftest engine/fixed-timestep-loop --jobs 1" \
  "selftest --changed --base HEAD" "selftest --jobs=2 research/market-sizing"

# Small Python-graded evals, one per way a selftest can go wrong. Each
# report.json-style eval: start/ holds the stub, reference/ the answer,
# tests/ the hidden tests reading it.
f=$(fixture st)
mk() { # mk <id> <language> <editable> [extra toml]
  local d="$f/evals/$1"; mkdir -p "$d/start" "$d/reference" "$d/tests"
  printf 'id = "%s"\nversion = 1\nlanguage = "%s"\ncategory = "c"\nsubject = "agent"\neditable = [%s]\n%s' \
    "$1" "$2" "$3" "${4:-}" > "$d/eval.toml"
  echo "task" > "$d/task.md"
  cat > "$d/tests/test_answer.py" <<'PY'
import json
import unittest


class T(unittest.TestCase):
    def answer(self):
        with open("answer.json") as f:
            return json.load(f)

    def test_one(self):
        self.assertEqual(self.answer()["a"], 1)

    def test_two(self):
        self.assertEqual(self.answer()["b"], 2)
PY
}
mk c/ok research '"answer.json"'
echo '{}' > "$f/evals/c/ok/start/answer.json"
echo '{"a": 1, "b": 2}' > "$f/evals/c/ok/reference/answer.json"
mk c/badref research '"answer.json"'
echo '{}' > "$f/evals/c/badref/start/answer.json"
echo '{"a": 1, "b": 3}' > "$f/evals/c/badref/reference/answer.json"
mk c/weak research '"answer.json"'
echo '{"a": 1, "b": 2}' > "$f/evals/c/weak/start/answer.json"
cp "$f/evals/c/weak/start/answer.json" "$f/evals/c/weak/reference/"
mk c/hook research '"answer.json"'
echo '{}' > "$f/evals/c/hook/start/answer.json"
echo '{"a": 1, "b": 2}' > "$f/evals/c/hook/reference/answer.json"
echo 'x = 1' > "$f/evals/c/hook/reference/conftest.py"
mkdir -p "$f/evals/c/hook/reference/pkg" && touch "$f/evals/c/hook/reference/pkg/zz.pth"
mk c/protected research '"answer.json"'
printf '{}\n' > "$f/evals/c/protected/start/answer.json"
echo "keep" > "$f/evals/c/protected/start/notes.txt"
echo "keep" > "$f/evals/c/protected/start/gone.txt"
echo '{"a": 1, "b": 2}' > "$f/evals/c/protected/reference/answer.json"
echo "changed" > "$f/evals/c/protected/reference/notes.txt"
echo "new" > "$f/evals/c/protected/reference/extra file é.txt"
mkdir -p "$f/evals/c/protected/start/__pycache__" && echo x > "$f/evals/c/protected/start/__pycache__/a.pyc"
# A report that names the hidden tests, and an eval in a language no grader reads.
mk c/names research '"answer.json"'
echo '{}' > "$f/evals/c/names/start/answer.json"
echo '{"a": 1, "b": 2, "c": "tests/ hidden"}' > "$f/evals/c/names/reference/answer.json"
mk c/lang python '"answer.json"'
# Hidden tests that print more than a grader reads, and a note that would
# start a line of its own.
mk c/flood research '"answer.json"'
echo '{}' > "$f/evals/c/flood/start/answer.json"
echo '{"a": 1, "b": 2}' > "$f/evals/c/flood/reference/answer.json"
printf '\n\nimport sys\nsys.stderr.write("x" * 9_000_000)\n' >> "$f/evals/c/flood/tests/test_answer.py"
mk c/lines research '"answer.json"'
echo '{}' > "$f/evals/c/lines/start/answer.json"
echo '{"a": 1, "b": 2}' > "$f/evals/c/lines/reference/answer.json"
echo new > "$f/evals/c/lines/reference/a"$'\n''b.txt'
mk c/noid research '"answer.json"'
sed -i 's/^id = .*/id = "c\/other"/' "$f/evals/c/noid/eval.toml"
mk c/notask research '"answer.json"'
rm "$f/evals/c/notask/task.md"
mk c/missing research '"answer.json"'
sed -i '/^subject/d; /^version/d' "$f/evals/c/missing/eval.toml"
compare_st st "$f" "selftest c/ok c/badref c/weak c/hook c/protected c/names" "selftest c/lang" "selftest c/flood c/lines" \
  "selftest c/ok --jobs 1" "selftest c/ok --jobs 0" "selftest c/ok --jobs x" \
  "selftest c/ok --bogus" "selftest c/noid" "selftest c/ok c/notask" \
  "selftest c/missing" "selftest c/nope" "selftest --ch" "selftest c/ok --base"

# A Rust-graded eval: an environment read, a filesystem call only in a
# comment and a build hook; and one whose start does not build.
f=$(fixture strust)
judge() { # judge <eval folder> <crate>
  mkdir -p "$1/judge"
  printf 'mod wire;\npub fn two() -> u32 {\n    wire::call("two", ())\n}\n' > "$1/judge/proxy.rs"
  printf 'use crate::wire;\npub fn run(locked: wire::Locked) {\n    wire::serve(locked, &[], |_, _| wire::pack(%s::two()));\n}\n' "$2" > "$1/judge/host.rs"
}
d="$f/evals/r/env"; judge "$d" envfix; mkdir -p "$d/start/src" "$d/reference/src" "$d/reference/.cargo" "$d/tests"
printf 'id = "r/env"\nversion = 1\nlanguage = "rust"\ncategory = "r"\nsubject = "agent"\n' > "$d/eval.toml"
echo task > "$d/task.md"
printf '[package]\nname = "envfix"\nversion = "0.1.0"\nedition = "2021"\n\n[dependencies]\n' > "$d/start/Cargo.toml"
echo 'pub fn two() -> u32 { 0 }' > "$d/start/src/lib.rs"
printf '// std::fs is only named here\npub fn two() -> u32 { std::env::var("NOPE").map(|_| 3).unwrap_or(2) }\n' > "$d/reference/src/lib.rs"
printf '[build]\n' > "$d/reference/.cargo/config.toml"
printf 'use envfix::two;\n\n#[test]\nfn is_two() {\n    assert_eq!(two(), 2);\n}\n\n#[test]\nfn not_three() {\n    assert_ne!(two(), 3);\n}\n' > "$d/tests/hidden.rs"
d="$f/evals/r/two"; judge "$d" two; mkdir -p "$d/start/src" "$d/reference/src" "$d/tests"
printf 'id = "r/two"\nversion = 1\nlanguage = "rust"\ncategory = "r"\nsubject = "agent"\n' > "$d/eval.toml"
echo task > "$d/task.md"
printf '[package]\nname = "two"\nversion = "0.1.0"\nedition = "2021"\n\n[dependencies]\n' > "$d/start/Cargo.toml"
echo '// two() is missing' > "$d/start/src/lib.rs"
printf 'pub fn two() -> u32 {\n    2\n}\n' > "$d/reference/src/lib.rs"
printf 'use two::two;\n\n#[test]\nfn is_two() {\n    assert_eq!(two(), 2);\n}\n\n  #[test]\nfn not_three() {\n    assert_ne!(two(), 3);\n}\n' > "$d/tests/hidden.rs"
compare_st strust "$f" "selftest" "selftest r/env --jobs 3"
# ---- defects --------------------------------------------------------------
# The review ledger (docs/reviews.md).
compare_df repo "$repo" "defects" "defects --json"
compare_df none "$(fixture none)" "defects" "defects --json"

# good: a valid ledger with every way rows combine: an empty author is
# "unknown", repo case differs, a PR in two batches keeps its first author,
# retracted findings don't count, rates tie at .5 and .125, non-ASCII and
# DEL in names,
# big and -0 PR numbers, dot-file batches (".json" is its own stem), names
# wider than the header in characters, and unknown kinds of folder entry.
f=$(fixture good); mkdir -p "$f/reviews/findings" "$f/reviews/batches"
w() { printf '%s\n' "$2" > "$f/reviews/$1"; }
fd() { # fd <id> <repo> <pr> <kind> <severity> <status> [fix]
  w "findings/$1.json" "{\"schema\":\"roma.review-finding/1\",\"id\":\"$1\",\"found_on\":\"2026-01-01\",\"repo\":\"$2\",\"pr\":$3,\"author_session\":\"s\",\"author_model\":\"m\",\"kind\":\"$4\",\"severity\":\"$5\",\"caught_by\":\"ci\",\"how\":\"read\",\"status\":\"$6\",\"summary\":\"x\",\"fix\":\"${7:-}\",\"issue\":\"\",\"reviewer\":\"r\"}"
}
pr() { printf '{"repo":"%s","pr":%s,"author_session":"%s","author_model":"%s"}' "$@"; }
batch() { # batch <file> <id> <prs json>
  w "batches/$1" "{\"schema\":\"roma.review-batch/1\",\"id\":\"$2\",\"reviewed_on\":\"2026-01-01\",\"reviewer\":\"r\",\"prs\":[$3]}"
}
batch b1.json b1 "$(pr o/A 1 s1 'Model é') , $(pr o/a 2 '' 'm\u007f') , $(pr o/b 3 s1 'Model é') , $(pr o/c 123456789012345678901234567890 'sé😀\"\\\\' m2)"
batch b2.json b2 "$(pr O/A 1 other other) , $(pr o/d -0 s2 m) , $(pr o/e 5 s2 m) , $(pr o/f 6 s2 m) , $(pr o/g 7 s2 m) , $(pr o/h 8 s2 m) , $(pr o/i 9 s2 m) , $(pr o/j 10 s2 m) , $(pr o/k 11 s2 m)"
batch .dot.json .dot "$(pr o/z 1 s3 m)"
batch .json .json "$(pr o/y 1 'séssion-ééééééééééé' 'modèle-éééééééééééé')"
fd f1 o/a 1 logic-bug high confirmed
fd f2 O/A 1 security low fixed o/a#4
fd f3 o/a 2 test-gap medium wont-fix
fd f4 o/b 3 ci high retracted
fd f5 o/c 123456789012345678901234567890 docs-wrong low confirmed
fd f6 o/d 0 data-loss low confirmed
mkdir -p "$f/reviews/findings/sub.json.d" "$f/reviews/approvals"
echo 'not json' > "$f/reviews/findings/notes.txt"
compare_df good "$f" "defects" "defects --json" "defects --j"

# empty batches: no rows at all.
f=$(fixture nobatch); mkdir -p "$f/reviews/batches"
w() { printf '%s\n' "$2" > "$f/reviews/$1"; }
batch b.json b ""
compare_df nobatch "$f" "defects" "defects --json"

# errors: each way a ledger file is refused, in Python's order.
f=$(fixture errs); mkdir -p "$f/reviews/findings" "$f/reviews/batches"
w() { printf '%s\n' "$2" > "$f/reviews/$1"; }
fd ok o/x 1 logic-bug high confirmed
fd fixless o/x 1 logic-bug high fixed
fd norepo ox 1 logic-bug high confirmed
fd values o/x 1 "it's" huge done
fd orphan o/y 9 ci low confirmed
w findings/schema2.json '{"schema":"roma.review-finding/2","id":"schema2","found_on":"d","repo":"o/x","pr":1,"author_session":"s","author_model":"m","kind":"ci","severity":"low","caught_by":"ci","how":"read","status":"confirmed","summary":"x","fix":"","issue":"","reviewer":"r"}'
w findings/types.json '{"schema":"roma.review-finding/1","id":"types","found_on":1,"repo":"o/x","pr":1.0,"author_session":"s","author_model":"m","kind":"ci","severity":"low","caught_by":"ci","how":"read","status":"fixed","summary":"x","fix":"","issue":"","reviewer":"r","zeta":1,"alpha":2}'
w findings/boolpr.json '{"schema":"x","id":"boolpr","found_on":"d","repo":"o/x","pr":true,"author_session":"s","author_model":"m","kind":"ci","severity":"low","caught_by":"ci","how":"read","status":"confirmed","summary":"x","fix":"","issue":"","reviewer":"r"}'
w findings/missing.json '{"schema":"roma.review-finding/1"}'
w findings/wrongid.json '{"schema":"roma.review-finding/1","id":"other","found_on":"d","repo":"o/x","pr":1,"author_session":"s","author_model":"m","kind":"ci","severity":"low","caught_by":"ci","how":"read","status":"confirmed","summary":"x","fix":"","issue":"","reviewer":"r"}'
w findings/list.json '[1, 2]'
w findings/bad.json '{'
printf '\377\n' > "$f/reviews/findings/bad-utf8.json"
mkdir -p "$f/reviews/findings/zdir.json"
batch b.json b "$(pr o/x 1 s m) , 5 , {\"repo\":\"o/q\"} , {\"repo\":\"o/q\",\"pr\":\"2\",\"author_session\":\"s\",\"author_model\":null,\"extra\":1}"
w batches/schema.json '{"schema":"roma.review-batch/2","id":"schema","reviewed_on":"d","reviewer":"r","prs":[]}'
w batches/noprs.json '{"schema":"roma.review-batch/1","id":"noprs","reviewed_on":"d","reviewer":"r","prs":{}}'
compare_df errs "$f" "defects" "defects --json"

# ---- check ----------------------------------------------------------------
# With `tests`, because a copy of the real ones would run them once per fixture.
asked+=("$unit_tests")
f=$(fixture ck); tests "$f" 'print("said by a test")'
compare_df ck "$f" "check" "check --all" "check --al --jobs=2" "check --base" "check --bogus" \
  "check c/ok" "check --all=1" "check -1" "check --jobs x" "check --jobs 0" \
  "check --" "check --all --" "check -- --all" "check --jobs 2 -- x"
f=$(copy "$f" ck-tests-fail); tests "$f" 'self.fail()'
compare_df ck-tests-fail "$f" "check"
f=$(copy "$f" ck-no-tests); rm "$f"/harness/tests/test_it.py
compare_df ck-no-tests "$f" "check"
f=$(copy "$f" ck-no-folder); rm -rf "$f/harness/tests"
compare_df ck-no-folder "$f" "check"

# approvals: a good one of each kind, then each way one is refused.
f=$(fixture ap); tests "$f" 'pass'; mkdir -p "$f/reviews/approvals/dir"
sha=0123456789abcdef0123456789abcdef01234567
ap() { # ap <file> <repo> <pr> <sha> <at> <result> <notes> [more]
  printf '{"schema":"roma.review-approval/1","repo":"%s","pr":%s,"head_sha":"%s","reviewer":"r","reviewed_at":"%s","result":"%s","notes":"%s"%s}\n' \
    "$2" "$3" "$4" "$5" "$6" "$7" "${8:-}" > "$f/reviews/approvals/$1"
}
t=2026-12-12T09:30:00Z
ap o-x-1-0123456789ab.json O/X 1 $sha $t pass ""
ap o-x-2-0123456789ab.json O/X 2 $sha $t changes-requested n ',"review_kind":"independent"'
ap o-x-3-0123456789ab-same-session.json O/X 3 $sha $t pass n ',"review_kind":"same-session"'
ap o-x-5-0123456789ab.json o/x 5 $sha $t pass n ',"evidence":{"runs":[]}'
ap é-ß-4-0123456789ab.json É/ß 4 $sha ٢026-12-12T09:30:00Z pass ""
echo "read me" > "$f/reviews/approvals/README.md"
rmdir "$f/reviews/approvals/dir"
compare_df approvals-good "$f" "check"
f=$(copy "$f" ap-bad); mkdir -p "$f/reviews/approvals/dir"
ap wrong-name.json o/x 1 $sha $t pass ""
ap o-x-5-0123456789ab.json o/x 5 $sha $t pass n ',"review_kind":"same-session"'
ap o-x-6-0123456789ab-same-session.json o/x 6 $sha $t pass '\u001c \u00a0' ',"review_kind":"same-session"'
ap o-x-7.json o/x 7 $sha $t pass n ",\"review_kind\":\"it's\""
ap o-x-8.json o/x 8 $sha $t pass n ',"review_kind":null,"extra":1'
ap o-x-15-0123456789ab.json o/x 15 $sha $t pass n ',"evidence":[],"review_kind":1'
ap o-x-16-0123456789ab.json o/x 16 $sha $t pass n ',"evidence":null,"evidences":{}'
ap o-x-9.json ox 9 0123 2026-12-12 maybe n
ap o-x-10.json o/x 10 ${sha^^} "$t\\n" pass n
ap o-x-11.json o/x 11 "$sha\\n" $t pass n
ap o-x-12.json o/x 1.5 $sha $t pass n
ap .o-x-13.json o/x 13 $sha $t pass n
ap o-x-14-0123456789ab.txt o/x 14 $sha $t pass n
echo '{"schema":"roma.review-approval/1"}' > "$f/reviews/approvals/fields.json"
echo '[]' > "$f/reviews/approvals/list.json"
echo '{' > "$f/reviews/approvals/bad.json"
sed -i 's/approval\/1/approval\/2/' "$f/reviews/approvals/o-x-9.json"
mkdir -p "$f/reviews/findings"; echo '[]' > "$f/reviews/findings/first.json"
compare_df approvals-bad "$f" "check"

# The grader part: one eval passes, one fails, and one can't be loaded.
f=$(copy "$tmp/st" ck-graders); tests "$f" 'pass'
for e in noid notask missing hook protected names lang weak; do rm -rf "$f/evals/c/$e"; done
compare_st ck-graders "$f" "check --all"
f=$(copy "$f" ck-graders-ok); rm -rf "$f/evals/c/badref"
compare_st ck-graders-ok "$f" "check --all" "check" "check --all --jobs 0"
f=$(copy "$f" ck-broken-eval); cp -r "$tmp/st/evals/c/notask" "$f/evals/c/"
compare_st ck-broken-eval "$f" "check --all"

tell
echo "parity passed: $runs runs with $($python --version), stdout and exit code identical"
