# roma-reviewer

An independent AI review of one pull request, posted as the `roma-reviewer`
GitHub App. It is the reviewer job planned in DevelopmentHandbook
standards/agent-identities.md.

Start it from Actions > reviewer > Run workflow, or:
```sh
gh workflow run reviewer.yml -R ROMAGroup/AgentEvals -f repo=ROMAGroup/Rivet -f pr=18
```
Add `-f publish=false` to see the review in the run without posting it.

## How it works
| Job | Does | Holds |
|-----|------|-------|
| `prepare` | Finds the PR's head. Refuses forks and closed PRs. | Read-only token |
| `review` | Claude reads the PR, runs its tests and sabotage runs, and returns a verdict (`prompts/reviewer.md`). | Claude plan token |
| `post` | Checks the verdict (`harness/reviewer.py`) and posts it. | App key |

The PR's code runs only in `review`, without root, Docker or the App key.
Claude hides its plan token from the commands it runs. `post` treats the
verdict as untrusted: wrong commit, malformed, or a pass with findings is
refused. A pass on code without commands and sabotage runs is posted as a
comment, not an approval.

## Setup (studio lead, once)
In AgentEvals Settings > Environments, make `reviewer`, limited to the
`main` branch, with:

| Name | Kind | Value |
|------|------|-------|
| `REVIEWER_APP_KEY` | Secret | A `roma-reviewer` private key (the whole `.pem`) |
| `CLAUDE_CODE_OAUTH_TOKEN` | Secret | From `claude setup-token` |
| `REVIEWER_APP_CLIENT_ID` | Variable | The App's Client ID |

## Limits
- A repo's `review-gate` counts these reviews only after it switches to
  identity mode. Until then they inform, and the ledger files still decide.
- Runs use the studio lead's Claude plan. Nothing starts one by itself yet.
- A PR can still try to talk the reviewer into a pass. The prompt tells it
  to report that; nothing can rule it out.
- PR code in `review` has network access.
