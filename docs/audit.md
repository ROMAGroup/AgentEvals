# Agent-infrastructure auditor

Checks whether a repo is set up so agents finish simple tasks fast without
losing accuracy, then fixes what is mechanical or builds a starting setup.
Asked for by the studio lead on 2026-12-12 ("doesn't end up taking 3 hours
for simple tasks while still keeping it accurate and coherent").

```sh
python3 -m harness audit <repo>... --org-root <folder with sibling checkouts>
python3 -m harness audit <repo> --fix     # safe fixes, then audits again
python3 -m harness audit <dir> --init     # AGENTS.md, CLAUDE.md, GEMINI.md, CI; never overwrites
python3 -m harness audit <repo> --json
```
It reads files only and never runs the repo's code. Exit code 1 on any
`fail`. Score: 100 minus 10 per fail and 3 per warn; compare a repo with
itself over time, not repos with each other.

## What it checks
| Id | Why it costs time or accuracy |
|----|-------------------------------|
| `context-load` | Bytes an agent must read before any task: `AGENTS.md`, what `CLAUDE.md`/`GEMINI.md` import, and every link on a line that says read, first, before, always, "org context" or "how to work", followed 3 levels and across repos with `--org-root`. In a page-per-task table only rows like "Doing anything" count. Warn over 40 KB (~10k tokens), fail over 80 KB. |
| `duplicate-rule` | The same long line in two always-read files: read twice, and the copies drift apart. |
| `placeholder` | Template text left in always-read files (`<Repo name>`, a `TODO \| TODO` row). `TODO(owner)` and text in code are fine. |
| `broken-link` | A relative link in any Markdown file that points nowhere. |
| `agents-md`, `agent-stub` | No `AGENTS.md`, or a provider file that doesn't import it, so providers get different rules. |
| `fast-loop` | No commands, or only full-suite ones: agents rerun everything after each edit (handbook speed.md tier 1). |
| `hooks`, `permissions` | A hook that builds or tests on every tool call; a settings file allowing every shell command. |
| `ci`, `ci-timeout`, `ci-concurrency`, `ci-cache` | No PR CI; jobs without a timeout (a hang holds a PR for 6 h); no concurrency group (superseded pushes run to the end); Rust or npm without a cache when CI builds a project in place. |

| `doc-accuracy` | A path, `npm run` script, `cargo xtask` or `python3 -m` module that AGENTS.md names but the repo doesn't have. Skips routes, `owner/repo` names and files of another project ("impeccable's `SKILL.md`"). |
| `ci-parity` | A command PR CI runs that AGENTS.md never mentions: agents find out from red CI instead of running it first. |
| `stale-repo` | A link to a sibling repo that isn't in the org checkout: deleted, renamed or private. |

`--fix` creates missing provider stubs and adds `timeout-minutes: 10` and a
concurrency group (cancelling only superseded PR runs, never `main`) to PR
workflows. It changes no check, so accuracy can't drop.

Not checked here because `DevelopmentHandbook/tools/repo_standard.py` already
does: the `AGENTS.md` size budget, the `ci-budget` job, names of people.

## Evidence: before and after
The auditor's numbers say what agents must read and wait for; the scoreboard
(`harness prs`, docs/scoreboard.md) says what happened: green first try, CI
minutes, time to merge and, once PRs carry `Agent-Time:`/`Agent-Tokens:`
lines, how long the task took. A change to agent infrastructure should move
those, and must not lower the held-up rate.

### First run, 2026-12-12 (all six ROMA repos, main)
| Repo | Before | After `--fix` and the About fix | Always-read context |
|------|--------|------------------|---------------------|
| About | 91 | 100 | 3.3 KB, 1 file |
| AgentEvals | 91 | 100 | 8.8 KB, 2 files; 30.2 KB after adding the missing handbook link |
| Dashboard | 91 | 100 | 34.0 KB, 8 files |
| DevelopmentHandbook | 94 | 100 | 21.1 KB, 6 files |
| SourceControl | 91 | 100 | 36.7 KB, 10 files |
| Website | 91 | 100 | 25.2 KB, 8 files |

About and Website have no code, so "no build commands" is info there, not a
warning. The fixes land as one PR per repo.

Findings: no PR workflow anywhere had a concurrency group; 4 of 6 had jobs
with no timeout; About's glossary had a `TODO | TODO` row read by every
agent in every repo; AgentEvals didn't point agents to the handbook at all.

**What this doesn't show.** Every repo is under the context budget, and the
scoreboard's median PR is open for 3 minutes with about 1 CI minute. So for
ROMA today, multi-hour simple tasks are not caused by CI or by instruction
size. They happen inside the agent session (cold builds in a fresh cloud
container, mandated multi-step processes, rework), which no PR shows yet.
`Agent-Time:` lines in PRs are the measurement that will show it.

## Weak spots
- Pattern checks: "mandatory" links are found by wording, so a page linked
  as "see" is missed and a page that says "read" in passing is counted.
- It can't measure session time or whether instructions are followed; the
  scoreboard measures outcomes.
- The score weights are a judgement, not calibrated against outcomes yet.
