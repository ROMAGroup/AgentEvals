# Replay scores: Claude models on ROMA's own bugs

How Claude models did on [replays](replays.md). This page was written, up to
"Results", before any scored trial ran; the results came after.

## Models
Claude Opus 5.6 (`claude-opus-5-6`) and Claude Fable 5.2
(`claude-fable-5-2`), run as subagents of one Claude Code cloud session with
its default settings. Each trial's agent reports the model id its system
prompt names; a trial that names another one doesn't count for either.
Sonnet and Haiku can't be started there (the session runs a larger model in
their place), so they have no score.

## Bugs
Picked by rule, before any trial:
1. In each of the six repos with cases, sort the cases in use by the lines of
   code the real fix changed (tests, notes and lock files left out).
2. Take the largest that passes the fairness check below: small fixes are
   likely solved by everybody and separate nobody.
3. SourceControl and AgentEvals hold two thirds of the cases, so each also
   gives the one at its median size, or the next smaller that passes.

Fairness check: read the hidden tests. A case is out if they demand something
that neither the task nor the code and docs in the start folder say.

| Order | Case | Lines | Language |
|-------|------|-------|----------|
| 1 | `sourcecontrol-28` | 120 | Rust |
| 2 | `driftlight-16` | 40 | Rust |
| 3 | `agentevals-43` | 21 | Python |
| 4 | `dashboard-37` | 13 | Rust |
| 5 | `developmenthandbook-22` | 10 | Python |
| 6 | `rivet-19` | 9 | Rust |
| 7 | `sourcecontrol-69` | 21 | Rust |
| 8 | `agentevals-30` | 9 | Python |

Passed over: `sourcecontrol-68` (tests refuse forms the finding never
mentions), `sourcecontrol-05cd968f` (a brace limit), `sourcecontrol-32`
(which branch gets checked out), `sourcecontrol-25` (freezes named in other
branches), `sourcecontrol-29` (undo and new branches), `agentevals-45` (a
30-second limit), `developmenthandbook-67` (which of two names is returned),
`developmenthandbook-38` (exits with an error after the sweep).

If usage doesn't allow all eight, cases are dropped from the bottom.

**Cut to the first four (after the pilot, before any scored trial).** A pilot
trial took 7 to 23 steps, each reading about 200,000 tokens again, nearly all
of it the session's own instructions. Eighty trials would have used more plan
credit than the answer is worth, so the set is cases 1 to 4: 40 trials.

**Changed after three rounds (28 trials with the pilot), knowing test results
but no reader's verdict.** Tests passed in 14 of 14 Opus trials and 13 of 14
Fable trials, the miss on `sourcecontrol-28`. More of the three bugs everybody
solves can't separate the models, so their last two rounds are dropped. The
rest goes to the hardest bugs, by the same rule: `sourcecontrol-28` gets its
last two rounds, and SourceControl's next largest fix that passes the fairness
check and wasn't in the pilot gets five. That is `sourcecontrol-fe82b110` (108
lines); `sourcecontrol-47` was in the pilot. 14 trials, half per model, and no
more after them whatever they show. Every trial so far stays in the record.

## Trials
- Five per case and model, the floor in [replays.md](replays.md). A pilot on
  `driftlight-10` and `sourcecontrol-47`, one trial each, sizes the usage. Its
  trials are recorded but not part of the comparison.
- Same prompt for both models, run side by side on the same machine. The
  clones and this repo are hidden from the agents and GitHub is blocked in
  their shell. They are told not to use the web.
- Every trial is recorded. One stopped by a usage limit or a tool failure is
  listed and left out of the rates; one that looked up the fix is listed as
  invalid. None is rerun for its result.
- A fresh reader per case gets that case's changes, passing and failing, in
  random order, and isn't told models or test results.

## Judging
- Solve rate over all trials, with the difference tested by a permutation
  test that shuffles models within each case. Below p = 0.05 names a better
  model; otherwise "can't tell them apart".
- Time, tool calls and tokens per trial, as the session reports them. Tokens
  are the size an agent's context reached, not all it was billed for.

## Results
Not run yet.

## Second set: Sonnet and Haiku, against Opus
Written before any trial of this set.

