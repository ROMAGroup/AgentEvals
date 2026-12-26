"""Review ledger: validation, defect rates, and the scoreboard join."""
import datetime as dt
import json
import tempfile
import unittest
from pathlib import Path

from harness import prs, reviews
from harness.tests.test_prs import NOW, pr, raw


def finding(id="f1", repo="ROMAGroup/Game", n=1, kind="logic-bug", status="fixed", **kw):
    f = {"schema": reviews.FINDING_SCHEMA, "id": id, "found_on": "2026-12-12",
         "repo": repo, "pr": n, "author_session": "session_a", "author_model": "Claude Opus 5.6",
         "kind": kind, "severity": "medium", "caught_by": "independent-review",
         "how": "new-test", "status": status, "summary": "x",
         "fix": "https://github.com/ROMAGroup/Game/pull/9" if status == "fixed" else "",
         "issue": "", "reviewer": "session_r"}
    f.update(kw)
    return f


def batch(prs_, id="b1"):
    return {"schema": reviews.BATCH_SCHEMA, "id": id, "reviewed_on": "2026-12-12",
            "reviewer": "session_r",
            "prs": [{"repo": r, "pr": n, "author_session": s, "author_model": "Claude Opus 5.6"}
                    for r, n, s in prs_]}


class Ledger:
    def __init__(self, findings=(), batches=()):
        self.dir = tempfile.TemporaryDirectory()
        root = Path(self.dir.name)
        for sub, objs in (("findings", findings), ("batches", batches)):
            (root / sub).mkdir()
            for o in objs:
                (root / sub / f"{o['id']}.json").write_text(json.dumps(o))
        self.root = root


class TestValidate(unittest.TestCase):
    def test_good(self):
        self.assertEqual(reviews.validate_finding(finding()), [])
        self.assertEqual(reviews.validate_batch(batch([("o/r", 1, "s")])), [])

    def test_bad_enum_missing_and_unknown_fields(self):
        self.assertTrue(reviews.validate_finding(finding(kind="oops")))
        f = finding(); del f["severity"]
        self.assertTrue(reviews.validate_finding(f))
        self.assertTrue(reviews.validate_finding(finding(extra=1)))
        self.assertTrue(reviews.validate_finding(finding(pr=True)))

    def test_fixed_needs_fix_link(self):
        self.assertTrue(reviews.validate_finding(finding(status="fixed", fix="")))

    def test_finding_must_be_in_a_batch(self):
        led = Ledger([finding(n=2)], [batch([("ROMAGroup/Game", 1, "session_a")])])
        _, _, errs = reviews.load(led.root)
        self.assertTrue(any("no review batch" in e for e in errs))

    def test_id_must_match_file_name(self):
        led = Ledger([], [batch([("o/r", 1, "s")])])
        (led.root / "batches" / "other.json").write_text(json.dumps(batch([("o/r", 1, "s")])))
        _, _, errs = reviews.load(led.root)
        self.assertTrue(any("file name" in e for e in errs))

    def test_repo_ledger_is_valid(self):
        self.assertEqual(reviews.load()[2], [])


class TestRates(unittest.TestCase):
    def test_rate_counts_prs_not_findings_and_skips_retracted(self):
        b = batch([("ROMAGroup/Game", 1, "session_a"), ("ROMAGroup/Game", 2, "session_a"),
                   ("romagroup/game", 3, "session_b")])
        fs = [finding("f1", n=1), finding("f2", n=1, kind="security"),
              finding("f3", n=3, status="retracted")]
        led = Ledger(fs, [b])
        findings, batches, errs = reviews.load(led.root)
        self.assertEqual(errs, [])
        rows = {r["author_session"]: r for r in reviews.rates(findings, batches)}
        self.assertEqual(rows["session_a"]["reviewed"], 2)
        self.assertEqual(rows["session_a"]["with_defects"], 1)
        self.assertEqual(rows["session_a"]["defects"], 2)
        self.assertEqual(rows["session_a"]["defect_rate"], 0.5)
        self.assertEqual(rows["session_a"]["kinds"], {"logic-bug": 1, "security": 1})
        self.assertEqual(rows["session_b"]["with_defects"], 0)

    def test_pr_reviewed_twice_counts_once(self):
        b1 = batch([("o/r", 1, "s")], "b1")
        b2 = batch([("O/R", 1, "s")], "b2")
        rows = reviews.rates([], [b1, b2])
        self.assertEqual(rows[0]["reviewed"], 1)


