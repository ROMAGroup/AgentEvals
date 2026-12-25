import json
import tempfile
import unittest
from pathlib import Path
from unittest import mock

from harness import learn


def pr(n, held=True, size="S", red=0, **kw):
    return {"repo": "O/R", "number": n, "title": f"pr {n}", "state": "merged", "held_up": held,
            "size": size, "ci_red_runs": red, "agent": "claude-code", "kind": "code",
            "reverted_by": None, "fixups": [], **kw}


class LearnTest(unittest.TestCase):
    def test_predictor_needs_enough_bad_prs(self):
        board = {"prs": [pr(i) for i in range(30)] + [pr(99, held=False, size="XL")]}
        got = {t["trait"]: t for t in learn.predictors(board)["traits"]}
        self.assertEqual(got["large (L/XL)"]["verdict"], "not enough bad PRs yet")

    def test_predictor_calls_clear_link_only(self):
        good = [pr(i) for i in range(60)]
        bad_large = [pr(100 + i, held=False, size="XL") for i in range(12)]
        got = {t["trait"]: t for t in learn.predictors({"prs": good + bad_large})["traits"]}
        self.assertEqual(got["large (L/XL)"]["verdict"], "predicts trouble")
        self.assertEqual(got["large (L/XL)"]["bad_with"], 12)
        self.assertEqual(got["code change"]["verdict"], "trait on all or none")

    def test_reviewed_prs_are_the_basis_once_any_exist(self):
        unreviewed = [pr(i) for i in range(100)]
        rev = [pr(200 + i, reviewed=True, defects=1 if i < 6 else 0, size="XL" if i < 6 else "S")
               for i in range(20)]
        got = learn.predictors({"prs": unreviewed + rev})
        self.assertEqual((got["basis"], got["merged"], got["bad"]), ("reviewed PRs", 20, 6))
        large = next(t for t in got["traits"] if t["trait"] == "large (L/XL)")
        self.assertEqual(large["verdict"], "predicts trouble")

    def test_instant_merge_counts_as_fast(self):
        # hours_to_merge is rounded to 2 places: a PR merged within 18 s is 0.0.
        fast = learn.TRAITS["merged within 10 min"]
        self.assertTrue(fast(pr(1, hours_to_merge=0.0)))
        self.assertTrue(fast(pr(1, hours_to_merge=0.1)))
        self.assertFalse(fast(pr(1, hours_to_merge=0.5)))
        self.assertFalse(fast(pr(1, hours_to_merge=None)))

    def test_defects_count_as_bad(self):
        self.assertTrue(learn.is_bad(pr(1, defects=1)))
        self.assertFalse(learn.is_bad(pr(1)))

    def test_eval_signal(self):
        from harness import evalpkg

        def rows(eid, scores_by_model):
            return [{"eval_id": eid, "eval_version": evalpkg.load(eid).version, "runner": "claude",
                     "model": m, "scores": ss} for m, ss in scores_by_model.items()]
        all_ok = rows("gameplay/grid-pathfinding", {"a": [1.0] * 6, "b": [1.0] * 6})
        split = rows("gameplay/platformer-jump", {"a": [1.0] * 6, "b": [0.2] * 6})
        few = rows("engine/fixed-timestep-loop", {"a": [0.5] * 3})
        got = {r["eval"]: r["verdict"] for r in learn.eval_signal(all_ok + split + few)}
        self.assertTrue(got["gameplay/grid-pathfinding"].startswith("too easy"))
        self.assertEqual(got["gameplay/platformer-jump"], "separates models")
        self.assertTrue(got["engine/fixed-timestep-loop"].startswith("not enough runs"))

    def test_eval_signal_reads_recorded_runs(self):
        # Result files hold one run each, with per-trial `scores`, not a
        # `score`: `harness learn` raised KeyError as soon as one existed.
        # Trials are counted, and only the eval's current version is judged.
        from harness import evalpkg, results
        self.assertTrue(all("score" not in r for r in results.load_all()))
        learn.eval_signal()  # the real results dir must not crash it
        eid = "gameplay/grid-pathfinding"
        cur = evalpkg.load(eid).version

        def run(model, scores, version=cur):
            return {"eval_id": eid, "eval_version": version, "runner": "claude",
                    "model": model, "scores": scores, "trials": len(scores)}
        got = {r["eval"]: r for r in learn.eval_signal([run("a", [1.0] * 5), run("b", [1.0] * 5)])}
        self.assertEqual(got[eid]["trials"], 10)
        self.assertTrue(got[eid]["verdict"].startswith("too easy"))
        old = [run("a", [1.0] * 5, cur - 1), run("b", [1.0] * 5, cur - 1)]
        got = {r["eval"]: r for r in learn.eval_signal(old + [run("a", [0.4, 0.6])])}
        self.assertTrue(got[eid]["verdict"].startswith("not enough runs"),
                        "an older version's runs say nothing about the current one")
        open_ = [dict(run(m, [1.0] * 5), protected=False) for m in "ab"]
        self.assertEqual({r["eval"]: r for r in learn.eval_signal(open_)}[eid]["trials"], 0)

    def test_candidates_from_scoreboard_and_drafts(self):
        board = {"prs": [pr(5, held=False, reverted_by=7), pr(6, fixups=[8]), pr(9),
                         pr(10, playtest={"result": "fail"})]}
        cands, _ = learn.candidates(board)
        srcs = {c["source"]: c for c in cands if c["from"] == "scoreboard"}
        self.assertEqual(sorted(srcs), ["R#10", "R#5", "R#6"])
        self.assertIn("fixed up by #8", srcs["R#6"]["summary"])
        d = learn.draft(srcs["R#5"], tempfile.mkdtemp())
        self.assertIn("Source: R#5", (Path(d) / "eval.md").read_text())

    def test_a_replayed_finding_is_covered_and_its_neighbours_are_not(self):
        findings = [{"id": i, "status": "fixed", "repo": "O/R", "pr": 1, "kind": "logic-bug",
                     "severity": "low", "summary": i} for i in ("a", "b", "c")]
        with tempfile.TemporaryDirectory() as d, \
                mock.patch.object(learn, "REPLAYS", Path(d)), \
                mock.patch.object(learn.reviews, "load", return_value=(findings, [], [])):
            (Path(d) / "r-2.json").write_text(json.dumps({"findings": ["a"], "retired": ""}))
            (Path(d) / "r-3.json").write_text(json.dumps({"findings": ["c"], "retired": "x"}))
            got = {c["summary"]: c["covered"] for c in learn.candidates()[0]
                   if c["from"].startswith("review finding")}
        self.assertEqual(got, {"a": True, "b": False, "c": False})

    def test_probe_signal_keeps_quiet_guards(self):
        for row in learn.probe_signal():
            if row["kind"] == "security":
                self.assertNotIn("weekly", row["verdict"])


if __name__ == "__main__":
    unittest.main()
