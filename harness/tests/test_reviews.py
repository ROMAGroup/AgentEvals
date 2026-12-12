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
         "repo": repo, "pr": n, "author_session": "session_a", "author_model": "Claude Opus 5.5",
         "kind": kind, "severity": "medium", "caught_by": "independent-review",
         "how": "new-test", "status": status, "summary": "x",
         "fix": "https://github.com/ROMAGroup/Game/pull/9" if status == "fixed" else "",
         "issue": "", "reviewer": "session_r"}
    f.update(kw)
    return f


def batch(prs_, id="b1"):
    return {"schema": reviews.BATCH_SCHEMA, "id": id, "reviewed_on": "2026-12-12",
            "reviewer": "session_r",
            "prs": [{"repo": r, "pr": n, "author_session": s, "author_model": "Claude Opus 5.5"}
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


if __name__ == "__main__":
    unittest.main()
