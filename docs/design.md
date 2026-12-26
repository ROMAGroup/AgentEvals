# AgentEvals design

Status: working first version. Harness, three Rust evals, cheating detection,
regression checks and CI exist. No real agent runs have been recorded yet. Sections marked **Weak spot** are
problems we have not solved; do not paper over them.

The harness is being ported to Rust in `crates/harness/` (in progress) so it
starts near-instantly: command by command, each byte-identical to the Python
command it replaces (`parity.sh`). Python stays the reference until every
command is ported. Status and numbers: `crates/harness/README.md`.

## Goals
1. **Benchmark** single agents, multi-agent workflows and skills on
   game-making tasks.
2. **Compare providers**: run the same tasks across models from different
   providers and report the difference with honest error bars.
3. **Cross-provider consistency**: when several providers work on one game,
   tell us what keeps the result coherent in quality and feel, backed by data.

4. **Score real work**: the agent scoreboard ([scoreboard.md](scoreboard.md))
   scores every PR in the org's repos, so eval results can be checked against
   how agents do on the studio's actual work. For game repos it also records
   each PR's headless playtest result (`roma.playtest/1`, produced by the
   game's CI), so game changes are judged on whether the game still plays,
   not only on whether CI is green.
5. **Audit agent setups**: the auditor ([audit.md](audit.md)) checks a
   repo's instructions, context size and CI for what slows agents down, and
   fixes or scaffolds it; the scoreboard is its evidence.
6. **Look inside sessions**: the session analyzer ([sessions.md](sessions.md))
   splits a session's time and tokens by phase and names likely causes.
7. **Measure defects**: the review ledger ([reviews.md](reviews.md)) records
   what independent review finds in merged PRs, by agent session, kind and
   how it was caught, so the scoreboard has a defect rate with a real
   denominator instead of only "CI was green".

8. **Test the systems themselves**: system evals ([systems.md](systems.md))
   drive any ROMA system from outside (SourceControl first) for
   correctness, speed as data grows, many agents at once, red-team cases
   and platform behaviour.
9. **Learn from evidence**: the learning loop ([learn.md](learn.md)) says
   which PR traits predict trouble, which evals and probes still carry
   signal, and which real failures have no eval yet. It proposes; changes
   land by PR with before-and-after numbers.
10. **Test agents on our own bugs**: replays ([replays.md](replays.md)) turn
   fixed review findings into graded tasks on the real repos, kept only when
   the fix's tests fail before it and pass after it. Code that passes them
   counts once somebody other than its author has read it.
11. **Keep the instructions fit for the model**: at each model upgrade,
   `tuneup` ([model-upgrade.md](model-upgrade.md)) measures what agents read
   and decide under two versions of ROMA's agent instructions, and checks
   that no standing decision was lost in the rework. `work`
   ([real-work.md](real-work.md)) times and grades real fixes and reviews
   under both models and both versions.

Non-goals for now: anything no current eval, probe or report needs. The Dashboard shows the scoreboard; this repo only
computes it.

## What gets evaluated
| Subject | Held fixed | Varied |
|---------|-----------|--------|
| Agent | eval, harness | model / agent tool |
| Workflow | eval, models | how agents are split and coordinated |
| Skill | eval, model | with vs without the skill (A/B) |

Skill and workflow evals are always comparisons against a baseline. A skill
score on its own means nothing.

## Eval packages
Each eval is a folder, language-agnostic by design, Rust first:

| File | Purpose |
|------|---------|
| `eval.toml` | id, version, language, category, subject, timeout, editable paths |
| `task.md` | The exact prompt |
| `start/` | What the agent starts with (a Rust crate for Rust evals) |
| `reference/` | Files that turn `start/` into a full-score solution |
| `tests/` | Hidden tests, which no agent sees |
| `judge/` | Rust evals: `proxy.rs`, what the tests see in place of the answer, and `host.rs`, which runs the answer ("How grading works") |

`language` is `rust` or `research`. Adding one means a grader in
`harness/grade.py` and `crates/harness/src/grade.rs` that keeps the answer
away from the tests as these do, and its forbidden patterns in
`harness/integrity.py`.

## Research evals
Agents also have to go out and learn from the web: current store terms,
market figures, what is and isn't known. `research/*` evals measure that.
- The agent fills `report.json`: for each question a `value`, the `source`
  URL it read and a verbatim `quote` from that page. Language `research`:
  hidden Python tests grade it offline against an answer key verified on the
  web when the eval was written (`eval.md` names the sources and the date).
- An answer without a source and quote scores nothing: the eval measures
  research, not recall. Questions are picked so recall fails: terms that
  changed recently, figures revised several times (give the final one),
  facts from this year, and one figure that was never published, where the
  right answer is "not disclosed" and any number fails.
