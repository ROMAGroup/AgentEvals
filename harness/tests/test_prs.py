"""Agent scoreboard scoring, on fake pull requests."""
import datetime as dt
import unittest

from harness import prs

NOW = dt.datetime(2026, 12, 31, tzinfo=dt.timezone.utc)


def pr(n, created="2026-12-01T10:00:00Z", merged="2026-12-01T11:00:00Z", title="Add a thing",
       body="", branch="claude/x", head=None, merge_sha=None, user_type="User"):
    return {"number": n, "title": title, "body": body, "created_at": created,
            "merged_at": merged, "state": "closed" if merged else "open",
            "head": {"ref": branch, "sha": head or f"h{n}"},
            "merge_commit_sha": merge_sha or f"{n:07d}aaaa", "html_url": f"https://x/pull/{n}",
            "user": {"login": "someone", "type": user_type}}


def commit(sha, msg):
    return {"sha": sha, "commit": {"message": msg}}


def run(sha, conclusion="success", event="pull_request", wf=1, attempt=1, rid=1,
        start="2026-12-01T10:00:00Z", end="2026-12-01T10:03:00Z"):
    return {"id": rid, "head_sha": sha, "event": event, "workflow_id": wf, "run_attempt": attempt,
            "status": "completed", "conclusion": conclusion,
            "run_started_at": start, "updated_at": end}


OPUS = "Do it\n\nCo-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"


def raw(pulls, commits=None, runs=(), main=()):
    commits = commits or {p["number"]: [commit(p["head"]["sha"], OPUS)] for p in pulls}
    return {"repo": "org/game", "pulls": pulls, "commits": commits, "details": {},
            "runs": list(runs), "main_commits": list(main)}


class TestAgentOf(unittest.TestCase):
    def test_claude_model_from_trailer(self):
        self.assertEqual(prs.agent_of(pr(1), [OPUS]), ("claude-code", "Claude Opus 5.5"))

    def test_human_without_markers(self):
        self.assertEqual(prs.agent_of(pr(1, branch="feature/x"), ["Plain commit"]), ("human", ""))

    def test_mixed_models(self):
        other = "x\n\nCo-Authored-By: Claude Fable 5.2 <noreply@anthropic.com>"
        self.assertEqual(prs.agent_of(pr(1), [OPUS, other])[1], "mixed")

    def test_human_coauthor_is_not_a_model(self):
        msg = "x\n\nCo-authored-by: Sam Example <sam@studio.example>"
        self.assertEqual(prs.agent_of(pr(1, branch="feature/x"), [msg]), ("human", ""))

    def test_codex_branch(self):
        self.assertEqual(prs.agent_of(pr(1, branch="codex/x"), ["c"]), ("codex", "unknown"))

    def test_task_from_thread_link(self):
        body = "_Requested · [thread](https://claude.ai/code/project/chan_1?thread=cmsg_AbC12)_"
        self.assertEqual(prs.task_of(pr(1, body=body), []), "cmsg_AbC12")


