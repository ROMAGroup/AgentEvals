"""Agent scoreboard scoring, on fake pull requests."""
import contextlib
import datetime as dt
import io
import json
import os
import pathlib
import tempfile
import unittest
import urllib.error
from unittest import mock

from harness import __main__, prs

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


OPUS = "Do it\n\nCo-Authored-By: Claude Opus 5.6 <noreply@anthropic.com>"


def raw(pulls, commits=None, runs=(), main=(), playtests=None):
    commits = commits or {p["number"]: [commit(p["head"]["sha"], OPUS)] for p in pulls}
    return {"repo": "org/game", "pulls": pulls, "commits": commits, "details": {},
            "runs": list(runs), "main_commits": list(main), "playtests": playtests or {}}


# Annotations as GitHub's API returns them for Driftlight's `playtest` job
# (roma.playtest/1, Driftlight INTERFACES.md).
FIXTURE = json.loads((pathlib.Path(__file__).parent / "fixtures" /
                      "playtest_annotations.json").read_text())


def note(message, title=prs.PLAYTEST_SCHEMA):
    return {"title": title, "message": message if isinstance(message, str) else json.dumps(message)}


class TestAgentOf(unittest.TestCase):
    def test_claude_model_from_trailer(self):
        self.assertEqual(prs.agent_of(pr(1), [OPUS]), ("claude-code", "Claude Opus 5.6"))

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

    def test_revert_of_longer_title_is_not_this_pr(self):
        # Reverting "Add a thing to the menu" must not mark "Add a thing" reverted.
        main = [commit("r" * 40, 'Revert "Add a thing to the menu (#7)"'),
                commit("s" * 40, 'Revert "Add a thing to the menu" (#9)')]
        self.assertEqual(self.one(raw([pr(1)], main=main))["reverted_by"], "")

    def test_revert_by_title_of_squash_commit(self):
        main = [commit("r" * 40, 'Revert "Add a thing (#1)"')]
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

    def test_copilot_agent_pr_is_scored_not_skipped_as_bot(self):
        # GitHub's Copilot coding agent opens PRs as user Copilot with type "Bot".
        p = pr(1, branch="copilot/fix-x")
        p["user"] = {"login": "Copilot", "type": "Bot"}
        out = prs.score_repo(raw([p], commits={1: [commit("h1", "Fix x")]}), NOW)
        self.assertEqual([(q["number"], q["agent"]) for q in out], [(1, "copilot")])

    def test_recent_merge_not_settled(self):
        p = self.one(raw([pr(1, created="2026-12-30T10:00:00Z", merged="2026-12-30T12:00:00Z")]))
        self.assertFalse(p["settled"])