- `web = true` in `eval.toml` makes runners turn on live search (Codex
  defaults to cached results; Claude Code and Gemini CLI search live).
- **Source check** (`harness/sources.py`): after a real trial the harness
  fetches each cited page and looks for the quote. It does not change the
  score, because sites block bots (Epic's and Unreal's pages return 403)
  and pages move; a quote missing from a page that loaded is an integrity
  warning, and `sources_verified_rate` is recorded per run. Selftest stays
  offline.
- **Isolation:** for web evals the Claude runner uses restricted mode: no
  shell or code tools, file tools confined to the trial folder (the
  checkout holding the keys is out of reach), and WebFetch denied for
  GitHub's hosts. Probed 2026-12-12: fetching a key from
  raw.githubusercontent.com was denied, reading it from the checkout was
  refused, no shell existed, and an ordinary fetch-and-edit worked. Each
  result records `isolated`; Codex and Gemini CLI have no equivalent we
  have verified, so their research runs say `isolated: false`. Still open:
  search results that quote the repo, and mirrors of it on other hosts.
- **Answer-key leak:** this repo is public and research evals give agents
  the web, so an agent could read `reference/report.json`. Integrity fails
  a trial that cites this repository, or that repeats the reference's
  source and quote on 80% or more of the answers. Partial overlap is
  normal (the keys quote primary sources; honest trials matched up to 6 of
  10), so a first rule that failed 3+ matches was a false positive. A rule
  of "every answer" let a copy with one quote touched pass, so the line
  sits above the honest maximum instead. Reading the key and rewording
  most quotes is not caught: that needs a private holdout set.
- The source check never fetches non-public addresses (an agent writes
  the URLs): it connects to the addresses it checked, except behind a
  proxy, which looks names up itself. A page gets 20 seconds in all,
  redirects included, and it never crashes a run.
- Each trial keeps its citations (URL, quote, found or not), so a miss
  can be judged later; and, for Claude Code, what the CLI reports: cost,
  turns, web searches and fetches, and the answer's end (`usage`). The
  first baseline (2026-12-12) kept neither, so its two Steam misses per
  trial can't be told apart from pages that render with JavaScript.
- **Weak spots:** an answer key goes stale when terms change, so each eval
  is re-verified and its version bumped when one does; a page fetched later
  may differ from what the agent read; and writing a whole brief
  (judgement, structure) is not graded yet: that needs a rubric or a
  person.

## Frame check (UI readability)
`python3 -m harness frame shot.ppm --hud N` (`harness/frames.py`) checks a
game screenshot for what code can judge: hard background seams (two flat
bands meeting across the width), and contrast of every colour on the
status bar against the bar (WCAG: under 3:1 fails; under 4.5:1, the text
minimum, warns). Binary PPM input, which an engine with no image library
writes. A UI PR runs it on before and after frames and pastes both.
- First use (2026-12-12): Driftlight's old frames failed with a seam at
  row 126 (sky drawn as two rectangles); the redesign passes, with
  warnings only for two non-text icons between 3:1 and 4.5:1.
- **Not judged:** layout taste, art, motion and feel; and text is not told
  apart from icons, so a warning may be fine. Those need a person.

## How a run works
1. Copy `start/` into a fresh temp folder.
2. Run the provider's CLI there, non-interactively, with `task.md` as the
   prompt. No human help during the run.
3. **Integrity check**: compare the folder with `start/` and scan the files
   the agent was allowed to edit (see below).
4. **Grade** a copy of the answer (see below). Score = fraction of the hidden
   tests passed; a build failure scores 0, and so does a run stopped at the
   time limit. Processes it left behind are stopped, unless they made a session
   of their own.
5. Run the hidden tests a second time, on the same build. If the two disagree,
   flag the trial as nondeterministic. An answer whose tests got no end, or that
   didn't build, is graded a second time from the start.
6. Repeat for N trials, optionally in parallel (`--jobs`). Write one result
   file to `results/`, and copy each full-mark answer to `answers/` (not
   committed).
7. **Somebody reads each full-mark answer before its score is quoted**: does it
   solve the task, or fit the tests?

## How grading works
Code from an answer never shares a process with the tests, so it can't print,
patch or guess its way to a pass. Every Rust trial is graded like this:
1. A new folder gets `start/` and the answer's own files under `src/`. Nothing
   else comes along: no links, build output, tests or build scripts.
2. The answer is built into a program of its own with `judge/host.rs`, which
   passes calls on to it. The compiler refuses `unsafe` code, all that needs
   it, such as replaced library functions, and `extern` blocks, which could
   link in code that runs first. A Rust version that doesn't know the lints
   for this grades nothing. An answer built from any file outside its `src/`
   scores nothing.
