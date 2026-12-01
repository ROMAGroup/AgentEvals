# AgentEvals design

Status: first version. The harness, three evals and the result format exist.
No real agent runs have been recorded yet. Sections marked **Weak spot** are
problems we have not solved; do not paper over them.

## Goals
1. **Benchmark** single agents, multi-agent workflows and skills on
   game-making tasks.
2. **Compare providers**: run the same tasks across models from different
   providers and report the difference with honest error bars.
3. **Cross-provider consistency**: when several providers work on one game,
   tell us what keeps the result coherent in quality and feel, backed by data.

Non-goals for now: a general-purpose eval framework, leaderboards, dashboards,
or anything the first few evals do not need.

## What gets evaluated
| Subject | Held fixed | Varied |
|---------|-----------|--------|
| Agent | eval, harness | model / agent tool |
| Workflow | eval, models | how agents are split and coordinated |
| Skill | eval, model | with vs without the skill (A/B) |

Skill and workflow evals are always comparisons against a baseline. A skill
score on its own means nothing.

## How a run works
1. Pick an eval (`evals/<category>/<id>/`) and a runner (`claude`, `codex`,
   `gemini`) plus an exact model id.
2. Copy the eval's `start/` into a fresh temp folder.
3. Run the provider's own CLI there, non-interactively, with `task.md` as the
   prompt. No human help during the run.
4. Copy the hidden `tests/` in after the agent finishes and run them. Score is
   the fraction of tests passed. The agent never sees the tests.
5. Repeat for N trials (default 5). Write one result file to `results/`.

Code: `harness/__main__.py` (run loop and grading), `harness/runners.py` (how
each CLI is called). Standard-library Python only.

## Running on subscription plans, not API keys
Runs use each provider's CLI signed in to Pranav's existing plans:

| Runner | CLI | Headless command |
|--------|-----|------------------|
| `claude` | Claude Code | `claude -p ... --output-format json` |
| `codex` | Codex CLI | `codex exec --json ...` |
| `gemini` | Gemini CLI | `gemini -p ... --output-format json` |

The harness strips API-key environment variables before launching a CLI, so a
stray key can't switch a run to pay-per-token billing without anyone noticing.

What this changes:
- **Budget is plan usage limits, not dollars.** Plans use rolling windows
  (for example a 5-hour window plus a weekly cap on Claude and Codex, a daily
  request cap on Gemini). A sweep will stall when a window runs out. The
  harness stops a run when it detects a limit, records it as `partial`, and
  keeps limited trials out of the scores so they don't count as model
  failures.
- **Evals compete with normal work.** Benchmark runs draw from the same pool
  as day-to-day use of these tools. Run sweeps overnight or when the plans are
  otherwise idle.
- **No per-run cost.** Results record wall time and trial counts instead of
  dollars. Token counts are not parsed yet.
- **Plan tiers differ.** Different plan tiers may serve different models or
  limits. Always pass `--model` with an exact id.

### Terms check (2026-12-01)
- **Anthropic: allowed for this use, with a caveat.** The Claude Code legal page
  says subscription login is for "ordinary use of Claude Code" and that plan
  limits "assume ordinary, individual usage of Claude Code and the Agent SDK".
  Running the unmodified `claude` binary with your own login on your own
  machine fits that. Pulling the login token out for use in other tools does
  not. Heavy scripted benchmarking is not addressed by name, so high-volume
  sweeps are a gray area. Source:
  https://code.claude.com/docs/en/legal-and-compliance
- **OpenAI (Codex) and Google (Gemini CLI): not verified.** Third-party guides
  confirm the headless commands work with a plan sign-in. None quoted
  OpenAI's or Google's own terms on automated use, and several advise API keys
  for automation. One source says Gemini CLI was replaced by "Antigravity CLI"
  for free and Google One accounts in June 2026. Read each provider's current
  terms before running sweeps on those plans.
- No prohibition on benchmarking was found. Anthropic's Consumer Terms and
  Usage Policy, and OpenAI's and Google's terms, were not read in full.

### Safety
Runners launch agents with permission prompts turned off
(`--dangerously-skip-permissions`, `--full-auto`, `--yolo`), because nobody
is there to approve them. The temp folder is only a working directory, not a
sandbox: an agent can still read or change anything your user account can.
Run evals inside a VM, container or a separate user account with no personal
files or credentials beyond the CLI logins.