class TestScore(unittest.TestCase):
    def one(self, data, n=1):
        return next(p for p in prs.score_repo(data, NOW) if p["number"] == n)

    def test_clean_merge_holds_up(self):
        p = self.one(raw([pr(1)], runs=[run("h1")]))
        self.assertEqual((p["ci"], p["held_up"], p["ci_red_runs"], p["ci_minutes"]),
                         ("success", True, 0, 3.0))
        self.assertTrue(p["settled"])
        self.assertEqual(p["hours_to_merge"], 1.0)

    def test_red_then_green_counts_red_run(self):
        data = raw([pr(1, head="h2")], commits={1: [commit("h1", OPUS), commit("h2", OPUS)]},
                   runs=[run("h1", "failure", rid=1), run("h2", rid=2)])
        p = self.one(data)
        self.assertEqual((p["ci"], p["ci_red_runs"], p["held_up"]), ("success", 1, True))

    def test_retry_attempt_wins(self):
        data = raw([pr(1)], runs=[run("h1", "failure", attempt=1, rid=5),
                                  run("h1", "success", attempt=2, rid=5)])
        self.assertEqual(self.one(data)["ci"], "success")

    def test_merged_red_does_not_hold_up(self):
        p = self.one(raw([pr(1)], runs=[run("h1", "failure")]))
        self.assertEqual((p["ci"], p["held_up"]), ("failure", False))

    def test_no_ci_is_not_a_failure(self):
        p = self.one(raw([pr(1)]))
        self.assertEqual((p["ci"], p["held_up"]), ("none", True))

    def test_push_runs_on_main_are_not_the_prs(self):
        p = self.one(raw([pr(1)], runs=[run("h1", "failure", event="push")]))
        self.assertEqual((p["ci"], p["ci_red_runs"]), ("none", 0))

    def test_revert_by_sha(self):
        main = [commit("r" * 40, 'Revert "Add a thing"\n\nThis reverts commit 0000001aaaa.')]
        p = self.one(raw([pr(1)], runs=[run("h1")], main=main))
        self.assertEqual((p["reverted_by"], p["held_up"]), ("r" * 12, False))

    def test_revert_by_title(self):
        main = [commit("r" * 40, 'Revert "Add a thing" (#9)')]
        self.assertTrue(self.one(raw([pr(1)], main=main))["reverted_by"])

    def test_fixup_needs_fix_title_and_trouble_sentence(self):
        fix = pr(2, created="2026-12-02T10:00:00Z", merged="2026-12-02T11:00:00Z",
                 title="Fix what the first run found",
                 body="The new workflow (#1) failed on main. Rebased onto #3.")
        p1 = self.one(raw([pr(1), fix]))
        self.assertEqual((p1["fixups"], p1["held_up"]), ([2], False))

    def test_mention_without_trouble_is_not_a_fixup(self):
        other = pr(2, created="2026-12-02T10:00:00Z", title="Fix typo in docs",
                   body="Rebased onto #1, which renumbered threats.")
        self.assertEqual(self.one(raw([pr(1), other]))["fixups"], [])

    def test_non_fix_title_is_not_a_fixup(self):
        other = pr(2, created="2026-12-02T10:00:00Z", title="Run tests on Windows",
                   body="The vault fix in #1 never ran on Windows.")
        self.assertEqual(self.one(raw([pr(1), other]))["fixups"], [])

    def test_fixup_window(self):
        late = pr(2, created="2026-12-20T10:00:00Z", title="Fix #1")
        self.assertEqual(self.one(raw([pr(1), late]))["fixups"], [])

    def test_number_prefix_not_matched(self):
        fix = pr(2, created="2026-12-02T10:00:00Z", title="Fix #12 crash")
        self.assertEqual(self.one(raw([pr(1), fix]))["fixups"], [])

    def test_other_repos_pull_url_is_not_a_fixup(self):
        other = pr(2, created="2026-12-02T10:00:00Z", title="Fix CI",
                   body="CI broke after https://github.com/org/handbook/pull/1 changed the workflow.")
        self.assertEqual(self.one(raw([pr(1), other]))["fixups"], [])

    def test_own_repos_pull_url_is_a_fixup(self):
        other = pr(2, created="2026-12-02T10:00:00Z", title="Fix CI",
                   body="CI broke after https://github.com/org/game/pull/1 changed the workflow.")
        self.assertEqual(self.one(raw([pr(1), other]))["fixups"], [2])

    def test_bots_skipped_and_unmerged_not_judged(self):
        data = raw([pr(1, user_type="Bot"), pr(2, merged=None)])
        out = prs.score_repo(data, NOW)
        self.assertEqual([(p["number"], p["state"], p["held_up"]) for p in out],
                         [(2, "open", None)])

    def test_recent_merge_not_settled(self):
        p = self.one(raw([pr(1, created="2026-12-30T10:00:00Z", merged="2026-12-30T12:00:00Z")]))
        self.assertFalse(p["settled"])


class TestUsage(unittest.TestCase):
    def test_reported_lines(self):
        self.assertEqual(prs.reported_usage("x\nAgent-Time: 42 min\nAgent-Tokens: 350,000\n"), (42.0, 350000))
        self.assertEqual(prs.reported_usage("- Agent-Time: 1.5 h"), (90.0, None))
        self.assertEqual(prs.reported_usage("took about an hour"), (None, None))

    def test_in_records_and_groups(self):
        data = raw([pr(1, body="Agent-Time: 30 min"), pr(2, body="Agent-Time: 10 min"), pr(3)])
        board = prs.build("org", [data], 90, NOW)
        g = board["groups"][0]
        self.assertEqual((g["reported_usage"], g["median_agent_minutes"]), (2, 20.0))


class TestAggregate(unittest.TestCase):
    def test_rates_and_counts(self):
        fix = pr(3, created="2026-12-02T10:00:00Z", merged="2026-12-02T12:00:00Z",
                 title="Fix the crash", body="#1 broke saving.", branch="feature/y")
        data = raw([pr(1), pr(2, merged=None), fix],
                   commits={1: [commit("h1", OPUS)], 2: [commit("h2", OPUS)],
                            3: [commit("h3", "Human fix")]},
                   runs=[run("h1"), run("h3", "failure", rid=2), run("h3", rid=3, wf=1, attempt=2)])
        board = prs.build("org", [data], 90, NOW)
        g = {r["agent"]: r for r in board["groups"]}
        self.assertEqual((g["claude-code"]["prs"], g["claude-code"]["merged"],
                          g["claude-code"]["open"], g["claude-code"]["fixed_up"],
                          g["claude-code"]["held_up_rate"]), (2, 1, 1, 1, 0.0))
        self.assertEqual((g["human"]["held_up_rate"], g["human"]["green_first_try_rate"]),
                         (1.0, 0.0))
        self.assertEqual(board["schema"], prs.SCHEMA)
        self.assertIn("agent", prs.table(board))

    def test_empty(self):
        board = prs.build("org", [raw([])], 90, NOW)
        self.assertEqual((board["groups"], board["prs"]), ([], []))


if __name__ == "__main__":
    unittest.main()
