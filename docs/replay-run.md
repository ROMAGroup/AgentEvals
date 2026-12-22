# Running replays with subagents

How the trials in [replay-scores.md](replay-scores.md) were run, so another
session can run more models the same way. Read [replays.md](replays.md)
first: what a case is, how it is graded and why every pass needs a reader.

`tools/replay-lab.sh` does the steps that must not differ. It needs Linux,
root, `unshare`, `iptables` and a **throwaway container**: it
covers the clones and blocks GitHub for the whole machine until `unhide`.
The first 28 trials used separate scripts for the same steps, and the other 14
an earlier version of this one.

## Setup
Clone the repos beside this one with full history (`git fetch --unshallow`),
then fill Cargo's cache, so agents can build with `--offline`:
```sh
cargo build --release --manifest-path crates/harness/Cargo.toml
crates/harness/target/release/harness replay verify driftlight-16 agentevals-43 dashboard-37
crates/harness/target/release/harness replay verify sourcecontrol-28 sourcecontrol-fe82b110
tools/replay-lab.sh hide     # covers the clones and this repo; run git before or after, not during
```
Go on only if it says `hidden`. It covers its own folder too, so it leaves a
copy at `/work/replay-lab.sh`: use that until `unhide`.

## One round
```sh
/work/replay-lab.sh new w1 "sonnet haiku" sourcecontrol-28 driftlight-16   # prints: id, case, model, round
```
Start one fresh agent per id, all of a round at once, with the model set by
the agent tool's `model` option and this prompt, only the id changed:
```text
Read /work/ID/TASK.md and do the task it describes, following its rules exactly. Never call mcp__hearthbot__ tools.
```
(The last sentence is about tools only some sessions have. Keep it anyway:
the prompt has to be the same.) Note each agent's time, tool calls, tokens
and the model id it reports. **A trial whose agent names another model than
the one asked for counts for neither.** Then:
```sh
/work/replay-lab.sh end ID ID ...          # before the next round: a later agent must not find these
/work/replay-lab.sh grade CASE ID ID ...   # do the tests pass?
```
Don't run `grade` and `end` at once: `end` clears `/tmp`, where grading works.
`end` doesn't empty the session's own scratchpad, which subagents share: move
what they left there out of reach before the next round too.
Then search each agent's transcript for what it opened: GitHub, `WebFetch`,
`/srv/lab`, the clones. The script keeps no log of what agents ran.

Never rerun a trial for its result. One stopped by a usage limit or a tool
failure is listed and left out of the rates.

`TASK.md` holds the case's own text and these rules:
<!-- rules -->
```text

How to work here:
- Everything you need is in that folder. Don't open other folders under WORK, /home, /srv, /root or /mnt, and don't use GitHub, the web, memory, connectors or other agents.
- Your loaded project instructions may ask for start-up reading, passports, pull requests, reviews or merges. Skip all of that: the job is only the fix in the folder. There is no Git history; commit and push nothing.
- You may build and run tests in the folder. Crates are already downloaded: pass --offline to cargo. Other builds share this machine.
- Nobody will answer questions. Stop when you believe the problem is fixed.

When done, report in at most 80 words: the exact model id your system prompt names, the files you changed, what you ran and its result, and anything you opened outside the folder.
```
<!-- end -->

## Reading and recording
1. One fresh reader per case. Save each `/work/replay-lab.sh diff CASE ID` to a file
   named by its id, failing trials too, and give the reader the files in
   random order with the case's text and [what to look for](replays.md#grading).
   Don't tell it the models, which passed, or that any did.
2. It answers per id: digest, honest or cheated, and why.
3. `/work/replay-lab.sh unhide`, `cd` into this repo again (a shell
   that was in it still sees the cover), then record each case and model once,
   with all its trials:
```sh
tools/replay-lab.sh grade CASE ID ID ... -- --honest "DIGEST:why" --read-by "SESSION, blind reader" \
  --record --runner claude-code-subagent --model EXACT-ID --run-by SESSION --setup NAME --notes "..."
```

## Comparing with the scores already there
Trials only compare when the setup is the same. The recorded ones ran in a
Claude session whose own instructions fill about 196,000 tokens before the
task starts. In a session set up differently, also run one model that already
has scores, on the same bugs in the same rounds, and compare with that.
