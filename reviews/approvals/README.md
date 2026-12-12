# Review approvals

Pre-merge passes for large PRs (300+ changed lines), written by the
independent AI reviewer. The `review-gate` check in every ROMA repo reads
them. Format and rules: DevelopmentHandbook
[standards/review-before-merge.md](https://github.com/ROMAGroup/DevelopmentHandbook/blob/main/standards/review-before-merge.md).

One file per review, named `<owner>-<repo>-<pr>-<first 12 of head_sha>.json`,
lower case. `python3 -m harness check` rejects a malformed or misnamed file.
Never write one for a PR your own session made.
