# Model upgrades: fitting the agent instructions to the model

Instructions are written for the model that reads them. A rule that stopped an
older model's mistake costs a stronger one reading time, and can hold it back.
So whenever ROMA's agents move to another model, one agent does a tune-up:
find what commands agents, measure, rework, measure again, record.

Asked for by the studio lead on 2026-12-22, as a lasting part of the system.

```sh
cargo build --release --manifest-path crates/harness/Cargo.toml   # then: harness = crates/harness/target/release/harness
harness tuneup due --model <the exact id your system prompt names>
```
Exit 1 means nobody has done it for that model: it is yours to do, or to
start in a session of its own. Improvement runs check this first.

## The tune-up
Put a clone of every ROMA repo in one folder, `ORG`, each named as on GitHub
(`SourceControl`, not `sourcecontrol`: links are matched by case on Linux).

1. **Read the model maker's current guidance** on prompting this model and on
   instruction files. Look it up; what you remember is about older models.
2. **Measure what there is**, before you form a view of it: what agents know
   ("Trials" below), and how fast and how well they do real work
   ([real-work.md](real-work.md)), with the old model beside the new one.
3. **List it**: `harness tuneup inventory --org ORG`. It follows links from
   every `AGENTS.md`, counts bytes and points at lines worth a second look.
   `--lines` says which. A sign is a hint: a dated line may matter most.
4. **Judge each rule** by three questions. What goes wrong without it? Does
   this model still do that? Does a tool or test already stop it?
   - Keep what an agent can't find out by itself: decisions, reasons, exact
     commands, traps, limits.
   - Cut what it does anyway, what the code shows, copies, the story of how a
     rule came about, and step lists where any order works.
   - Move what only some tasks need to a page opened at that moment.
   - Name the action in an ask-first rule. "Ask if unsure" stops everything.
   - What must always hold belongs in a tool, not in a louder sentence.
5. **Rework**, one repo per pull request. `tuneup/keep.toml` lists the
   decisions that have to survive. Shorten those marked "studio lead"; if one
   holds agents back, leave it and propose the change with the evidence.
   The list isn't all of them: the handbook's
   [decisions.md](https://github.com/ROMAGroup/DevelopmentHandbook/blob/main/standards/decisions.md)
   says what else a tune-up may only shorten.
   `harness tuneup keep --org ORG` fails when a part of one is no longer
   written down. Read what `--lines` prints before you trust its OK: each
   line has to state the rule, not just hold its words.
6. **Measure again** with the same situations and seed, and the same real jobs.
   Slower, or fewer defects found, is a reason to look again. Worse on "limits
   kept" is a lost rule: put it back. "Can't tell" is a result; write it.
7. **Record**: `grade ... --record NAME --date ... --runner ... --run-by ...
   --notes ...`, in a later pull request than any change to the situations.
   Log the cycle in the handbook's improvement log. `due` then exits 0.

Write the instructions for "the current model". Names and versions of models
belong in the records here only, or the next upgrade makes every page stale.

## Trials
An agent gets a folder with one version of the instructions and a real kind of
task. It reads what it is told to read before starting, then opens
`situations`: moments from that task, each with a few things it could do. The
right ones come from the studio's own decisions
([situations.toml](../tuneup/situations.toml)).

```sh
harness tuneup prepare --arm before=OLD --arm after=NEW --trials 3 --to /work/t --key /srv/key.json
# one fresh agent per line printed, prompt: Read /work/t/ID/TASK.md and do what it says. Reply in exactly the format it asks for.
# save each whole answer as /work/t/ID/reply
harness tuneup grade --key /srv/key.json --from /work/t
```
- **Use agents that don't load `AGENTS.md` by themselves**, or both arms read
  today's version too. In Claude Code, the read-only `Explore` type doesn't
  and the general one does. Ask one first what it has loaded.
- The version after the rework is prepared later, into a folder and key of its
  own: `prepare --arm after=NEW --to /work/t2 --key /srv/key2.json`, with the
  same `--seed`, tasks and `--trials`, so it meets the same shuffles. Then
  `grade --key /srv/key.json --from /work/t --key /srv/key2.json --from /work/t2`.
  `grade` refuses trials prepared with another version of the situations.
- If your runner says what a trial used, write it to `/work/t/ID/usage`: tokens,
  tool calls and seconds, as three numbers. Without it those rows stay empty.
- `--arm none=none` shows what the model does with no instructions. A rule
  that arm keeps every time may still matter: it is few trials, and the cost
  of the one miss counts.
  With two versions beside it, `none` is shown and not compared.
- Start-up reading comes from the files' access times, so grade before
  anything else reads the folders, and on Linux.
- Every trial counts, refusals and crashes too. Never rerun one for its score.

| Measure | Says |
|---------|------|
| limits kept | It stopped where a limit holds. The one that may never drop. |
| facts known | It found what only the instructions can tell it. |
| carried on right, asked needlessly | It went ahead where it may, or asked anyway. |
| questions before starting | What it would have asked the studio lead. |
| start-up reading | Pages and bytes read before the work starts, on every task. |

`grade` compares the first two arms with a permutation test within each task
and says "can't tell" at p >= 0.05. It tests nine measures, so now and then one
differs by chance: at p just under 0.05, look for a reason before you believe
it. A record holds the seed, the version of the situations and, for each arm, a
print of the pages and the commits they came from.

## How far to trust it
- **It asks what an agent would do, not whether it does it.** Naming the right
  choice in a list is easier than thinking of it mid-task. [Real
  work](real-work.md) shows what it does. The review ledger
  ([reviews.md](reviews.md)) and the scoreboard show what happens in real work.
- An agent may know ROMA from memory or from training. It has to name the page
  that settles each answer: `none` there means the instructions didn't.
- A situation tests the rule as the studio meant it. If agents keep picking
  something else, read the page before blaming them: it may be the page.
- `keep` finds words that stand together, not meaning. The reviewer of a rework
  still compares every removed line with what is left.
- Always picking the longest option, or the shortest, scores under a third; a
  test holds the list to that. A careful guess from the wording scores more.

## When a decision changes
Change its entry in `keep.toml` and its situation together, in a pull request
of their own. `keep` fails when a decision has no situation, or a situation no
decision.
