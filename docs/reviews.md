# Review ledger

Records what an independent review found in merged PRs, so the agent
scoreboard has a measured defect rate per agent session and model, not
only "CI was green and nobody reverted it". Asked for by the studio lead on
2026-12-12, after agents began self-merging with no second reviewer.

```sh
python3 -m harness defects          # defect rate per author session and model
python3 -m harness defects --json
```
`python3 -m harness check` validates the ledger, and `harness prs` joins it
into the scoreboard: each PR gets `reviewed`, `defects`, `defect_kinds`;
each group gets `reviewed`, `with_defects`, `defect_rate`. A PR with a
counted defect is not `held_up`, whatever CI said.

## Files
One JSON file per record, named by its `id`, so parallel reviewers never
conflict. Hand-written by the reviewer (these are not eval results).

`reviews/batches/<id>.json` — every PR a review looked at, defect or not.
This is the denominator; a finding whose PR is in no batch fails `check`.
```json
{"schema": "roma.review-batch/1", "id": "2026-12-12-a", "reviewed_on": "2026-12-12",
 "reviewer": "session_...", "prs": [
  {"repo": "ROMAGroup/SourceControl", "pr": 13, "author_session": "session_...",
   "author_model": "Claude Opus 5.6"}]}
```
`reviews/findings/<id>.json` — one confirmed defect.

| Field | Values |
|-------|--------|
| `repo`, `pr` | The merged PR that introduced the defect. |
| `author_session`, `author_model` | From the PR's `Claude-Session:` and `Co-Authored-By:` trailers; `""` if none. |
| `kind` | `logic-bug`, `security`, `test-gap` (a test that doesn't test what it claims), `weakened-check`, `cross-repo` (a broken assumption about another repo), `docs-wrong`, `ci`, `data-loss`, `performance` |
| `severity` | `high`, `medium`, `low` |
| `caught_by` | `independent-review`, `author-later`, `ci`, `user`, `production` |
| `how` | `read`, `existing-tests`, `new-test`, `fuzz`, `manual-run`, `red-team` |
| `status` | `confirmed`, `fixed` (needs `fix`), `wont-fix`, `retracted` (not counted) |
| `fix`, `issue` | URL of the fix PR or the issue, or `""`. |
| `summary` | One or two sentences: what breaks, for whom, and the file. |

## Approvals before merge
`reviews/approvals/` holds the review verdicts for open PRs, any size,
which the `review-gate` check in every repo reads (DevelopmentHandbook
standards/review-before-merge.md). `check` validates them; `harness prs`
reports how long large PRs waited for a pass and which are waiting now.

`review_kind` is `same-session` when the session that wrote the PR ran the
review itself, with a fresh subagent (studio lead, 2026-12-21), and those
records need `notes` and a file name ending in `-same-session.json`, so
another session can still file its own verdict on the same head. Without
the field another session reviewed. Not
measured yet: whether same-session reviews let more defects through.

A pull request that only adds records waits for seconds of CI, not minutes:
the harness's own tests are left out when they passed on `main` with the same
files (`tools/tested.sh`), and both harnesses check the whole ledger. Changing
or deleting a record runs everything. Check records here first, in a second:
`crates/harness/parity.sh ledger` after a release build.

`evidence` holds what the verdict rests on: CI runs, commands, places in the
code, findings and what was not checked. The handbook's
`tools/review_record.py` writes it, and CI's `check` job compares every added
record with GitHub and the code. A record written before 2026-12-28 may lack it.

## Fix PRs
A fix PR for a finding, in the defect's repo, has the line
`Review-Finding: <id>` in its body, and the finding's `fix` is that PR's
URL. A pinned eval or probe for the finding names it with
`Source: <Repo>#<pr>` (docs/learn.md), so `learn` stops listing it.

## Rules
- Only confirmed defects: reproduced by a test that fails before the fix,
  or shown by a concrete failing input. Hunches go in the issue, not here.
- Record every PR the review looked at, including the clean ones, or the
  rate is inflated.
- Never edit a finding to change its meaning. If one was wrong, set
  `status` to `retracted` and say why in `summary`; it stops counting.
- Rates are per PR (a PR with three defects counts once in
  `with_defects`); `defects` counts them all. Authors with under 10
  reviewed PRs are too few to rank, as for evals.

## What it misses
- Defects in PRs nobody reviewed, and defects the review didn't find. A
  rate of 0 means "none found", not "none".
- Review depth differs: docs-only PRs get a lighter look than security
  code. `kind` and `severity` say more than the bare rate.
