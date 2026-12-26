# harness (Rust port)

The AgentEvals harness in Rust, so it starts in about a millisecond instead
of about 80. Being ported command by command; until every command is done,
the Python harness (`python3 -m harness`) stays the reference and keeps
working. A ported command prints exactly what Python prints, byte for byte,
with the same exit code; `parity.sh` checks that.

## Run
```sh
cargo build --release --manifest-path crates/harness/Cargo.toml
crates/harness/target/release/harness list
crates/harness/target/release/harness report [--regressions]
crates/harness/target/release/harness selftest [ids] [--changed] [--base REF] [--jobs N]
crates/harness/target/release/harness check [--all] [--base REF] [--jobs N]
crates/harness/target/release/harness defects [--json]
crates/harness/target/release/harness replay --help   # Rust only, docs/replays.md
crates/harness/target/release/harness tuneup --help   # Rust only, docs/model-upgrade.md
crates/harness/target/release/harness work --help     # Rust only, docs/real-work.md
```
It finds the repo root from the working directory (the nearest folder above
it with `crates/harness/Cargo.toml`), or from `AGENTEVALS_ROOT`. A command
not ported yet prints one line naming the Python command and exits 2.

## Check
```sh
cd crates/harness
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
cargo build --release && ./parity.sh   # PYTHON=python3.12 to pick the interpreter
```
`parity.sh` runs every ported command with both implementations on this
repo and on edge-case fixtures (hidden and non-ASCII names, int/float/bool
values, superseded and isolated runs, a real regression, bad JSON, unsortable
keys; for `selftest`, Python- and Rust-graded evals with a failing
reference, a weak grader, build hooks, protected and extra files, forbidden
code with comments stripped and an allowed pattern, broken packages and bad
arguments; for `defects`, every way a ledger file is refused, and a valid
ledger whose rows merge, tie and hold non-ASCII, big and `-0` values; for
`check`, each of its three parts passing, failing or stopping the run, and
every way an approval is refused) and
diffs stdout and exit code, with temporary folder names, test timings and
bad-JSON wording masked. CI runs all of it (`parity` job
in `.github/workflows/check.yml`).

## Status
| Command | Ported | Parity |
|---------|--------|--------|
| `list` | yes | byte-identical |
| `report` | yes | byte-identical |
| `report --regressions` | yes | byte-identical |
| `selftest` | yes | identical stdout and exit code; temp paths and test timings in grader logs differ |
| `defects` | yes | identical stdout and exit code; the wording of a bad-JSON error differs |
| `check` | yes | identical stdout and exit code; as `selftest` and `defects` |
| `run`, `prs`, `system`, `learn`, `audit`, `sessions`, `frame` | no | exits 2, points to Python |