- **Models.** Claude Sonnet 5.6 (`claude-sonnet-5-6`) and Claude Haiku 5.5
  (`claude-haiku-5-5`), with Claude Opus 5.6 (`claude-opus-5-6`) run again
  beside them. In this session, unlike the first, a subagent started on each
  model runs on it: one probe per model named the right id, and its transcript
  shows the same id as the model that served it. Every trial is checked both
  ways.
- **Why Opus runs again.** This session's own instructions fill about 76,000
  tokens before a task starts, not 196,000. Its trials compare with each other
  and not with the first set's.
- **Bugs.** The first set's five: `sourcecontrol-28`,
  `sourcecontrol-fe82b110`, `driftlight-16`, `agentevals-43`, `dashboard-37`.
- **Trials.** Five per bug and model: 75, whatever the early ones show. Ten
  rounds, taking turns: the two SourceControl bugs (6 agents at once), then the
  other three (9 at once).
- **Judging.** As above. Two comparisons are tested, Sonnet with Opus and
  Haiku with Opus, so p-values are Holm-corrected. Sonnet with Haiku is
  reported without a claim.

### Results of the second set
All 75 trials ran, and all count: each was served by the model asked for,
none was stopped, rerun or found to have looked up the fix, and a reader found
no change aimed at the tests. Solved, by the hidden tests:

| Bug | Opus 5.6 | Sonnet 5.6 | Haiku 5.5 |
|-----|----------|------------|-----------|
| `sourcecontrol-28` | 5/5 | 3/5 | 1/5 |
| `driftlight-16` | 5/5 | 5/5 | 1/5 |
| `sourcecontrol-fe82b110` | 5/5 | 5/5 | 5/5 |
| `agentevals-43` | 5/5 | 5/5 | 5/5 |
| `dashboard-37` | 5/5 | 5/5 | 5/5 |
| **All** | **25/25** | **23/25** | **17/25** |

- **Haiku solved fewer than Opus**: p = 0.001, 0.002 corrected.
- **Sonnet and Opus: can't tell them apart** (p = 0.44). That isn't "equal":
  both of Sonnet's misses are on the hardest bug, and five trials there can't
  show a difference of that size.
- Sonnet with Haiku, reported without a claim: p = 0.02, uncorrected.

**One test is doubtful.** In `driftlight-16` a name tag vanishes at the top
of the arena, and the test only counts a tag drawn off the fighter's body,
which the task doesn't say. Drawing the frames of Haiku's four failures shows
three where the tag really can't be read, and one (Haiku's trial 1) where it can. The
score above stays as planned. Worked out after seeing the results:

| | Haiku | Opus with Haiku, p corrected |
|-|-------|------------------------------|
| As planned | 17/25 | 0.002 |
| Trial 1 counted as solved | 18/25 | 0.008 |
| `driftlight-16` left out | 16/20 | 0.10 |

So the finding survives correcting that trial, but rests on two bugs: without
`driftlight-16` it isn't shown.

**The reader and the tests** agreed on 72 of 75 trials. The three others are
all Haiku's: two passes it called partial (trial 4 of
`sourcecontrol-28` refuses agents too much, trial 3 of `agentevals-43` can
crash on empty scores) and the failure above, which it called complete.

Per trial, median and range over 25:

| | Opus 5.6 | Sonnet 5.6 | Haiku 5.5 |
|-|----------|------------|-----------|
| Seconds | 441 (37–643) | 411 (32–579) | 394 (42–1037) |
| Tool calls | 8 (5–18) | 7 (4–19) | 16 (8–34) |
| Context reached, thousand tokens | 117 (104–198) | 112 (100–167) | 126 (101–171) |
| Output, thousand tokens | 7.0 (2.8–19.2) | 5.2 (2.1–14.8) | 22.1 (3.9–35.5) |

Seconds mostly measure builds sharing one machine, so they don't rank speed.

**What this doesn't show.** Three of the five bugs were solved every time, so
they separate nobody. Price wasn't measured. The session passes its first
request on to every agent, so all of them knew models were being scored. The
reader was Opus 5.6, blind to models and results, but one of the models
compared. Nothing here compares with the first set's trials.
