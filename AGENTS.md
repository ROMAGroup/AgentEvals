# AgentEvals

Benchmarks how well AI agents, multi-agent workflows and agent skills make
video games, compares models across providers, and records what it takes to get
consistent quality and feel when different providers work on the same game.

Org context: read https://github.com/ROMAGroup/About/blob/main/AGENTS.md first.
Design and reasoning: [docs/design.md](docs/design.md).

This file is the single source of truth for agent instructions in this repo.
`CLAUDE.md` and `GEMINI.md` only import it. Edit this file, never those two.

## Status
First version: a harness that drives Claude Code, Codex CLI and Gemini CLI on
subscription plans, and three small evals. Do not build a framework ahead of
need: add the smallest thing the next eval requires. Standard-library Python
only unless a dependency clearly earns its place.

## Running
```sh
python3 -m harness list
python3 -m harness run <eval-id> --runner reference --trials 1 --no-save  # must score 1.0
python3 -m harness run <eval-id> --runner empty --trials 1 --no-save      # must score low
python3 -m harness run <eval-id> --runner claude --model <exact-id> --trials 5 --run-by <name>
```
Agent runners use the CLI's plan login, never API keys. Agents run with
permission prompts off, so only run them inside a VM, container or throwaway
user account. Read `docs/design.md` before changing runners.

## Layout
| Path | What goes there |
|------|-----------------|
| `harness/` | Run loop, grading, and how each provider CLI is called. |
| `evals/<category>/<id>/` | One eval per folder. Copy `evals/_template/`. |
| `results/` | One JSON file per run. Append-only. See `results/README.md`. |
| `docs/design.md` | How the system works and why. Update it when the design changes. |

## Adding an eval
1. Copy `evals/_template/` to `evals/<category>/<id>/`. Ids are kebab-case and
   never reused.
2. Fill in `eval.md` (metadata, what "done" means, how it is graded) and
   `task.md` (the exact prompt). Put starting files in `start/`, a working
   solution in `reference/`, and hidden `unittest` tests in `tests/`.
3. Prefer automated grading (tests, build passes, measured numbers). Use a
   rubric or human rating only for what code cannot check, and say so.
4. Run it with `--runner reference` (must score 1.0) and `--runner empty`
   (must score low) before opening the PR. Paste both outputs in the PR.
5. Never put real secrets, API keys or private game details in an eval. This
   repo is public.

## Changing an eval
- Any change to the prompt, starting state or grader bumps `version` in
  `eval.md`. Results from different versions are not comparable.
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
- Say what was not measured. "Not tested" is better than a guess.

## Before you open a PR
- Keep changes small and in scope.
- Update `docs/design.md` if you changed how the system works.
- Note open questions in the PR description instead of guessing.