## Grading, in order of preference
1. **Automated checks**: builds, tests pass, a scripted playthrough reaches
   a goal, measured numbers (frame time, input latency, memory).
2. **Rubric graded by a model**: only for things code cannot check, and only
   after the rubric has been checked against human ratings on a sample.
3. **Human rating**: blind and pairwise ("which of these two plays better?"),
   never a 1 to 10 score. Slow and costly, so used sparingly.

## Comparing providers
- Same eval, same harness, same prompt, N trials each.
- Report mean, spread and cost per success. Cost matters as much as score.
- Differences inside the noise are reported as "no clear difference".

**Weak spot: throughput.** Plans remove the dollar cost but not the limit.
The full matrix is providers × models × setups × evals × trials. Three
providers, two models each, two setups, 20 evals and 5 trials is 1,200 agent
runs per sweep, which will take days of usage windows. Plan:
- A small **smoke set** (the current 3 evals) runs on any harness change.
- The **full matrix** runs rarely and only when a decision depends on it,
  such as picking a default model.
- Drop a provider or model from routine runs once it is clearly worse.

## Cross-provider consistency
The aim is that code and content from different providers fit together, not
that the models behave identically. They will not.

What actually controls consistency, strongest first:
1. **Automated conformance checks**: tests, linters, formatters, engine API
   rules. These hold every provider to the same bar regardless of model.
2. **A shared written spec**: the game's design pillars (About repo), coding
   standards (DevelopmentHandbook) and a "feel spec" with concrete numbers
   (see below). Every agent reads the same files.
3. **Golden examples**: a few reviewed reference implementations agents can
   copy patterns from.
4. **Per-provider notes**: known quirks and prompt adjustments, kept in this
   repo and only added when a result shows they help.

How we measure it: run the same task with each provider against the shared
spec, then score each output against the spec and against each other
(conformance pass rate, style-check violations, divergence in tuned values).
The "advice" this repo gives is the per-provider notes plus which of the
levers above moved the numbers.

**Weak spot: "feel" is not directly measurable.** No single metric captures
game feel, and model-graded "does this feel good" scores are not reliable.
What we can do:
- Break feel into numbers that can be written down and checked: input to
  response latency, acceleration and friction curves, jump arc, animation
  timings, camera lag, hit-stop length. Put those numbers in a feel spec and
  test against them. This catches drift, not quality.
- Use blind pairwise human playtests for the part numbers cannot catch.
  These are slow, so reserve them for big decisions.
- Until the game has pillars and a feel spec, feel evals cannot be written.

## Other weak spots
- **No engine or game yet.** Game-making evals need something to build on.
  ROMA's engine does not exist, and models have no training data for a custom
  engine, so results on public engines will not predict results on ours.
  Start with small self-contained tasks that are graded by tests, then move to
  engine tasks once the engine has a stable API.
- **Agents editing their own benchmark.** This repo is updated by agents,
  which invites graders that are easy to pass. AGENTS.md separates grader
  changes from new results and bans editing an eval during its own run. A
  human should review every grader change.
- **Public tasks leak.** Evals in a public repo can end up in training data,
  which inflates later scores. Keep a small private holdout set once there are
  enough evals to matter.
- **Small samples.** Agents are noisy. Five trials is a floor, not a target,
  and still only detects large differences.
- **Model ids change.** Providers update models behind the same name. Record
  the exact id and date, and re-run baselines when a provider ships an update.

## Current evals
| Eval | Tests | What it shows |
|------|-------|---------------|
| `gameplay/platformer-jump` | 12 | Following a numeric feel spec exactly (coyote time, buffering, jump cut) |
| `gameplay/grid-pathfinding` | 9 | Correct, optimal, fast weighted A*; mostly a harness check |
| `engine/fixed-timestep-loop` | 10 | Core engine loop; mostly a harness check |

All three are in Python, chosen because grading needs no setup. They do not
test the engine's real language, multi-file work or anything visual. Two of
the three are well-known problems that strong models will likely ace. Expect
them to show whether the harness works, not to separate top models.

## Open questions
- What language will the engine use? Evals should move to it.
- Token counts per run: parse them from each CLI's JSON output.
- Multi-agent workflow and skill A/B runs are not supported by the harness yet.
