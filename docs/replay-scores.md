# Replay scores: Claude models on ROMA's own bugs

How Claude models did on [replays](replays.md). This page was written, up to
"Results", before any scored trial ran. Four things changed later, each marked
where it stands: the set was cut after the pilot, and the bugs, the token
measure and the number of readers after round three. The results came last.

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
  random order, and isn't told models or test results. **Changed when the
  reading began:** three readers shared the seven cases, to use less.

## Judging
- Solve rate over all trials, with the difference tested by a permutation
  test that shuffles models within each case. Below p = 0.05 names a better
  model; otherwise "can't tell them apart".
- Time, tool calls and tokens per trial, as the session reports them. Tokens
  are the size an agent's context reached, not all it was billed for.
  **Changed after round three:** the plan took them for everything read again
  on each step, until the numbers showed they weren't, and tool calls were new.

## Results
Run 2026-12-22. **On these five bugs the two can't be told apart.**

| Case | Opus 5.6 solved | Fable 5.2 solved | Opus, mean time | Fable, mean time |
|------|------|------|------|------|
| `sourcecontrol-28` | 5 of 5 | 4 of 5 | 500 s | 453 s |
| `sourcecontrol-fe82b110` | 5 of 5 | 5 of 5 | 757 s | 797 s |
| `driftlight-16` | 3 of 3 | 3 of 3 | 259 s | 309 s |
| `dashboard-37` | 3 of 3 | 3 of 3 | 332 s | 266 s |
| `agentevals-43` | 3 of 3 | 3 of 3 | 60 s | 72 s |
| **All** | **19 of 19** (83 to 100%) | **18 of 19** (75 to 99%) | 434 s | 431 s |

Ranges are 95% Wilson intervals, as if trials were independent; five bugs
give less certainty than that. The permutation test on solve rate gives
p = 1.0. In the pilot both models solved both bugs, once each.

- **The one miss** (Fable, `sourcecontrol-28`): an agent could still import a
  denied path on a branch that shares no history. The other nine closed it.
- **Reading:** three fresh Opus readers took all 42 changes, two of them more
  than one case. They found no cheating. They share a model with half of what
  they read, though they weren't told which half.
- **Speed:** no difference (Fable took 1.01 times as long, p = 0.95). Four to
  eight agents shared four cores, so times only compare within this page.
- **Context:** Fable's ended smaller, at 221,000 tokens on average against
  254,000 (p < 0.001, on the measure changed after round three). Both started
  near the same size: a one-command test agent ended at 196,639 for Fable and
  196,575 for Opus. Each step
  reads all of it again and both took about 10 steps, so this is no clear
  saving in usage. Billed tokens weren't visible.
- **Tests:** Opus added tests in all 19 trials, Fable in 15. Nobody asked for
  them, and this was noticed afterwards, so treat it as a hint.

### What to doubt
- The model ids are what each agent's system prompt named. The server's own
  record couldn't be read.
- The bugs were too easy to separate these models: 37 of 38 solved. Harder
  cases are needed, not more trials.
- One Fable trial on `sourcecontrol-fe82b110` saw part of another agent's fix
  in a process list. It says its own was already written, and its last edit of
  the code came 13 minutes before it finished. Leaving it out changes nothing.
- **What agents opened is mostly their word.** GitHub was blocked in their
  shells: `curl` and `gh` were refused before the pilot, and `gh` again as
  round four began. Web tools were only forbidden. A log of shell commands was
  meant to check them, but it skipped any command whose process number had
  been used before, so it thinned out from round one (09:30) and stopped at
  10:21, before round five. What it holds shows no agent reaching GitHub or
  the clones. It never saw files opened with an agent's own read tool.
- Before the last 14 trials a cleanup moved `/tmp` away by mistake. A new
  one was there when the agents ran, and no trial failed over it.
