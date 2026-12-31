# Agent scoreboard

Scores every pull request in the organisation's public repos and answers:
which agent and model ship work that holds up, and what it costs. Asked for by
the studio lead on 2026-12-12. Evals measure agents on set tasks; this
measures them on the studio's real work.

```sh
python3 -m harness prs --org ROMAGroup --days 90 --out scoreboard.json
```
`.github/workflows/scoreboard.yml` runs it daily, keeps the JSON as a 30-day artifact, and sends it to the
Dashboard's **Agents** page when the repository variable `DASHBOARD_URL` is
set. Nothing is committed: the scoreboard is live data.

**What it reads.** Four calls per PR (its totals, commits, files and playtest
job) and the lists of PRs, runs and commits. `--cache FILE` keeps the four for PRs closed
over a day ago and reads them again only when the PR's head or `updated_at`
changes, so a daily run costs about as much as the last day's work. CI that
is run again on a PR closed over a day ago doesn't change `updated_at`: a new
playtest result there goes unseen. The workflow keeps the file in GitHub's
Actions cache, also when a run is stopped; without it everything is read anew.

## What each PR gets
| Field | How |
|-------|-----|
| `agent` | `claude-code`, `codex`, `gemini`, `copilot` or `human`, from the branch prefix (`claude/`...), the PR body and commit trailers. Bot PRs (Dependabot) are skipped. |
| `model` | The `Co-Authored-By:` name on its commits that names a model (`Claude Opus 5.6`). `mixed` if commits disagree, `unknown` if an agent PR names none. |
| `author_login`, `agent_verified` | The account that opened the PR. `agent_verified` is true only for an agent-only account (`ROMA_AGENT_LOGINS`, default `roma-agent`; ROMA has no such account today): GitHub's word, not the trailers'. Such a PR with no markers is `unmarked-agent`. |
| `task` | The project thread or session id in the PR, if any, so prompts kept elsewhere can be joined later. |
| `ci` | Latest attempt of each workflow on the PR's last commit: `success`, `failure`, `pending` or `none` (repo had no CI). |
| `ci_red_runs` | Failed workflow runs across all the PR's commits. 0 = green first try. |
| `ci_minutes` | Wall minutes of those runs: the CI cost of the PR. |
| `hours_to_merge` | PR opened to merged. Agents work before opening, so this is review and CI time, not work time. |
| `reverted_by` | A commit on the default branch whose message says `This reverts commit <merge sha>` or starts `Revert "<title>"` or `Revert "<title> (#n)"` (a longer title is another PR). |
| `fixups` | Later merged PRs, opened within 14 days of the merge, whose title starts with a fix word (fix, repair, hotfix, revert, follow-up) and that name this PR (`#n`) in the title, or in a sentence that also says fix, fail, broke, bug, regress, wrong, crash or revert. |
| `held_up` | Merged, CI `success` or `none`, not reverted, no fix-ups. Unmerged PRs are not judged. |
| `agent_minutes`, `agent_tokens` | From `Agent-Time: 42 min` and `Agent-Tokens: 350000` lines in the PR body, if present. Null otherwise. |
| `rework_commits` | Commits pushed 2+ minutes after the PR opened: rework after review or red CI. |
| `ci_minutes_red`, `minutes_to_green` | CI minutes spent on failed runs; PR opened to its last green run. |
| `kind`, `size` | docs, ci, tests or code (code if mixed) from the changed paths; S <50, M <300, L <1000, XL lines changed. |
| `settled` | Merged 14+ days ago. Rates over settled PRs are the ones to trust; newer ones can still be reverted. |
| `playtest` | For a game repo: the headless playtest's summary on the PR's last commit (`result` pass, warn or fail, matches, failures by kind, warning kinds), read from the `roma.playtest/1` annotation of its CI job named `playtest` (interface version 1, in Driftlight's `INTERFACES.md`). `null` if the repo has none. A failing playtest fails that CI job, so `ci` and `held_up` already count it. |

Every group carries `held_up_ci`, a 95% Wilson range for its held-up rate,
and `comparisons` calls one model better than another only when their ranges
don't overlap. Also `by_kind`, `by_size` and `weekly` (merged and held up per
week and model). `--markdown` prints the tables for a CI summary.

Groups are per agent and model (`groups`) and per repo and agent (`by_repo`):
counts, held-up rate (all merged and settled only), reverts, fix-ups, merged
not green, green-first-try rate, median hours to merge, median lines changed,
CI minutes in total and per merged PR, PRs with a game playtest, and merged
PRs whose last playtest failed.

## What it misses
- **Agent time and tokens**, unless the PR reports them (lines above).
  Until most do, CI minutes and time to merge stand in for cost.
- **The prompt.** Not on GitHub; `task` is the join key.
- **Fix-ups that don't name the PR.** Strict by design: a missed fix-up beats
  a false one. Example: SourceControl #16 fixed a clash between #13 and #14
  without saying "fix" next to them, so it isn't counted.
- **Bugs found later by other means**, unless an independent review records
  them in the [review ledger](reviews.md): then the PR gets `defects` and
  is not `held_up`, and groups get a `defect_rate` over reviewed PRs. Work
  that held up only because nobody used it yet is still missed.
- **Game playtests in private repos** (rule below). Driftlight is public, so its
  own are read.
- **Which playtest warnings a PR introduced.** Each report lists every
  warning on that commit, including ones already on `main`.
- **Agents running under a person's account**, as all of ROMA's do.
  Detection relies on the markers above; an agent PR with none counts as
  `human`, and `agent_verified` is false everywhere.
- **Which session or model**, beyond the trailers, which GitHub doesn't check.

## Rules
- Public data only. A repo that isn't public is skipped and listed in
  `skipped_repos`, never read: this runs in a public repo's CI.
- The scoreboard keeps no PR bodies, logins or names; titles are cut to 200
  characters. The cache file holds commit messages, and is never published.
- Groups under 10 merged PRs are too small to rank. Say so next to any
  comparison, as for eval results.
- Scoring is pure (`score_repo`, `aggregate`) and tested on fake PRs in
  `harness/tests/test_prs.py`. A rule change needs a test.

## First run (2026-12-12, 6 repos, 90 days)
72 PRs, all Claude Code. Opus 5.5: 66 merged, 65 held up (1 fixed up:
SourceControl #15, fixed by #17), 91% green first try, median 3 minutes open
to merge, about 1.1 CI minutes per merged PR. Fable 5.2: 6 of 6 held up.
None settled yet (the repos are under 14 days old), so these are provisional.