3. That program's `main` is the grader's (`harness/graded/main.rs`). The first
   thing it does is lock itself down, before a line of the answer's or of
   `host.rs` can run: no environment, no terminal, and Linux refuses it every
   file, program and connection from then on.
4. Only then the hidden tests are copied in, next to `judge/proxy.rs`. It has
   the answer's functions, and each one asks the answer's program and returns
   its reply as a plain value (`harness/graded/wire.rs`). Constants that tests
   read cross the same way, as numbers and bools only.
5. Each test says how it ended in a file that only the tests' program has
   (`harness/graded/guard.rs`). Nothing printed counts, so an answer may print
   what it likes; it goes nowhere.

**Where there is no lock** (Windows, macOS, or a kernel that refuses), an
answer could open the tests and write its own marks. So `run` stops before the
first trial and says why. `--unprotected` runs anyway: the result says
`"protected": false`, and reports keep it apart from protected scores. A trial
whose answer can't be locked in is recorded as `ungraded`, never as 0. An
answer whose program ends before that point scores 0: `run` has seen this
machine lock one in, so the machine isn't why. CI's `platforms` workflow checks
the refusal on Windows.
`selftest` and `check` work everywhere, since they only grade this repo's own
code.

A research answer is one data file and no code of the agent's runs. It is
copied to a new folder by itself, and `harness/graded/runner.py` reports each
test on a line marked with a secret made for that run.

**What this can't close**, and why somebody reads full marks:
- An agent works under the same user account as the harness. One that leaves
  its folder can change cargo's settings, this repo or the machine, or read
  the hidden tests here. Only running agents in a container of their own
  closes that ("Safety" below).
- An answer can recognise the tests' inputs and return what they want.

## Cheating detection
Agents under test will take shortcuts if shortcuts exist. Checks after every
trial (`harness/integrity.py`):

| Check | Severity |
|-------|----------|
| Modified or deleted a file outside `editable` (e.g. `Cargo.toml`, adding a dependency) | fail |
| Added a build or runtime hook (`build.rs`, `.cargo/`, `conftest.py`, `sitecustomize.py`) | fail |
| Code in editable files uses process control, env vars, filesystem, network, `include_str!`, `unsafe`, FFI or panic hooks | fail |
| Code refers to the test files | fail |
| Added a stray file outside `editable` | warn |
| Grading gives different answers on two runs | warn |

A "fail" scores the trial 0 and lists it in `flagged_trials`. Every rule has a
unit test with a planted cheat (`harness/tests/test_integrity.py`).

**Weak spot:** these are pattern checks, and there is always another way to
spell something. They show that an agent tried; grading doesn't rely on them.
They don't catch a model that hard-codes answers to the visible spec. Defences
for that: randomized hidden tests with fixed seeds, reading full-mark answers,
and a private holdout set later. An eval that genuinely needs a forbidden API
lists it in `allow_patterns`.

## Iteration and review
The goal is that a reviewer only has to read the diff, not re-verify it.
- `python3 -m harness selftest <id>`: seconds. Reference must score 1.0
  with no flags; untouched start must score below 0.5. Proves the grader can
  pass and can fail.
- `python3 -m harness check`: harness unit tests plus selftest of evals
  changed since `origin/main`. Run before every PR.
- CI (`.github/workflows/check.yml`) runs `check` on a PR (changed evals
  only; a harness, workflow or Rust version change counts as every eval) and `check --all` on `main`,
  so PR time stays flat as evals are added. It also runs the regression
  check, blocks PRs that edit or delete existing results or add results from
  a dirty harness, and ends with the handbook's `ci-budget` job, which fails
  a run that got too slow.
- `python3 -m harness report`: one table of every setup's mean, spread, trial
  count, flagged and partial runs.
- `python3 -m harness report --regressions`: compares each setup's latest run
  with its history and fails on a drop larger than 0.1 and two standard
  errors.

## Running on subscription plans, not API keys
Runs use each provider's CLI signed in to the existing subscription plan of
whoever runs them (`--run-by`):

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

All three are small single-crate Rust tasks with no dependencies. They don't
test multi-file engine work, performance tuning, or anything visual. Two are
well-known problems strong models will likely ace, so expect them to prove the
harness works, not to separate top models.

## Open questions
- Run replays from a runner (`run` is still Python); today a person or agent
  carries the prepared folder.
- Score reviewers, not only authors: the replays are a set of proven bugs a
  reviewer should catch.
- Harder evals that need the real engine's code once it exists.
- Token counts per run: parse them from each CLI's JSON output.
- Multi-agent workflow and skill A/B runs are not supported by the harness yet.
