"""roma-reviewer posts only a well-formed verdict for the commit it was asked about."""
import io
import json
import re
import tempfile
import unittest
from contextlib import redirect_stdout
from pathlib import Path
from unittest import mock

from harness import reviewer

HEAD = "a" * 40
WORKFLOW = Path(__file__).resolve().parents[2] / ".github" / "workflows" / "reviewer.yml"


def verdict(**over):
    return {"head_sha": HEAD, "result": "pass", "summary": "ok", "findings": [],
            "sabotage": [{"change": "drop the check", "failing_test": "t_check"}],
            "commands": [{"command": "cargo test", "result": "12 passed"}], **over}


FINDING = {"where": "a.rs:3", "problem": "overflow", "failing_input": "u32::MAX"}


class TestVerdict(unittest.TestCase):
    def test_good_verdicts(self):
        self.assertEqual(reviewer.problems(verdict(), HEAD), [])
        self.assertEqual(reviewer.problems(
            verdict(result="changes-requested", findings=[FINDING]), HEAD), [])

    def test_bad_verdicts_are_refused(self):
        for bad in (None, [], {}, verdict(head_sha="b" * 40), verdict(result="approve"),
                    verdict(findings=[FINDING]), verdict(result="changes-requested"),
                    verdict(sabotage=["x"]), verdict(commands=None), verdict(summary=" "),
                    verdict(result="changes-requested", findings=[{**FINDING, "where": ""}])):
            with self.subTest(bad=bad):
                self.assertTrue(reviewer.problems(bad, HEAD))

    def test_only_a_backed_pass_approves_code(self):
        self.assertEqual(reviewer.event(verdict(), ["a.rs"]), "APPROVE")
        self.assertEqual(reviewer.event(verdict(sabotage=[]), ["a.rs", "b.md"]), "COMMENT")
        self.assertEqual(reviewer.event(verdict(commands=[]), ["a.rs"]), "COMMENT")
        self.assertEqual(reviewer.event(verdict(sabotage=[], commands=[]), ["b.md"]), "APPROVE")
        self.assertEqual(reviewer.event(verdict(result="changes-requested"), ["b.md"]), "REQUEST_CHANGES")

    def test_body_pings_nobody_and_fits(self):
        text = reviewer.body(verdict(summary="@someone <!-- x " + "y" * 70000), "APPROVE", "u")
        self.assertNotIn("@someone", text)
        self.assertNotIn("<!--", text)
        self.assertLess(len(text), 65536)


class TestTarget(unittest.TestCase):
    def test_only_org_repos_and_numbers(self):
        self.assertEqual(reviewer.target("ROMAGroup/Rivet", "7"), ("ROMAGroup/Rivet", 7))
        for repo, pr in (("Other/Rivet", "7"), ("ROMAGroup/..", "7"), ("ROMAGroup/a/b", "7"),
                         ("ROMAGroup/a\n", "7"), ("ROMAGroup/a", "0"), ("ROMAGroup/a", "7;x")):
            with self.subTest(repo=repo, pr=pr), self.assertRaises(SystemExit):
                reviewer.target(repo, pr)

    def test_forks_and_closed_prs_are_refused(self):
        def pr(state, full):
            return {"state": state, "head": {"repo": full and {"full_name": full}}}
        self.assertIsNone(reviewer.refuse(pr("open", "ROMAGroup/X"), "ROMAGroup/X"))
        for p in (pr("closed", "ROMAGroup/X"), pr("open", "evil/X"), pr("open", None)):
            self.assertTrue(reviewer.refuse(p, "ROMAGroup/X"))


class TestPost(unittest.TestCase):
    def post(self, run, head=HEAD, publish=True):
        sent = []

        def api(path, body=None):
            if body is not None:
                sent.append(body)
                return {"html_url": "u"}
            if "/files" in path:
                return [{"filename": "a.rs"}]
            return {"state": "open", "head": {"sha": head, "repo": {"full_name": "ROMAGroup/X"}}}
        with tempfile.TemporaryDirectory() as d, mock.patch.object(reviewer, "api", api), \
                redirect_stdout(io.StringIO()):
            path = Path(d) / "v.json"
            path.write_text(json.dumps(run))
            args = ["post", "--repo", "ROMAGroup/X", "--pr", "1", "--head", HEAD, "--verdict", str(path)]
            try:
                reviewer.main(args + (["--publish"] if publish else []))
            except SystemExit:
                return None
        return sent

    def test_posts_on_the_reviewed_commit(self):
        sent = self.post({"structured_output": verdict()})
        self.assertEqual([(s["commit_id"], s["event"]) for s in sent], [(HEAD, "APPROVE")])

    def test_posts_nothing_when_it_should_not(self):
        self.assertEqual(self.post({"structured_output": verdict()}, publish=False), [])
        self.assertIsNone(self.post({"structured_output": verdict()}, head="c" * 40))
        self.assertIsNone(self.post({"is_error": True, "structured_output": verdict()}))
        self.assertIsNone(self.post({"result": "pass"}))


class TestWorkflow(unittest.TestCase):
    def test_the_app_key_and_pr_code_never_share_a_job(self):
        text = WORKFLOW.read_text()
        jobs = dict(re.findall(r"^  (\w+):\n((?:    .*\n|\n)+)", text.split("\njobs:\n")[1], re.M))
        self.assertEqual(set(jobs), {"prepare", "review", "post"})
        self.assertIn("path: target", jobs["review"])
        self.assertNotIn("REVIEWER_APP_KEY", jobs["prepare"] + jobs["review"])
        self.assertNotIn("github.token", jobs["review"])
        self.assertNotIn("path: target", jobs["post"])
        self.assertNotIn("CLAUDE_CODE_OAUTH_TOKEN", jobs["post"])
        self.assertEqual(text.count("actions/checkout@"), text.count("persist-credentials: false"))
        for run in re.findall(r"run: (?:\|\n((?: {10}.*\n)+)|(.*))", text):
            self.assertNotIn("${{", "".join(run))


if __name__ == "__main__":
    unittest.main()
