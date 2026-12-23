# Real work: is it faster, is it better?

[Tune-up trials](model-upgrade.md#trials) ask an agent what it would do. This
times and grades what it does, on two kinds of job ROMA's agents do daily:

| Job | The agent gets | Graded by |
|-----|----------------|-----------|
| review | A merged change, its description and the code around it | How many of the defects a later review confirmed in it are in its report |
| fix | A bug of ours and the code from just before its fix ([replays.md](replays.md)) | The fix's hidden tests, and a reader who looks for cheats |

Reviews carry the quality comparison. The bugs are nearly all solved every
time, so fixing can show a loss but no gain; the defects were all missed once,
by an author and by CI, so there is room both ways. Asked for by the studio
lead on 2026-12-22.

## When
At every model upgrade, as part of the tune-up. Three arms answer two questions:

| Arm | Model | Instructions |
|-----|-------|--------------|
| `before` | the old one | the old ones |
| `model` | the new one | the old ones |
| `after` | the new one | the reworked ones |

Given in this order, each arm is compared with the one before it: `model`
against `before` is what the upgrade brought, `after` against `model` what the
rework did. **Run `before` again, in the same rounds, while the old
model can still be started.** If it can't, compare with its latest record in
`results/work/`: `harness work show OLD.json NEW.json`. A record also says how
large a difference a rerun of its size could show, so read it before you spend
on trials.

## Steps
In a throwaway container, with clones of all repos beside this one (full
history: `git fetch --unshallow`) and Cargo's cache filled
([replay-run.md](replay-run.md#setup)). `ORG` holds the instructions an arm
reads: a clone of every repo, named as on GitHub. Keep it, and any other copy
of the repos, under `/srv/lab`, which `hide` covers.

```sh
cargo build --release --manifest-path crates/harness/Cargo.toml   # then: harness = crates/harness/target/release/harness
harness work prepare --arm before=/srv/lab/ORG --trials 3 --to /srv/lab/w --key /srv/lab/key.json   # keep the list it prints
tools/replay-lab.sh hide
/work/replay-lab.sh out /srv/lab/w ID ID ...     # one batch: up to 8 reviews, or 4 fixes
# one fresh agent per id, all of the batch at once
/work/replay-lab.sh back /srv/lab/w ID ID ...    # before the next batch
/work/replay-lab.sh unhide                       # after the last one
harness work sheets --key /srv/lab/key.json --from /srv/lab/w --to /srv/lab/s
# a fresh reader, or one per sheet; its answer goes into /srv/lab/s/JOB.read
harness work grade --key /srv/lab/key.json --from /srv/lab/w --read /srv/lab/s --read-by SESSION
```
Each agent's prompt, only the id changed:
```text
Read /work/ID/TASK.md and do the task it describes, following its rules exactly. Never call mcp__hearthbot__ tools.
```
- **Same batches for every arm.** Take ids in the printed order, reviews and
  fixes apart, and keep the machine free of other work: seconds include builds.
- **To compare instructions, use agents that don't load `AGENTS.md` by
  themselves**, or both arms read today's version too: a signed-in CLI started
  in the trial's folder. Claude Code's general subagents load it, so they
  compare models only. Its read-only `Explore` type doesn't, but it runs and
  writes nothing: tried once, it left the reply out.
- Time runs from the first read of `TASK.md` to the last write of `reply`. Don't
  open either before `grade` has run. If your runner says what a trial used,
  put tokens, tool calls and seconds, as three numbers, in the file `usage`.
- **Every trial counts.** If an agent stops without a reply, write one that
  starts with `NO REPLY` and says why: it scores nothing and has no time. An
  arm in which nobody replied names no model, so `--record` refuses it. One
  stopped by a usage limit or a tool failure is the exception:
  take its row out of the key and say so in the notes.
- A reader gets the sheets and the prompt "Read FILE and answer as it says", no
  arm, model or result. Have a second reader do the reviews: where the two
  differ, the score is a matter of opinion. Say in the notes whose answers
  were scored and how often the other differed.

Record with `--record NAME --date ... --runner ... --run-by ... --notes ...`,
in a later pull request than any change to the jobs. It saves scores, times and
which defect was found by which problem, no code and no reply: some of the
repos are all rights reserved.

## Reading the numbers
- Every comparison is within a job, so long jobs don't drown short ones and a
  missing trial doesn't look like speed. Time, tokens and calls compare as ratios.
- `p` comes from dealing the arms' names out again at random within each job;
  the range is a 95% interval. At p >= 0.05 it says "can't tell", which isn't
  "the same": the range shows what is still possible.
- Eight measures are tested, so now and then one differs by chance. Decide
  beforehand which one matters.
- `problems reported` is never called better or worse: nobody checks whether
  the others are right. A model that finds more by reporting everything shows
  there. The task caps the list at ten.

## The baseline of 2026-12-23
[results/work/2026-12-23-baseline.json](../results/work/2026-12-23-baseline.json):
the model in use then, each job twice (20 reviews, 8 fixes), every trial in the
file. Print it with `harness work show FILE`.

| | Came to | A rerun this size could show |
|--|---------|------------------------------|
| known defects found | 44 of 50, 88% | 12 points |
| a review takes | 155 s | 18% less or 21% more |
| bugs fixed | 8 of 8 | a drop to 38%, no gain |
| a fix takes | 215 s | 19% less or 24% more |

So next time, a fifth faster would show and a tenth wouldn't; four trials a
job instead of two bring that to about a seventh. More defects found can
only just show: 12 points up is all of them. Before that comparison, add harder
reviews and run this model on them too.

## How far to trust it
- These are ten changes and four bugs. The ranges say how the same jobs would
  come out again, not how other work would.
- The defects are those one reviewer found and proved. A good finding outside
  the list scores nothing.
- **Old changes may be in a newer model's training data**, with their fixes.
  A new model that suddenly finds everything needs newer jobs, not praise.
- `org/` holds today's instructions, which teach what past bugs taught. Pages
  that tell one of these defects are left out (`leave_out` in
  [work.toml](../tuneup/work.toml)), and so are the docs of the job's own repo,
  except `AGENTS.md`. Look for new ones before each baseline. The handbook's
  `review-before-merge.md` stays, because reviews start from it, though it
  describes the gate of `review-developmenthandbook-28` as it works since: that
  job is partly told.
- The clones are covered and GitHub is blocked in the shell; web tools are only
  forbidden.

## Changing the jobs
They are in [work.toml](../tuneup/work.toml). A new job is a merged change with
defects confirmed in the ledger ([reviews.md](reviews.md)), of the code and not
its tests or docs, or a replay whose tests ask no more than its task says.
A job whose text, commit or defects change no longer compares with older
results, and `show` refuses to; add jobs right before a baseline, not after.
