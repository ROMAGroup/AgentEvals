# System evals

Agent evals ask "how well does an agent do this task?". System evals ask
"does this ROMA system work, and how fast?". They drive a built program from
outside, in throwaway directories with fake data, and record pass/fail plus
numbers. SourceControl is first; any system with a CLI or API can follow.

```sh
python3 -m harness system list
python3 -m harness system run sourcecontrol --checkout ../SourceControl          # builds, then probes
python3 -m harness system run sourcecontrol --checkout ../SourceControl --no-build --probe parallel-land
python3 -m harness system run sourcecontrol --checkout ../SourceControl --record --run-by <name>
python3 -m harness system history sourcecontrol
```
Exit code 1 when any probe fails.

## Adding a system
`systems/<name>/system.toml`: `build` (shell command run in the checkout),
`binary` (path in the checkout; `.exe` is added on Windows), optional `what`,
`[env]` and `clear_env` (variables the probes must not inherit, such as the
person's own data store for that system). `systems/<name>/probes.py`: functions decorated with
`@probe(id, kind, version, what)` from `harness.systems`. A probe gets a
`ctx` with `ctx.run(...)`, `ctx.timed(...)`, `ctx.measure(...)` (time and
peak memory of one command) and a fresh `ctx.tmp`, and
returns `{"ok", "metrics", "notes"}` or raises `ProbeFailed`.

Kinds: `correctness`, `performance`, `concurrency`, `security` (red-team
cases), `platform`. Probes are stdlib Python so the same file runs on Linux,
Windows and macOS; the run records the OS, CPU count and Python version.

## Rules
- Bump a probe's `version` when you change what it does or its threshold.
  Numbers from different versions are not compared.
- A performance threshold says why it is that number, in a comment.
- Metrics named `*_ms` (time) and `*_mb` (peak memory) are compared with
  the last recorded run on the same kind of host; more than 25% worse is
  printed. Different hosts are never compared.
- Peak memory is the command's own peak resident memory: on Linux and
  macOS from the kernel's figure for the child, with Linux's `/proc` peak
  when that figure only shows the harness's own size; on Windows from the
  process handle. A budget says what it scales with (fixed, per file, per
  MB of file) and why.
- Results go in `results/systems/<name>/`, append-only, written only by
  `--record`, refused when either checkout is dirty.
- Fake data only. Secret-shaped test strings are built at run time from the
  documented example key shape, never real keys.
- A failing probe is a finding about the system: report it to that repo
  with the numbers. Never loosen the probe to get green.

## SourceControl probes
| Probe | Kind | Checks |
|-------|------|--------|
| roundtrip | correctness | landed files arrive byte-exact, unicode names, binary |
| conflict-refused | correctness | same file changed on both sides: exit 1, remote unchanged |
| undo-redo | correctness | undo restores history, second undo redoes |
| land-history-scaling | performance | land time as history grows 10 to 300 commits |
| land-branch-scaling | performance | land time as the remote fills with branches |
| commit-many-files | performance | commit, land and status with 2,000 files |
| parallel-land | concurrency | 8 agents land at the same moment, 3 rounds: nothing lost |
| race-same-file | concurrency | two agents land the same file: one wins, one refused |
| secret-refused | security | a public file with a key-shaped secret never commits or leaks |
| private-never-plaintext | security | private files never reach the remote in plaintext |
| journal-tamper | security | `sc audit` catches an edited journal entry |
| object-corruption | security | `sc fsck` catches a flipped byte |
| paths-and-line-endings | platform | CRLF, spaces, deep paths survive a land |
| windows-device-names | platform | `COM1`, `nul.txt`, `COM¹`, `LPT³` refused at commit (Source: SourceControl#17) |
| case-fold-collision | platform | `ς`/`σ`, `ſ`/`s`, case-only pairs refused at commit (Source: SourceControl#10) |

## Findings
- 2026-12-12, Linux x86_64: landing slows as the remote collects branches.
  Median land: 6.5 ms at 10 branches, 22 ms at 300, 78 ms at 600, 215 ms
  at 1,200. With one reused branch, 300 commits of history cost only 8 ms.
  Branch count, not history, is the cause; agents create one branch per task,
  so this grows with every task.

## Not covered yet
Windows and macOS runs (the probes are ready; no runner has run them),
the network transport, the vault, governance approvals, the Git bridge, and
Dashboard (it has an HTTP API, not a CLI: it needs a probe context that
starts the server).
