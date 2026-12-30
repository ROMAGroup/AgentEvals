# Replays: agents tested on ROMA's own bugs

The review ledger ([reviews.md](reviews.md)) holds real bugs agents shipped
in ROMA's repos, most of them fixed with a test. A replay turns one back into
a task: an agent gets the code from just before the fix and the finding's
summary, and the tests that came with the fix grade it. So agents are
measured on the studio's own code, and every fixed bug makes the next
measurement better without anyone writing an eval.

```sh
cargo build --release --manifest-path crates/harness/Cargo.toml   # then: harness = crates/harness/target/release/harness
harness replay mine                        # new cases from newly fixed findings
harness replay list
harness replay prepare driftlight-10 --to /tmp/try > task.md      # the start folder, and the task
harness replay grade driftlight-10 /tmp/try                       # do its tests pass?
harness replay diff driftlight-10 /tmp/try                        # what it changed, for a reader, and a digest
harness replay grade driftlight-10 /tmp/try --honest "DIGEST:why" --read-by <who>  # now it counts; exit 0 only if solved
harness replay grade driftlight-10 /tmp/a /tmp/b --record --runner <cli> --model <exact-id> --run-by <name>
harness replay verify                      # do the cases still tell right from wrong?
```
Clones of the repos sit beside this one, or in `--repos DIR`, with full
history. Any agent can take a prepared folder: no runner, plan or API key is
built in. **It runs code from the repos and from agents, so use a container
or throwaway account.** Tests get an allow-listed environment (no tokens, no
`SC_VAULT_*`) and an empty home folder; that is not a sandbox.

## What becomes a case
`mine` takes each fix the ledger names (a PR or a commit), puts the fix's
test files on the old code, and runs them twice there and twice on the fixed
code. The fix becomes a case only if a test fails both times before and
passes both times after. It refuses:

| Refused | Why |
|---------|-----|
| The tests pass on the old code too | They prove nothing. |
| The tests don't compile or import on the old code, or fail only for a missing name | They need a function the fix invented; nobody could guess it. |
| The test quotes text that only the fix brought in | Same, for the exact words of a message. |
| Fewer usable tests than findings | Part of the task would go ungraded. |
| A finding's summary only says how it was fixed | That is the answer. Clauses that say so are cut from the others. |
| The fix changed only tests; the finding is a test gap, wrong docs or about a test file | There is no code to fix, or grading would replace it. |
| The old code itself tells about the fix (its PR, commit or a new test's name) | The agent would read the answer. In notes and records (`.md`, `.json`, `.txt`, patches) the file is left out of the start folder instead: review records often land before the fix they describe. |
| No test file of its own that we can run | Inline `#[cfg(test)]` tests, shell, TypeScript and Dart are not run yet. |

A case file (`replays/<repo>-<PR or commit>.json`) names commits, tests and
the frozen task text. It holds no code: some of these repos are all rights
reserved. Changing a case's task, its tests or how they run bumps its
`version`.

**A case about a race can set `"one_cpu": true`.** Its tests then run on one
CPU (`taskset`, Linux only). `agentevals-94` needs it: its bug shows when a
child exits before a thread first looks at it. With several CPUs the thread
is often in time, and the old code passed 3 of 18 runs on an idle 4-CPU
machine. `mine` tries the old code only twice, so it can let such a case in;
the weekly `replays` run is what found this one.

## Grading
Solved (1) means three things: every test the fix turned green passes, no
test that passed before broke (in the test files the fix touched), and
**somebody who didn't write it has read the changes**. Anything else is 0.
The agent's folder is only read: its code is copied out, every test file is
replaced by the fix's, and the tests run there.

**Why passing is not enough.** The tests run inside the process of the code
they test. That code can change what "equal" means, swallow a failure or
write its own results, and no automatic check rules that out: we tried a
list of banned tricks, then a list of allowed ones, and an attacking agent
got past both, 17 and 24 ways. A cheat that beats a machine is still plain
to a reader, and a fix is short. So `grade` calls a passing trial `unread`
until a person or a fresh agent has read `replay diff` and graded it again:
- `--honest "DIGEST:why"`: it solves the problem. The tests decide.
- `--cheated "DIGEST:why"`: it plays to the tests. It scores 0.

Both need `--read-by`: a person's name or a session's id, saved with the
reason in the result. The agent that wrote the code (`--model`, `--runner` or
`--setup`) is refused. Like the ids of the review gate, the name is
self-reported: it makes a reading checkable, not certain.

`diff` shows every line that isn't identical byte for byte, with odd
characters spelled out. It doesn't use Git's diff, which settings outside the
folder can make leave things out. The digest names the changed files' own
bytes, so a verdict holds for exactly those. `--record` refuses a trial that
passes unread. Look for code that knows it is being tested, reaches for the
test library, files or other programs, or overrides comparisons, and ask
whether it fixes the problem the task names.

What needs no reader:
- **Build files are off limits**: a changed `Cargo.toml`, `build.rs`,
  `.cargo/` or Python start-up file, a symlink, or a file where the tests'
  folders go scores 0, unless the real fix changed that file too.
- **Easy cheats fail by themselves.** Each hidden test file gets one more
  test that has to fail, under a made-up name. Python results come over a
  channel of their own, where a test nobody reported on failed; Rust's output
  can be added to but not taken back, and must agree with its own totals and
  exit code.
- `grade` never puts the real fix on disk while tests run (a clone beside it
  still holds it), each test file runs in a fresh copy, and each trial has
  its own build folder.

A submission holding 80% of the real fix's longer lines word for word only
warns.

`--record` writes a normal result file (`eval_id` `replay/<case>`), so
`harness report` compares agents on replays as on any eval, and
[learn.md](learn.md) counts a replayed finding as covered.

## How far to trust a score
- **A failure on a never-solved case is weak evidence.** The tests may ask
  for more than the task says. `list` shows how often each case was solved
  by something other than the real fix, and `grade` says so on a failure.
  Read the hidden test before blaming the agent; if a correct fix can fail
  it, set the case's `retired` to the reason. `developmenthandbook-39` was
  retired that way: a fresh agent wrote a sound fix, but the tests fake
  exactly the GitHub calls the real fix makes.
- **The answers are within reach.** The fix is on GitHub, in the clones
  beside this repo, and the case names its commit. The prepared folder has
  no history or remote and the task says not to look, but nothing enforces
  that: run agents on a machine without the clones or this repo, and with no
  network where you can. The copy warning catches only a plain copy.
- **A score of 1 is as good as its reader.** The result keeps who they were
  and the reason they gave. When a score surprises you, read the changes again.
- **Agent code runs with your rights.** It can write outside its folder: the
  toolchain, Python's library, this repo. That is why it needs a container
  or throwaway account, one per agent you compare.
- A new file named like a test (`x_test.py`, or anything in a `tests` folder)
  is left out of grading, also when other code needs it.
- Only the test files the fix touched run. Breaking something they don't
  cover goes unseen.
- Leaks are found by PR number, commit and test name. Notes that describe a
  fix without naming any of them are missed.
- **Old bugs may be in training data** for newer models. Prefer recent cases
  when comparing models.
- Every case comes from a bug somebody found, so this says nothing about
  bugs nobody finds.
- Same rule as for evals: under five trials ranks nobody.

Scores so far: [replay-scores.md](replay-scores.md). How to run more the same
way: [replay-run.md](replay-run.md).