class TestDepth(unittest.TestCase):
    def test_wilson_is_wide_when_small(self):
        lo, hi = prs.wilson(3, 3)
        self.assertLess(lo, 0.5)
        self.assertEqual(hi, 1.0)
        lo, hi = prs.wilson(95, 100)
        self.assertGreater(lo, 0.88)
        self.assertIsNone(prs.wilson(0, 0))

    def test_kind_and_size(self):
        self.assertEqual(prs.change_kind(["README.md", "docs/a.png"]), "docs")
        self.assertEqual(prs.change_kind([".github/workflows/ci.yml"]), "ci")
        self.assertEqual(prs.change_kind(["src/a.rs", "README.md"]), "code")
        self.assertEqual(prs.change_kind(["tests/x.rs", "README.md"]), "docs")
        self.assertEqual(prs.change_kind([]), "unknown")
        self.assertEqual([prs.size_bucket(x) for x in (10, 100, 500, 5000, None)],
                         ["S", "M", "L", "XL", "unknown"])

    def test_rework_red_minutes_and_time_to_green(self):
        c1 = commit("h1", OPUS) | {"commit": {"message": OPUS, "committer": {"date": "2026-12-01T09:50:00Z"}}}
        c2 = commit("h2", OPUS) | {"commit": {"message": OPUS, "committer": {"date": "2026-12-01T10:20:00Z"}}}
        data = raw([pr(1, head="h2")], commits={1: [c1, c2]},
                   runs=[run("h1", "failure", rid=1, start="2026-12-01T10:00:00Z", end="2026-12-01T10:04:00Z"),
                         run("h2", rid=2, start="2026-12-01T10:21:00Z", end="2026-12-01T10:25:00Z")])
        data["files"] = {1: ["src/a.rs"]}
        p = prs.score_repo(data, NOW)[0]
        self.assertEqual((p["rework_commits"], p["ci_minutes_red"], p["minutes_to_green"], p["kind"]),
                         (1, 4.0, 25.0, "code"))

    def test_weekly_and_compare(self):
        many = [pr(i, created="2026-12-01T10:00:00Z", merged="2026-12-0%dT11:00:00Z" % (1 + i % 7))
                for i in range(1, 21)]
        commits = {p["number"]: [commit(p["head"]["sha"], OPUS if p["number"] <= 10 else
                   "x\n\nCo-Authored-By: Claude Fable 5.2 <noreply@anthropic.com>")] for p in many}
        board = prs.build("org", [raw(many, commits=commits)], 90, NOW)
        self.assertEqual(sum(w["merged"] for w in board["weekly"]), 20)
        self.assertEqual(board["comparisons"][0]["verdict"], "no clear difference")
        self.assertIn("95% range", prs.table(board))
        self.assertIn("| agent |", prs.table(board, markdown=True))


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


class TestPlaytest(unittest.TestCase):
    def test_reads_the_game_ci_annotation(self):
        t = prs.playtest_of(FIXTURE)
        self.assertEqual((t["result"], t["game"]), ("warn", "driftlight"))
        self.assertGreater(t["matches"], 0)
        self.assertEqual(t["failures"], 0)
        self.assertIn("physics", t["failure_counts"])
        self.assertTrue(t["warning_kinds"])

    def test_other_annotations_are_ignored(self):
        self.assertIsNone(prs.playtest_of([note({"schema": prs.PLAYTEST_SCHEMA, "result": "pass"},
                                                title="lint")]))
        self.assertIsNone(prs.playtest_of([]))
        self.assertIsNone(prs.playtest_of(None))

    def test_malformed_reports_are_not_trusted(self):
        for bad in ["not json", "[1]", {"schema": "roma.playtest/2", "result": "pass"},
                    {"schema": prs.PLAYTEST_SCHEMA, "result": "great"}]:
            self.assertIsNone(prs.playtest_of([note(bad)]), bad)
        t = prs.playtest_of([note({"schema": prs.PLAYTEST_SCHEMA, "result": "fail",
                                   "matches": -4, "failures": True, "warning_kinds": "x",
                                   "failure_counts": {"crash": "lots", "physics": 2}})])
        self.assertEqual((t["matches"], t["failures"], t["warning_kinds"], t["failure_counts"]),
                         (None, None, [], {"physics": 2}))

    def test_first_valid_report_wins(self):
        t = prs.playtest_of([note("broken"), FIXTURE[0],
                             note({"schema": prs.PLAYTEST_SCHEMA, "result": "fail"})])
        self.assertEqual(t["result"], "warn")

    def test_scored_and_counted(self):
        fail = {"result": "fail", "failures": 1}
        data = raw([pr(1), pr(2), pr(3, merged=None)],
                   playtests={1: prs.playtest_of(FIXTURE), 2: fail, 3: fail},
                   runs=[run("h1"), run("h2", "failure", rid=2)])
        board = prs.build("org", [data], 90, NOW)
        by_n = {p["number"]: p for p in board["prs"]}
        self.assertEqual(by_n[1]["playtest"]["result"], "warn")
        self.assertFalse(by_n[2]["held_up"], "a failing playtest fails CI")
        g = board["groups"][0]
        self.assertEqual((g["playtest_prs"], g["playtest_failed_merged"]), (3, 1))
        self.assertIn("Game playtest on 3 PRs: 1 warn, 2 fail; 1 merged failing.", prs.table(board))

    def test_repos_without_a_playtest(self):
        p = prs.score_repo(raw([pr(1)]), NOW)[0]
        self.assertIsNone(p["playtest"])
        self.assertNotIn("Game playtest", prs.table(prs.build("org", [raw([pr(1)])], 90, NOW)))


