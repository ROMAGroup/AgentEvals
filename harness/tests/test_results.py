import json
import tempfile
import unittest
from pathlib import Path
from unittest import mock

from harness import results


def rec(name, scores, date="2026-12-01", **kw):
    r = {"eval_id": "e/x", "eval_version": 1, "runner": "claude", "model": "m",
         "setup": "claude", "scores": scores, "status": "complete", "date": date,
         "flagged_trials": [], "supersedes": None}
    r.update(kw)
    return name, r


class TestResults(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.dir = Path(self.tmp.name)
        self.patch = mock.patch.object(results, "RESULTS", self.dir)
        self.patch.start()

    def tearDown(self):
        self.patch.stop()
        self.tmp.cleanup()

    def write(self, *recs):
        for name, r in recs:
            (self.dir / name).write_text(json.dumps(r))

    def test_regression_detected(self):
        self.write(rec("a.json", [1.0] * 5, "2026-11-01"), rec("b.json", [0.4] * 5, "2026-12-01"))
        self.assertEqual(len(results.regressions()), 1)

    def test_noise_not_flagged(self):
        self.write(rec("a.json", [1.0, 0.0, 1.0, 0.0, 1.0], "2026-11-01"),
                   rec("b.json", [0.0, 1.0, 0.0, 1.0, 1.0], "2026-12-01"))
        self.assertEqual(results.regressions(), [])

    def test_superseded_ignored(self):
        self.write(rec("a.json", [1.0] * 5, "2026-11-01"),
                   rec("b.json", [0.0] * 5, "2026-12-01"),
                   rec("c.json", [1.0] * 5, "2026-12-02", supersedes="b.json"))
        self.assertEqual(results.regressions(), [])

    def test_report_lists_groups(self):
        self.write(rec("a.json", [1.0, 0.5]))
        out = results.report()
        self.assertIn("e/x", out)
        self.assertIn("0.75", out)


if __name__ == "__main__":
    unittest.main()


class TestIsolatedRunsAreTheirOwnSetup(unittest.TestCase):
    def test_isolation_splits_the_group(self):
        from harness import results
        base = {"eval_id": "research/x", "eval_version": 1, "runner": "claude",
                "model": "m", "setup": "claude"}
        self.assertNotEqual(results.key(dict(base, isolated=True)),
                            results.key(dict(base, isolated=False)))
        self.assertEqual(results.key(dict(base, isolated=None)), results.key(base))

    def test_scores_an_answer_could_have_written_are_kept_apart(self):
        from harness import results
        base = {"eval_id": "a/b", "eval_version": 1, "runner": "claude", "model": "m", "setup": "claude"}
        self.assertEqual(results.key(dict(base, protected=False))[-1], "claude unprotected")
        for other in (True, None):  # None: no code of the answer's runs
            self.assertEqual(results.key(dict(base, protected=other)), results.key(base))
