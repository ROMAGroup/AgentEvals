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
harness replay grade driftlight-10 /tmp/try                       # exit 0 only if solved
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
| The fix changed only tests; the finding is a test gap, wrong docs or about a test file | There is no code to fix, or grading would replace it. |
| No test file of its own that we can run | Inline `#[cfg(test)]` tests, shell, TypeScript and Dart are not run yet. |

A case file (`replays/<repo>-<PR or commit>.json`) names commits, tests and
the frozen task text. It holds no code: some of these repos are all rights
reserved. Changing a case's task or tests bumps its `version`.

## Grading
Solved (1) means every test the fix turned green passes and no test that
passed before broke; anything else is 0. The agent's folder is only read:
its code is copied out, every test file is replaced by the fix's, and the
tests run there. These score 0 whatever the tests say, unless the real fix
did the same: a changed build file (`Cargo.toml`, `build.rs`, `.cargo/`,
Python start-up files), a symlink, or added code that prints test totals or
touches `unittest`. Output that contradicts its own totals or exit code is a
crash, not a pass. Two things only warn, for a person to look at: added code
that ends the process, and a submission holding 80% of the real fix's longer lines
word for word.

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
- **The answers are public.** The fix is on GitHub and the case names its
  commit. The prepared folder has no history or remote and the task says not
  to look, but nothing enforces that: run agents with no network where you
  can. The copy warning catches only a plain copy.
- **Old bugs may be in training data** for newer models. Prefer recent cases
  when comparing models.
- Every case comes from a bug somebody found, so this says nothing about
  bugs nobody finds.
- Same rule as for evals: under five trials ranks nobody.
