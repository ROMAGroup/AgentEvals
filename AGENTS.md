# AgentEvals

Evaluates ROMA's agents and ROMA's systems. Benchmarks how well AI agents,
multi-agent workflows and agent skills do studio work (games first), compares
models across providers, scores real PRs, tests systems such as SourceControl
directly, and learns from real failures what to test next.

How ROMA works: read
https://github.com/ROMAGroup/DevelopmentHandbook/blob/main/AGENTS.md first. It is
enough to start, and says when to open more. This file adds to it.
Only this file holds agent instructions here; `CLAUDE.md` and `GEMINI.md`
import it.

## Status
A working harness that drives Claude Code, Codex CLI and Gemini CLI on
subscription plans, evals, replays of ROMA's own fixed bugs, cheating
detection, regression checks and CI. The Python harness uses the standard
library only (3.11+): CI installs no packages. It is moving to Rust
(`crates/harness/`): a new command goes there. Evals are Rust first. Add the
smallest thing the next eval needs.

## Check your work
```sh
python3 -m harness selftest <eval-id>   # one eval, seconds
python3 -m harness check                # before every PR: unit tests and changed evals; --all for every eval
(cd crates/harness && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test)   # after Rust changes
```
Paste the last lines of `check` in the PR.

## Running evals
```sh
python3 -m harness list
python3 -m harness run <eval-id> --runner claude --model <exact-id> --trials 5 --run-by <name>
python3 -m harness report                 # table of all results
python3 -m harness report --regressions   # exits 1 on a drop beyond noise
python3 -m harness prs --org ROMAGroup    # agent scoreboard from real PRs (docs/scoreboard.md)
python3 -m harness defects                # defect rate per agent from reviews (docs/reviews.md)
python3 -m harness frame shot.ppm --hud 40       # UI readability: seams, status-bar contrast
python3 -m harness audit <repo> --org-root <dir>   # agent-setup audit; --fix, --init (docs/audit.md)
python3 -m harness sessions <transcripts>          # time and tokens inside sessions (docs/sessions.md)
python3 -m harness system run sourcecontrol --checkout <dir>   # test a ROMA system (docs/systems.md)
python3 -m harness learn --board <scoreboard.json>             # what to add, retire, tune (docs/learn.md)
crates/harness/target/release/harness replay mine|list|prepare|grade|diff|verify   # agents on ROMA's own fixed bugs (docs/replays.md)
crates/harness/target/release/harness tuneup due|inventory|keep|prepare|grade      # do the agent instructions suit the current model? (docs/model-upgrade.md)
crates/harness/target/release/harness work list|prepare|sheets|grade|show           # is real work faster or better with another model or other instructions? (docs/real-work.md)
```
Runners: `claude`, `codex`, `gemini` (plan login, never API keys), plus
`reference` and `empty` for checking graders. Agents run with permission
prompts off, so only run them inside a VM, container or throwaway user
account. Rust evals are only graded on Linux; `--unprotected` elsewhere marks
the result (docs/design.md). Read [docs/design.md](docs/design.md) before changing runners or
grading, and update it when they change.

## Layout
| Path | What to know |
|------|--------------|
| `harness/`, `crates/harness/` | The harness in Python, and its Rust port; ported commands print what Python prints. |
| `evals/<category>/<id>/` | One eval. Copy `evals/_template/`. |
| `results/`, `results/systems/`, `results/work/` | Append-only, one JSON per run, written only by the harness. |
| `replays/` | One case per real fixed bug, written by `harness replay mine`. Never copy repo code into one. |
| `reviews/` | Review records and confirmed defects, hand-written ([docs/reviews.md](docs/reviews.md)). |
| `systems/<name>/` | Tests of a ROMA system ([docs/systems.md](docs/systems.md)). |
| `tuneup/` | Situations, standing decisions and real jobs for model upgrades ([docs/model-upgrade.md](docs/model-upgrade.md), [docs/real-work.md](docs/real-work.md)). |

## Adding an eval
1. Copy `evals/_template/` to `evals/<category>/<id>/`. Ids are kebab-case and
   never reused.
2. Fill in `eval.toml` (id, version, language, editable paths), `task.md`
   (the exact prompt) and `eval.md` (what it checks and doesn't). Put the
   starting crate in `start/`, a working solution in `reference/` (only the
   files that differ from start), and hidden tests in `tests/`
   (`tests/*.rs` integration tests for Rust, `tests/test_*.py` for research
   evals, which grade a `report.json`; see docs/design.md). A Rust eval also
   needs `judge/`: the tests call `proxy.rs`, which has the answer's public
   functions, and `host.rs` runs the answer in a process of its own. Copy the
   nearest eval's, name what you import from the answer (no `*`); what crosses is plain values (`harness/graded/wire.rs`).
   Prefer randomized inputs with a fixed seed so answers can't be hard-coded.
3. Prefer automated grading (tests, build passes, measured numbers). Use a
   rubric or human rating only for what code cannot check, and say so.
4. `python3 -m harness selftest <id>` must pass: reference scores 1.0 with
   no integrity flags, untouched start scores below 0.5.
5. Never put real secrets, API keys or private game details in an eval. This
   repo is public.

## Changing an eval
- Any change to the prompt, starting state or grader bumps `version` in
  `eval.toml`. Results from different versions are not comparable.
- Do not change an eval and add results that benefit from the change in the
  same PR. Graders change in one PR, new results in a later one.

## Keeping results honest
- Results are append-only. Never edit or delete a past result. If one is wrong,
  add a new result that says which one it supersedes and why.
- Record every run, including failures, crashes and runs you abandoned.
  Dropping bad runs is the fastest way to make this repo useless.
- Only the harness writes result files. Never hand-write or hand-edit one.
- Record the exact model id (`--model`), who ran it (`--run-by`) and any
  skills or workflow (`--setup`). The harness records the rest.
- Do not commit results from a run with a `-dirty` harness commit.
- Before you quote a full-mark score, read that answer in `answers/`: does it
  solve the task, or fit the tests? Grading can't tell those apart.
- Never rank models or setups from a single trial. Report the trial count and
  spread next to every number.
- If you are an agent being evaluated, you must not edit the eval, its grader
  or its reference solution during that run.
- Integrity flags (see `harness/integrity.py`) zero a trial on a "fail".
  If a flag is a false positive, fix the rule in its own PR with a unit test,
  then re-run with `--supersedes`. Never edit the result. Never loosen a rule
  to rescue a score.
