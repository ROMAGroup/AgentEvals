# AgentEvals

Evaluates ROMA's agents and ROMA's systems. Benchmarks how well AI agents,
multi-agent workflows and agent skills do studio work (games first), compares
models across providers, scores real PRs, tests systems such as SourceControl
directly, and learns from real failures what to test next.

Org context: read https://github.com/ROMAGroup/About/blob/main/AGENTS.md first.
How to work: https://github.com/ROMAGroup/DevelopmentHandbook/blob/main/AGENTS.md
Every PR: run Rivet's change passport first ([rivet.md](https://github.com/ROMAGroup/DevelopmentHandbook/blob/main/standards/rivet.md)), then
review it with a fresh subagent, record the verdict and merge with the handbook's
`tools/merge_pr.py` ([review-before-merge.md](https://github.com/ROMAGroup/DevelopmentHandbook/blob/main/standards/review-before-merge.md)).
Design and reasoning: [docs/design.md](docs/design.md).

This file is the single source of truth for agent instructions in this repo.
`CLAUDE.md` and `GEMINI.md` only import it. Edit this file, never those two.

## Status
Working harness that drives Claude Code, Codex CLI and Gemini CLI on
subscription plans, three Rust evals, replays of ROMA's own
fixed bugs, cheating detection, regression checks and
CI. Do not build a framework ahead of need: add the smallest thing the next
eval requires. Harness is standard-library Python 3.11+; evals are Rust first,
other languages allowed (Python is supported today).

## Fast loop for agents working here
1. Make the change.
2. `python3 -m harness selftest <eval-id>` after touching one eval (seconds).
3. `python3 -m harness check` before every PR: harness unit tests plus
   selftest of changed evals. `--all` checks every eval. CI runs the same
   on a PR and `--all` on `main`.
4. Paste the last lines of `check` in the PR. A PR without a passing check is
   not ready for review.
Never claim something works without running it. If a check fails, fix the
cause; never weaken a test, grader or integrity rule to get green.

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
```
Runners: `claude`, `codex`, `gemini` (plan login, never API keys), plus
`reference` and `empty` for checking graders. Agents run with permission
prompts off, so only run them inside a VM, container or throwaway user
account. Read `docs/design.md` before changing runners.

## Layout
| Path | What goes there |
|------|-----------------|
| `harness/` | Run loop, graders, integrity checks, results tools, runners. |
| `harness/tests/` | Unit tests for the harness, including planted cheats. |
| `crates/harness/` | Rust port of the harness, in progress; its commands print what Python prints (its README.md). |
| `evals/<category>/<id>/` | One eval package. Copy `evals/_template/`. |
| `results/` | One JSON file per run, written by the harness. Append-only. |
| `harness/prs.py` | Agent scoreboard: scores every PR in the org (docs/scoreboard.md). |
| `replays/` | One case per real fixed bug, written by `harness replay mine` (docs/replays.md). Never copy repo code into one. |
| `tools/replay-lab.sh` | Runs replay trials with the answers out of reach (docs/replay-run.md). Scores: docs/replay-scores.md. |
| `tuneup/` | What model upgrades are measured with: `situations.toml`, and `keep.toml`, the decisions a rework may not lose (docs/model-upgrade.md). |
| `reviews/` | Review ledger: defects found in merged PRs and the PRs reviewed (docs/reviews.md). Hand-written, one file per record. |
| `harness/audit.py` | Agent-infrastructure auditor (docs/audit.md). |
| `harness/sessions.py` | Session analyzer: where a session's time and tokens went (docs/sessions.md). |
| `systems/<name>/` | System evals: `system.toml` and `probes.py` per ROMA system (docs/systems.md). |
| `results/systems/` | Recorded system runs. Append-only, written only by `system run --record`. |
| `harness/learn.py` | Learning loop: predictors, eval and probe signal, eval drafts (docs/learn.md). |
| `docs/design.md` | How the system works and why. Update it when the design changes. |

## Adding an eval
1. Copy `evals/_template/` to `evals/<category>/<id>/`. Ids are kebab-case and
   never reused.
2. Fill in `eval.toml` (id, version, language, editable paths), `task.md`
   (the exact prompt) and `eval.md` (what it checks and doesn't). Put the
   starting crate in `start/`, a working solution in `reference/` (only the
   files that differ from start), and hidden tests in `tests/`
   (`tests/*.rs` integration tests for Rust, `tests/test_*.py` for Python
   and research evals, which grade a `report.json`; see docs/design.md).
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
- Never rank models or setups from a single trial. Report the trial count and
  spread next to every number.
- If you are an agent being evaluated, you must not edit the eval, its grader
  or its reference solution during that run.
- Integrity flags (see `harness/integrity.py`) zero a trial on a "fail".
  If a flag is a false positive, fix the rule in its own PR with a unit test,
  then re-run with `--supersedes`. Never edit the result. Never loosen a rule
  to rescue a score.
- Say what was not measured. "Not tested" is better than a guess.

## Before you open a PR
- Keep changes small and in scope.
- Update `docs/design.md` if you changed how the system works.
- Note open questions in the PR description instead of guessing.
