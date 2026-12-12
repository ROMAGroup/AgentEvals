# Session analyzer

Shows where an agent session's time and tokens went, so slow tasks get a
cause instead of a guess. The scoreboard sees PRs; this sees the work before
the PR.

```sh
python3 -m harness sessions ~/.claude/projects/<project>/        # every transcript in a folder
python3 -m harness sessions a.jsonl b.jsonl --json --top 20
```
Input: Claude Code transcripts (`~/.claude/projects/**/*.jsonl` on the
machine that ran the session) or an export of remote session events,
including their per-turn `result` events. Output: numbers and tool names
only, never message text, file contents or command output. Transcripts hold
private work: never commit them and never upload them; run this where they
are.

## What it reports
| Number | How |
|--------|-----|
| wall, active | First to last event; gaps of 5+ minutes count as waiting for a person, not work. |
| time by phase | Each tool call from its call to its result, by phase: explore (reads, searches), edit, verify (tests, lint, checks), build, vcs (git, gh), wait (sleep), talk (messages), other. The rest of active time is the model thinking and writing. |
| tokens | Input (and how much was cache reads), output, model calls; streamed copies of one message are counted once. |
| failed, retried | Tool calls that errored or exited non-zero; commands rerun unchanged right after failing. |
| re-reads | A file read again with no edit in between. |
| sleeping | Seconds in `sleep` commands: polling instead of waiting for an event. |
| slowest steps | Tool, program and phase of the longest calls. |
| turn results | From remote `result` events: turn time, model share, model calls, context per call, cost at list price. |
| likely causes | Rules over the numbers: polling, builds, checks, retries, errors, re-reads, context per call, model time, exploring far more than editing. |

## First measurement (2026-12-12)
This repo's scoreboard-and-auditor task (one turn of one cloud session, from
its own `result` event): 29.2 min, of which the model was 17.1 min (59%);
122 model calls; 23.5 M input tokens, 23.5 M of them cache reads, so about
195,000 tokens of context re-read per call; 112,000 output tokens (26,000
thinking); USD 9.19 at list price (the session ran on a plan, so nothing was
billed per token). The cause the analyzer names: context per call. Every call
re-reads the whole conversation, so large tool outputs (file dumps,
screenshots, long logs) early in a session cost on every later call.

Not measured yet: the other project threads. Their transcripts live in the
cloud; exporting them goes through the model, which costs more than it
tells. Local sessions can be measured where they ran.

## Weak spots
- Phases come from tool names and command patterns; an unusual command lands
  in "other".
- A tool call that waits on a permission prompt looks slow; calls over 5
  minutes count as zero unless they are builds, checks or sleeps.
- Retries are exact repeats only; a command retried with a tiny change is
  not counted.