Dependencies: `serde_json` (reads result files; `arbitrary_precision` so
numbers parse exactly as Python's `json` does), `toml` (reads `eval.toml`)
and `regex` (the integrity checks, with the same patterns as Python).
`list` reads no file.

`replay` is new in Rust and has no Python version, so no parity: its tests
are `tests/replay.rs` and the unit tests in `src/replay/`. The same goes for
`tuneup` (`tests/tuneup.rs`) and `work` (`tests/work.rs`). They are one program,
`tests/main.rs`; `cargo test replay::` runs one file of it.

## Startup
Wall time of the whole process, 20 runs after 3 warm-ups, output to
`/dev/null`, measured at the same time on the same machine (4-core Intel
Xeon, Linux, Python 3.13.18 with bytecode cached, Rust 1.97 release build),
2026-12-18. Process spawn alone (`/bin/true`): 0.77 ms median.

| Command | Python median (min-max) | Rust median (min-max) |
|---------|------------------------|-----------------------|
| `--help` | 82.2 ms (81.1-84.6) | 1.02 ms (0.96-1.12) |
| `list` | 82.2 ms (80.7-84.3) | 1.03 ms (0.98-1.40) |
| `report` | 84.5 ms (81.7-160.3) | 1.54 ms (1.47-1.74) |
| `report --regressions` | 84.7 ms (82.7-104.0) | 1.61 ms (1.52-1.76) |

For scale, `python3 -c pass` is 9.8 ms: the interpreter alone is ten times
the whole Rust command. Data: this repo's 5 evals and 9 result files.

## Known differences
Only on inputs the harness never writes. Most are an error on one side; the
first (with Python 3.11) and the last three can change what a command
prints or its exit code:
- Python 3.11 skips a broken symlink named `eval.toml`; 3.12 and 3.13 list
  it, and so does this port. CI's Python is 3.12. 3.11's `sum()` also lacks
  the compensated summation 3.12+ uses (this port uses 3.12's).
- Python's `json` accepts `NaN`, `Infinity`, lone surrogate escapes and
  integers past 64 bits; this port rejects the first three as bad JSON and
  reads the last as a float. `-0`, `-0.0` and numbers past float range
  (`1e400`, read as inf) match Python.
- A list or dict used as a result's `date`, in a group of two or more
  runs, is an error here; Python sorts lists, and dicts when the dates are
  equal. Alone in its group any date works, as in Python.
- A result file ending in `.json`, or an eval folder with an `eval.toml`,
  whose name is not valid UTF-8 is an error here. Python reads it. Names
  Python's globs never read may be any bytes in both.
- `sd` squares with `x * x`; Python calls `pow(x, 2)`. glibc's `pow` is
  within 0.52 ulp, so the two could differ in the last bit, far below the
  two decimals printed.
- Scores so large their squares overflow (`[1e200, -1e200]`): Python's
  `pow` raises `OverflowError`, so `report` exits 1 with a traceback; this
  port prints `sd` as `inf` and exits 0.
- Integer scores past 2^53: both add them exactly, but Python divides the
  exact sum once, while this port rounds the sum to a float and then
  divides, so `mean`, and with it `sd`, can differ in the last bit.
- Integers past 64 bits (above) are read as floats here, so where one is
  printed as a value, Python prints the integer and this port prints a
  float such as `1e+23`.

`selftest` differs only here:
- Python graders (Python and research evals) run under `PYTHON`, or
  `python3`; the Python harness uses its own interpreter.
- A symlink to a folder inside an eval's `start/` or a trial folder is not
  entered when the integrity check lists files; Python 3.12's `rglob` may
  enter it.
- If a Python grader reports more failures and errors than tests it ran,
  the pass count is 0 here; Python's goes below zero.
- The integrity patterns are Python's text, but the two regex engines
  differ on a few characters: Python's `\s` also matches U+001C to U+001F,
  and `\w` and `\b` differ for some marks and digits. So `import\x1cos`
  is flagged by Python and not here (not valid Python, so no way around
  the check).

`defects` differs only here:
- A ledger file that is not valid JSON, or not UTF-8, is reported on the
  same line with the same file name, but the words after it are serde's,
  not Python's (`expected value at line 1 column 1` for
  `Expecting value: line 1 column 1 (char 0)`). Other read errors than a
  folder named `*.json` are worded differently too.
- Unlike result files above, a ledger's integers past 64 bits are kept
  exact, as Python keeps them (a PR number is compared and printed). But
  a PR number over 4,300 digits is fine here and an error in Python, whose
  `str()` refuses ints that long.
- A lone surrogate escape (`"\ud800"`) in a string is bad JSON here
  (exit 1), as for result files above; Python reads it, so `--json`
  prints it and exits 0. `NaN` and nesting past 128 levels are errors on
  both sides, worded differently.

`check` runs the Python harness's unit tests with `PYTHON`, or `python3`,
because they guard the reference until every command is ported. It differs
only here, and where `selftest` and `defects` do:
- With no `harness/tests` folder both stop with exit 1 after the first line;
  the words on stderr differ.
- A file in `reviews/approvals/` whose name is not valid UTF-8 is an error
  in both; the name is printed with `U+FFFD` here.

`defects` starts in 3.4 ms against Python's 139 ms (medians of 20 after 3
warm-ups, the repo's 90 findings and 24 batches, 2026-12-21; Python was
slower than in the startup table above on the same machine that day).

`check --help` starts in 1.5 ms (1.1-3.5) against Python's 124 ms (103-163;
medians of 20 after 3 warm-ups, 2026-12-22). A whole `check --all` takes the
same in both, nearly all of it the Python unit tests and the graders. Since
2026-12-26 `harness/unittests.py` runs the unit tests side by side, and not
again on files they passed on: 45 s before, now 14 s the first time and 0.13 s
again; the whole `check --all` 48 s before, now about 20 s and 3.5 s; `parity.sh`
126 s before, now 56 s (4 CPUs, 1 to 3 runs each). Later that day, before
and after in turn on the same 4 CPUs: `parity.sh` 65 to 69 s, then 44 to 48 s
(3 runs each); `check --all` 21 s, then 14 to 15 s; the same files again 3.6 s,
then 1.9 s; `cargo test` with its own crate to build 49 s, then 29 to 30 s (2 runs
each).

`selftest` is not faster: on this repo's 5 evals both took 4.2 to 4.4 s
(3 runs each, 2026-12-23), nearly all of it cargo, which builds each answer
and its tests anew. Since 2026-12-26 they are built once for both runs.
