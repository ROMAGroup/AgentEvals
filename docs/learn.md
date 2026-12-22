# Learning loop

`python3 -m harness learn` reads the evidence AgentEvals already has and
says what to add, retire and tune. It only proposes. Changes it suggests
land as PRs with before-and-after numbers, like any other change; nothing
rewrites an eval, probe or check by itself. Why: a system that tunes its
own tests to its own results drifts toward whatever is easy to pass.

```sh
python3 -m harness prs --org ROMAGroup --repos <list> --out board.json
python3 -m harness learn --board board.json
python3 -m harness learn --board board.json --draft drafts/   # starting folders for new evals
```

## What it answers
1. **Which PR traits predict trouble?** For each trait (size, kind, rework,
   red CI first, no CI, many files, merged within 10 minutes...) it
   compares the bad rate of PRs with and without it. Bad = a confirmed
   defect in the review ledger, or did not hold up on the scoreboard. Once
   any PR is reviewed, only reviewed PRs count: an unreviewed PR is
   "nothing found", not "clean". A trait is
   called predictive only when the 95% ranges don't overlap, and never with
   fewer than 5 bad PRs. A trait that predicts trouble is the evidence for
   a new scoreboard warning or auditor rule.
2. **Which evals still tell us anything?** An eval every model aces, or
   none passes, separates nothing: harden it or retire it. Needs 10+
   trials across 2+ models before any verdict.
3. **Which probes still earn their time?** A probe that failed caught
   something: keep it and pin the case. Security and correctness probes are
   never retired for being quiet; a quiet guard is a working guard. Only a
   slow, quiet performance or platform probe is moved to a weekly run.
4. **Which real failures have no eval yet?** Review findings, reverted or
   fixed-up PRs, merged PRs with a failing playtest, and failing probes.
   An eval or probe covers one by naming it: `Source: Repo#12`; a replay
   ([replays.md](replays.md)) covers the findings it lists. Run
   `harness replay mine` first: it makes the case itself.
   `--draft` writes a starting folder for each; a person or agent reduces
   it to a small task with hidden tests and opens a PR.

## First run, 2026-12-12
110 merged PRs in 6 public repos, 90 days: 1 did not hold up. No trait can
be called predictive from 1 bad PR. That is the finding: "CI green and not
reverted" almost never fails, so it cannot tell good PRs from bad. Defects
found by independent review (docs/reviews.md) are the signal this needs.
No agent eval has any recorded runs yet, so no eval can be judged.

## With independent review, 2026-12-12
28 reviewed PRs, 15 with a defect (54%), against 1 of 110 failing the
"held up" test: review is the signal, CI-green is not. No trait separates
yet; the closest is size (L/XL 12 of 17 bad, others 3 of 11). Defects by
kind: logic-bug 9, security 6, test-gap 3, weakened-check 2, ci 2.
Two SourceControl findings were pinned as probes the same day
(`windows-device-names`, `case-fold-collision`): both fail on `main` and
pass on the open fix PRs (#27, #24).