class FakeGitHub:
    def __init__(self, routes):
        self.routes, self.calls = routes, []

    def get(self, path, **params):
        self.calls.append((path, params))
        got = self.routes[path]
        if isinstance(got, Exception):
            raise got
        return got


class TestPlaytestCollection(unittest.TestCase):
    def test_latest_annotated_playtest_job_is_read(self):
        gh = FakeGitHub({
            "repos/o/g/commits/abc/check-runs": {"check_runs": [
                {"id": 5, "output": {"annotations_count": 1}},
                {"id": 9, "output": {"annotations_count": 1}},
                {"id": 12, "output": {"annotations_count": 0}}]},
            "repos/o/g/check-runs/9/annotations": FIXTURE})
        self.assertEqual(prs.playtest_at(gh, "o/g", "abc")["result"], "warn")
        self.assertEqual(gh.calls[0][1], {"check_name": "playtest"})
        self.assertEqual(len(gh.calls), 2)

    def test_no_job_costs_one_call(self):
        gh = FakeGitHub({"repos/o/g/commits/abc/check-runs": {"check_runs": []}})
        self.assertIsNone(prs.playtest_at(gh, "o/g", "abc"))
        self.assertEqual(len(gh.calls), 1)
        self.assertIsNone(prs.playtest_at(gh, "o/g", None))

    def test_a_refused_lookup_is_counted_not_fatal(self):
        refused = urllib.error.HTTPError("u", 403, "Resource not accessible", {}, None)
        gh = FakeGitHub({"repos/o/g/commits/abc/check-runs": refused})
        self.assertEqual(prs.playtest_at(gh, "o/g", "abc"), "error")
        board = prs.build("org", [dict(raw([pr(1)]), playtest_errors=1)], 90, NOW)
        self.assertEqual(board["playtest_lookup_errors"], 1)
        self.assertIn("Playtest lookups GitHub refused: 1", prs.table(board))


class FakeOrg(prs.GitHub):
    """One repo, o/g, with PRs that each have one commit and two files."""
    def __init__(self, pulls, private=False, runs=(), main=(), notes=()):
        super().__init__(token="")
        self.pulls, self.private, self.asked = pulls, private, []
        self.runs, self.main, self.notes = list(runs), list(main), list(notes)

    def get(self, path, per_page=100, page=1, **params):
        self.asked.append(path)
        path = path.removeprefix("repos/o/g")
        n = path.split("/")[2] if path.startswith("/pulls/") else ""
        rows = {"": {"full_name": "o/g", "private": self.private}, "/pulls": self.pulls,
                "/actions/runs": {"workflow_runs": self.runs}, "/commits": self.main,
                f"/pulls/{n}": {"additions": 7000, "deletions": 5, "changed_files": 4000},
                f"/pulls/{n}/commits": [{"sha": f"h{n}", "commit": {
                    "message": OPUS, "author": {}, "committer": {"date": "2026-12-20T09:30:00Z"}}}],
                f"/pulls/{n}/files": [{"filename": f"src/{i}.py", "additions": 3, "deletions": 1}
                                      for i in range(2)],
                "/check-runs/7/annotations": self.notes,
                "/commits/h1/check-runs": {"check_runs": [
                    {"id": 7, "output": {"annotations_count": len(self.notes)}}]},
                "/commits/h2/check-runs": {}, "/commits/other/check-runs": {},
                }[path]
        return rows[(page - 1) * 100:page * 100] if isinstance(rows, list) else rows

    def of(self, n):
        """What was asked about PR n, playtests included."""
        return [p for p in self.asked if f"/pulls/{n}" in p or f"/commits/h{n}/" in p]


