# Results

Written only by the harness (`python3 -m harness run ...`). One JSON file per
run: `<date>-<eval-id with / as _>-<runner>-<random>.json`. Append-only. To
correct a result, add a new one and set `supersedes` to the old file name.

Fields:

| Field | Meaning |
|-------|---------|
| `eval_id`, `eval_version` | Which eval and version. Different versions are not comparable. |
| `subject`, `setup` | agent, workflow or skill, plus a label for skills or workflow used. |
| `runner`, `provider`, `model` | CLI used, its provider and the exact model id. |
| `billing` | `subscription` for plan runs. |
| `harness_commit` | Git sha of this repo. A `-dirty` suffix means uncommitted changes; don't commit those results. |
| `date`, `run_by` | When and by whom. |
| `trials`, `trials_requested` | Scored trials vs asked for. Lower when a plan limit stopped the run. |
| `language` | Eval language. |
| `scores`, `mean` | Per scored trial: fraction of tests passed (0 if flagged), and their mean. |
| `flagged_trials` | Trials that failed an integrity check and scored 0. |
| `status` | `complete` or `partial` (a crash, timeout or plan limit happened). |
| `wall_time_s` | Total run time. |
| `trial_details` | Per trial: status, tests passed, score, integrity flags, time, and the tail of the agent and grader output. |
| `notes`, `supersedes` | Free text; file name of a result this one corrects. |

Trials stopped by a plan limit are kept in `trial_details` but left out of
`scores`, because they say nothing about the model. Crashes, timeouts and
integrity failures score 0.

`python3 -m harness report` summarizes these; `--regressions` flags drops.
