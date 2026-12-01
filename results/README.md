# Results

One JSON file per run: `results/<YYYY-MM-DD>-<eval-id with / as _>-<short-run-id>.json`.
Append-only. To correct a result, add a new one with `supersedes`.

Required fields:

```json
{
  "eval_id": "gameplay/example",
  "eval_version": 1,
  "subject": "agent | workflow | skill",
  "setup": "agent or workflow name, plus skills used",
  "provider": "e.g. anthropic, google, openai",
  "model": "exact model id",
  "harness_commit": "git sha of this repo",
  "date": "YYYY-MM-DD",
  "trials": 5,
  "scores": [0.8, 0.6, 1.0, 0.8, 0.0],
  "cost_usd": 0.0,
  "tokens": {"input": 0, "output": 0},
  "wall_time_s": 0,
  "status": "complete | partial | crashed | abandoned",
  "run_by": "person or agent name",
  "notes": "",
  "supersedes": null
}
```
