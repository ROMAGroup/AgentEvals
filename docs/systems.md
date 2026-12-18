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
| scale-files | performance | status, commit, push, clone, fsck at 500 and 10,000 files: time grows no faster than the file count, peak memory under 32 MB + 4 KB per file, clone arrives whole |
| big-file-memory | performance | one 128 MB file: status, fsck, leaks and push stay under 48 MB; commit and clone under 48 MB + 1.25 x the file; clone byte-exact |
| parallel-land | concurrency | 8 agents land at the same moment, 3 rounds: nothing lost |
| race-same-file | concurrency | two agents land the same file: one wins, one refused |
| secret-refused | security | a public file with a key-shaped secret never commits or leaks |
| private-never-plaintext | security | private files never reach the remote in plaintext |
| journal-tamper | security | `sc audit` catches an edited journal entry |
| object-corruption | security | `sc fsck` catches a flipped byte |
| paths-and-line-endings | platform | CRLF, spaces, deep paths survive a land |
| windows-device-names | platform | `COM1`, `nul.txt`, `COM¹`, `LPT³` refused at commit (Source: SourceControl#17) |
| case-fold-collision | platform | `ς`/`σ`, `ſ`/`s`, case-only pairs refused at commit (Source: SourceControl#10) |

## scui probes
scui is SourceControl's UI engine (`ui/` there, docs/ui/engine.md). The
probes drive its `listbench` window (a 10,000-commit history list) on the
CPU path, with the budgets SourceControl set for "better than GPUI".
Linux only for now, and they need a display:
`xvfb-run python3 -m harness system run scui --checkout ../SourceControl`.
| Probe | Kind | Checks |
|-------|------|--------|
| first-frame | performance | first frame under 250 ms (median of 3) |
| idle-quiet | performance | idle window under 64 MB, at most 4 threads, 1 wakeup/s, 0.1% CPU |
| idle-no-redraw | correctness | nothing changes, nothing is drawn: 1 present and at most 3 frames in 3 s |
| scroll-cost | performance | scrolling every frame under 4 ms of CPU per frame |
| select-cost | performance | moving the selection every frame under 1.5 ms of CPU per frame |
| no-gpu-needed | platform | with the GPU path off, it opens and scrolls at 30 fps or more |
| auto-stays-on-cpu | correctness | automatic choice never asks for the GPU while frames are fast (ending on the CPU is not enough: with no usable GPU it always does) |

Process CPU time counts every thread, so on a software GPU (lavapipe) the
GPU path's work would show as CPU time; that is why the budgets are for the
CPU path. A real GPU, Windows and macOS are not probed yet.

## Findings
- 2026-12-12, Linux x86_64: landing slows as the remote collects branches.
  Median land: 6.5 ms at 10 branches, 22 ms at 300, 78 ms at 600, 215 ms
  at 1,200. With one reused branch, 300 commits of history cost only 8 ms.
  Branch count, not history, is the cause; agents create one branch per task,
  so this grows with every task.

- 2026-12-17, Linux x86_64: memory grew with file size. One 256 MB file
  peaked at 519 MB for `status`, 1,031 MB to commit a change and 774 MB to
  push or clone. SourceControl #54 hashes and reads objects without
  whole-file copies; #57 streams objects on push and clone. 128 MB file,
  before -> after: status 263 -> 7 MB, fsck 134 -> 6 MB, leaks 265 -> 8 MB,
  push 262 -> 6 MB (298 -> 131 ms), clone 262 -> 135 MB (432 -> 288 ms).
  10,000 files: push 2.2 -> 1.8 s, clone 2.2 -> 1.9 s, fsyncs per push
  24,212 -> 12,622; commit unchanged. `scale-files` and `big-file-memory`
  hold these numbers; CI's `systems` workflow runs them nightly against
  SourceControl's main.

## Not covered yet
Windows and macOS runs (the probes are ready; no runner has run them),
the network transport, the vault, governance approvals, the Git bridge, and
Dashboard (it has an HTTP API, not a CLI: it needs a probe context that
starts the server). scui is not in the nightly `systems` workflow yet: it
needs SourceControl's `ui/` on main and a display (`xvfb-run`) on the runner.