class TestScoreboardJoin(unittest.TestCase):
    def test_defect_marks_pr_not_held_up(self):
        board = prs.build("o", [raw([pr(1), pr(2)])], 90, NOW,
                          reviewed={("org/game", 1): {"defects": 1, "kinds": ["security"]},
                                    ("org/game", 2): {"defects": 0, "kinds": []}})
        by = {p["number"]: p for p in board["prs"]}
        self.assertFalse(by[1]["held_up"])
        self.assertTrue(by[2]["held_up"])
        self.assertEqual(by[1]["defect_kinds"], ["security"])
        g = board["groups"][0]
        self.assertEqual((g["reviewed"], g["with_defects"], g["defect_rate"]), (2, 1, 0.5))

    def test_unreviewed_has_no_rate(self):
        board = prs.build("o", [raw([pr(1)])], 90, NOW)
        self.assertFalse(board["prs"][0]["reviewed"])
        self.assertIsNone(board["groups"][0]["defect_rate"])
        self.assertTrue(board["prs"][0]["held_up"])


def approval(**kw):
    a = {"schema": reviews.APPROVAL_SCHEMA, "repo": "ROMAGroup/X", "pr": 5, "head_sha": "a" * 40,
         "reviewer": "session_rev", "reviewed_at": "2026-12-12T10:00:00Z", "result": "pass",
         "notes": ""}
    a.update(kw)
    return a


class TestApprovals(unittest.TestCase):
    def write(self, d, name, obj):
        (Path(d) / "approvals").mkdir(exist_ok=True)
        (Path(d) / "approvals" / name).write_text(json.dumps(obj))

    def test_good_file_loads(self):
        with tempfile.TemporaryDirectory() as d:
            self.write(d, "romagroup-x-5-aaaaaaaaaaaa.json", approval())
            got, errs = reviews.load_approvals(d)
            self.assertEqual((len(got), errs), (1, []))

    def test_misnamed_and_malformed_rejected(self):
        with tempfile.TemporaryDirectory() as d:
            self.write(d, "x.json", approval())
            self.write(d, "romagroup-x-5-bbbbbbbbbbbb.json",
                       approval(head_sha="b" * 7, result="lgtm", reviewed_at="today"))
            got, errs = reviews.load_approvals(d)
            self.assertEqual(got, [])
            self.assertTrue(any("must be named" in e for e in errs))
            self.assertEqual(sum("bbbbbbbbbbbb" in e for e in errs), 3)

    def test_a_same_session_review_says_so_and_says_what_it_ran(self):
        self.assertEqual(reviews.validate_approval(approval(evidence={"runs": []})), [])
        for bad in ([], None, "read it"):
            self.assertEqual(reviews.validate_approval(approval(evidence=bad)), ["approval: `evidence` must be dict"])
        ok = approval(review_kind="same-session", notes="cargo test: 9 passed")
        self.assertEqual(reviews.validate_approval(ok), [])
        self.assertEqual(reviews.validate_approval(approval(review_kind="independent")), [])
        for bad in ({"review_kind": "same_session"}, {"review_kind": ""}, {"review_kind": None},
                    {"review_kind": ["same-session"]},
                    {"notes": " "}):
            self.assertEqual(len(reviews.validate_approval(ok | bad)), 1, bad)

    def test_a_same_session_review_and_another_sessions_fit_side_by_side(self):
        own = approval(review_kind="same-session", notes="ran it")
        with tempfile.TemporaryDirectory() as d:
            self.write(d, "romagroup-x-5-aaaaaaaaaaaa-same-session.json", own)
            self.write(d, "romagroup-x-5-aaaaaaaaaaaa.json", approval(result="changes-requested"))
            got, errs = reviews.load_approvals(d)
            self.assertEqual((len(got), errs), (2, []))
        with tempfile.TemporaryDirectory() as d:  # each only under its own name
            self.write(d, "romagroup-x-5-aaaaaaaaaaaa.json", own)
            self.write(d, "romagroup-x-5-aaaaaaaaaaaa-same-session.json", approval())
            got, errs = reviews.load_approvals(d)
            self.assertEqual((got, len(errs)), ([], 2))

    def test_wait_uses_first_pass(self):
        w = reviews.review_waits([approval(reviewed_at="2026-12-12T12:00:00Z"),
                                  approval(reviewed_at="2026-12-12T11:00:00Z"),
                                  approval(result="changes-requested", reviewed_at="2026-12-12T09:00:00Z")])
        self.assertEqual(w, {("romagroup/x", 5): "2026-12-12T11:00:00Z"})

    def test_gate_summary(self):
        now = dt.datetime(2026, 12, 12, 14, tzinfo=dt.timezone.utc)
        big = {"repo": "ROMAGroup/X", "number": 5, "state": "merged", "additions": 400,
               "deletions": 0, "created_at": "2026-12-12T08:00:00Z"}
        open_big = {**big, "number": 6, "state": "open"}
        small = {**big, "number": 7, "additions": 10}
        g = prs.review_gate([big, open_big, small],
                            {("romagroup/x", 5): "2026-12-12T11:00:00Z"}, now)
        self.assertEqual((g["passed"], g["median_wait_hours"]), (1, 3.0))
        self.assertEqual(g["waiting_now"], [{"repo": "ROMAGroup/X", "number": 6, "hours": 6.0}])
        self.assertNotIn("review_wait_hours", small)


if __name__ == "__main__":
    unittest.main()