class TestCollect(unittest.TestCase):
    SINCE = NOW - dt.timedelta(days=90)

    def setUp(self):
        self.dir = tempfile.TemporaryDirectory()
        self.addCleanup(self.dir.cleanup)
        self.file = os.path.join(self.dir.name, "cache.json")

    def board(self, gh, now=NOW, saved=None):
        """A run as `prs --cache` makes it."""
        cache = prs.load_cache(self.file)
        raws, _ = prs.collect(gh, "o", ["g"], self.SINCE, now, cache,
                              saved or (lambda: prs.save_cache(self.file, cache)))
        return prs.build("o", raws, 90, now)

    def closed(self, n, at="2026-12-20T10:00:00Z", updated=None, **kw):
        return pr(n, created="2026-12-20T09:00:00Z", merged=at, **kw) | {
            "closed_at": at, "updated_at": updated or at or "2026-12-20T09:00:00Z"}

    def test_what_is_read_of_a_pr(self):
        # The totals are the PR's own, whatever its files add up to.
        gh = FakeOrg([self.closed(1)])
        p = self.board(gh)["prs"][0]
        self.assertEqual((p["additions"], p["deletions"], p["changed_files"]), (7000, 5, 4000))
        self.assertEqual((p["model"], p["kind"], p["rework_commits"]), ("Claude Opus 5.6", "code", 1))
        self.assertEqual(len(gh.of(1)), 4)

    def test_everything_read_reaches_the_board(self):
        # The same the second time, when the PR comes from the cache.
        github = {"runs": [run("h1", "failure"), run("h1", wf=2, end="2026-12-01T10:07:00Z")],
                  "main": [commit("r" * 40, 'Revert "Add a thing"')], "notes": FIXTURE}
        for asked in (4, 0):
            gh = FakeOrg([self.closed(1)], **github)
            p = self.board(gh)["prs"][0]
            self.assertEqual((p["ci"], p["ci_red_runs"], p["ci_minutes"]), ("failure", 1, 10.0))
            self.assertEqual(p["reverted_by"], "r" * 12)
            self.assertEqual(p["playtest"], prs.playtest_of(FIXTURE))
            self.assertIsNotNone(p["playtest"])
            self.assertEqual(len(gh.of(1)), asked)

    def test_a_long_closed_pr_is_read_once(self):
        first = self.board(FakeOrg([self.closed(1)]))
        gh = FakeOrg([self.closed(1)])
        self.assertEqual(self.board(gh), first)
        self.assertEqual(gh.of(1), [])

    def test_what_can_still_change_is_read_again(self):
        # Open, closed within a day, and one whose playtest GitHub refused.
        recent = "2026-12-30T00:00:01Z"
        self.board(FakeOrg([self.closed(1, at=None), self.closed(2, at=recent)]))
        gh = FakeOrg([self.closed(1, at=None), self.closed(2, at=recent)])
        self.board(gh)
        self.assertEqual([len(gh.of(1)), len(gh.of(2))], [4, 4])
        self.board(gh, now=NOW + dt.timedelta(seconds=1))
        self.board(gh, now=NOW + dt.timedelta(seconds=1))
        self.assertEqual([len(gh.of(1)), len(gh.of(2))], [12, 8])

    def test_a_refused_playtest_is_asked_for_again(self):
        gh = FakeOrg([self.closed(1)])
        with mock.patch.object(prs, "playtest_at", return_value="error"):
            self.assertEqual(self.board(gh)["playtest_lookup_errors"], 1)
        self.assertEqual(self.board(gh)["playtest_lookup_errors"], 0)
        self.assertEqual(len(gh.of(1)), 7)

    def test_a_changed_pr_is_read_again(self):
        self.board(FakeOrg([self.closed(1), self.closed(2)]))
        gh = FakeOrg([self.closed(1, updated="2026-12-25T00:00:00Z"), self.closed(2, head="other")])
        self.board(gh)
        self.assertEqual([len(gh.of(1)), len(gh.of(2))], [4, 3])  # 2's playtest is asked by its new head

    def test_a_stopped_run_keeps_what_it_read(self):
        cache = {}
        with self.assertRaises(KeyError):  # the fake has no second repo
            prs.collect(FakeOrg([self.closed(1)]), "o", ["g", "gone"], self.SINCE, NOW, cache,
                        lambda: prs.save_cache(self.file, cache))
        self.assertEqual(list(prs.load_cache(self.file)), ["o/g#1"])

    def test_the_command_reads_and_writes_the_file(self):
        asked = []
        for cache in ([], ["--cache", self.file], ["--cache", self.file]):
            gh = FakeOrg([self.closed(1)])
            with mock.patch("sys.argv", ["harness", "prs", "--org", "o", "--repos", "g", *cache]), \
                    mock.patch.object(prs, "GitHub", lambda: gh), \
                    mock.patch.object(prs.dt, "datetime", wraps=dt.datetime) as clock, \
                    contextlib.redirect_stdout(io.StringIO()):
                clock.now.return_value = NOW
                __main__.main()
            asked.append(len(gh.of(1)))
        self.assertEqual(asked, [4, 4, 0])

    def test_a_pr_that_lacks_a_part_is_read_again(self):
        self.board(FakeOrg([self.closed(1), self.closed(2)]))
        cache = prs.load_cache(self.file)
        del cache["o/g#1"]["files"]
        prs.save_cache(self.file, cache)
        gh = FakeOrg([self.closed(1), self.closed(2)])
        self.board(gh)
        self.assertEqual([len(gh.of(1)), len(gh.of(2))], [4, 0])

    def test_a_save_that_is_cut_off_leaves_the_old_file(self):
        prs.save_cache(self.file, {})
        old = pathlib.Path(self.file).read_text()
        with self.assertRaises(TypeError):
            prs.save_cache(self.file, {"o/g#1": object()})
        self.assertEqual(pathlib.Path(self.file).read_text(), old)

    def test_a_broken_file_is_ignored(self):
        # The third is a good file but for its schema: an older version's.
        self.board(FakeOrg([self.closed(1)]))
        good = pathlib.Path(self.file).read_text()
        self.assertEqual(list(prs.load_cache(self.file)), ["o/g#1"])
        for text in ("", "[]", good.replace(prs.CACHE_SCHEMA, "roma.agent-scoreboard-cache/0"),
                     json.dumps({"schema": prs.CACHE_SCHEMA, "prs": None})):
            pathlib.Path(self.file).write_text(text)
            self.assertEqual(prs.load_cache(self.file), {}, text)

    def test_prs_that_left_the_window_leave_the_file(self):
        self.board(FakeOrg([self.closed(1), self.closed(2)]))
        self.board(FakeOrg([self.closed(2)]))
        self.assertEqual(list(prs.load_cache(self.file)), ["o/g#2"])

    def test_a_private_repo_is_not_read(self):
        gh = FakeOrg([self.closed(1)], private=True)
        self.assertEqual(prs.collect(gh, "o", ["g"], self.SINCE, NOW), ([], ["g"]))
        self.assertEqual(gh.asked, ["repos/o/g"])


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


class TestIdentity(unittest.TestCase):
    """What the account that opened a PR says about it."""

    def test_agent_account_is_verified_and_marks_an_unmarked_pr(self):
        p = pr(1, branch="feature/x")
        p["user"]["login"] = "roma-agent"
        rec = prs.score_repo(raw([p], commits={1: [commit("h1", "Plain")]}), NOW)[0]
        self.assertEqual((rec["author_login"], rec["agent_verified"], rec["agent"]),
                         ("roma-agent", True, "unmarked-agent"))

    def test_shared_account_is_not_verified(self):
        rec = prs.score_repo(raw([pr(1)]), NOW)[0]
        self.assertEqual((rec["author_login"], rec["agent_verified"], rec["agent"]),
                         ("someone", False, "claude-code"))


if __name__ == "__main__":
    unittest.main()
