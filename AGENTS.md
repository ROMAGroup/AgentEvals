# AgentEvals

Benchmarks how well AI agents, multi-agent workflows and agent skills make
video games, compares models across providers, and records what it takes to get
consistent quality and feel when different providers work on the same game.

Org context: read https://github.com/ROMAGroup/About/blob/main/AGENTS.md first.
Design and reasoning: [docs/design.md](docs/design.md).

This file is the single source of truth for agent instructions in this repo.
`CLAUDE.md` and `GEMINI.md` only import it. Edit this file, never those two.

## Status
Skeleton. No harness code, no evals, no results yet. Do not build a framework
ahead of need: add the smallest thing the next eval requires.

## Layout
| Path | What goes there |
|------|-----------------|
| `evals/<category>/<id>/` | One eval per folder. Copy `evals/_template/`. |
| `results/` | One JSON file per run. Append-only. See `results/README.md`. |
| `docs/design.md` | How the system works and why. Update it when the design changes. |

## Adding an eval
1. Copy `evals/_template/` to `evals/<category>/<id>/`. Ids are kebab-case and
   never reused.
2. Fill in `eval.md`: the task prompt, the starting state, what "done" means,
   and how it is graded.
3. Prefer automated grading (tests, build passes, measured numbers). Use a
   rubric or human rating only for what code cannot check, and say so.
4. Run it at least once against a known-good reference solution so you know
   the grader can pass. Run it against an empty or broken attempt so you know
   it can fail.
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
- Record the exact model id, provider, agent or workflow, skill set, eval
  version, harness commit, trial count, cost and date. A result missing any of
  these is not a result.
- Never rank models or setups from a single trial. Report the trial count and
  spread next to every number.
- If you are an agent being evaluated, you must not edit the eval, its grader
  or its reference solution during that run.
- Say what was not measured. "Not tested" is better than a guess.

## Before you open a PR
- Keep changes small and in scope.
- Update `docs/design.md` if you changed how the system works.
- Note open questions in the PR description instead of guessing.
