# Review approvals

Review verdicts for open PRs, any size. The `review-gate` check in every
ROMA repo reads them. Format and rules: DevelopmentHandbook
[standards/review-before-merge.md](https://github.com/ROMAGroup/DevelopmentHandbook/blob/main/standards/review-before-merge.md).

One file per review, lower case, named
`<owner>-<repo>-<pr>-<first 12 of head_sha>.json` when another session
reviewed, and with `-same-session` before `.json` when a session that wrote
any of the PR ran the review itself (`"review_kind": "same-session"`).
`python3 -m harness check` rejects a malformed or misnamed file. Never file
your own review as another session's.
