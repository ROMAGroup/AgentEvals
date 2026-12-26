"""tools/tested.sh: when CI may leave out tests that passed on the same files.

Runs the real script on a small repository, with a stand-in for `gh` that
answers from the list of runs the test gives it."""
import datetime
import json
import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parents[2] / "tools" / "tested.sh"
GH = r'''#!/usr/bin/env python3
import json, os, re, subprocess, sys
state = json.load(open(os.environ["FAKE_GH"]))
if state.get("down"):
    sys.exit("gh: HTTP 502")
if sys.argv[1] == "api":
    # The script must filter by itself: GitHub's own filters are not trusted here.
    jq = sys.argv[sys.argv.index("--jq") + 1]
    print(subprocess.run(["jq", "-r", jq], input=json.dumps({"workflow_runs": state["runs"]}),
                         text=True, capture_output=True, check=True).stdout, end="")
elif sys.argv[1:3] == ["run", "download"]:
    if not state.get("artifact", True):
        sys.exit("no artifact matches any of the names")
    open(os.path.join(sys.argv[sys.argv.index("--dir") + 1], "harness"), "w").write(sys.argv[3])
else:
    sys.exit(f"not expected: {sys.argv}")
'''


@unittest.skipUnless(os.name == "posix" and shutil.which("jq"), "needs bash and jq")
class TestedTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.tmp = Path(tmp.name)
        self.repo = self.tmp / "repo"
        (self.tmp / "bin").mkdir()
        (self.tmp / "bin" / "gh").write_text(GH)
        (self.tmp / "bin" / "gh").chmod(0o755)
        self.git("init", "-q", "-b", "main", str(self.repo), cwd=self.tmp)
        self.code = self.commit({"harness/a.py": "1", "reviews/findings/old.json": "{}"})
        self.commit({"reviews/approvals/one.json": "{}"})
        self.runs = [self.run_of(self.code)]

    def git(self, *args, cwd=None):
        env = dict(os.environ, GIT_CONFIG_GLOBAL="/dev/null", GIT_CONFIG_SYSTEM="/dev/null",
                   GIT_AUTHOR_NAME="t", GIT_AUTHOR_EMAIL="t@t", GIT_COMMITTER_NAME="t", GIT_COMMITTER_EMAIL="t@t")
        return subprocess.run(["git", *args], cwd=cwd or self.repo, env=env, check=True, text=True,
                              capture_output=True).stdout.strip()

    def commit(self, files, on_main=True, remove=()):
        for path, text in files.items():
            p = self.repo / path
            p.parent.mkdir(parents=True, exist_ok=True)
            p.write_text(text)
        for path in remove:
            (self.repo / path).unlink()
        self.git("add", "-A")
        self.git("commit", "-qm", "x")
        if on_main:
            self.git("update-ref", "refs/remotes/origin/main", "HEAD")
        return self.git("rev-parse", "HEAD")

    @staticmethod
    def run_of(sha, id=7, days=1, **more):
        at = datetime.datetime.now(datetime.timezone.utc) - datetime.timedelta(days=days)
        return {"id": id, "head_sha": sha, "event": "push", "head_branch": "main", "conclusion": "success",
                "created_at": at.strftime("%Y-%m-%dT%H:%M:%SZ")} | more

    def ask(self, folder=None, **state):
        (self.tmp / "state.json").write_text(json.dumps({"runs": self.runs} | state))
        r = subprocess.run([str(SCRIPT), str(self.tmp / "got")], cwd=folder or self.repo, text=True, capture_output=True,
                           env=dict(os.environ, PATH=f"{self.tmp / 'bin'}:{os.environ['PATH']}",
                                    FAKE_GH=str(self.tmp / "state.json"), GITHUB_REPOSITORY="o/r"))
        self.assertEqual(r.returncode, 0, r.stderr)
        return r.stdout.strip()

    def test_added_records_were_tested_with_the_commit_before_them(self):
        self.runs.append(self.run_of(self.code, id=6))  # one is enough
        self.assertEqual(self.ask(), "7")
        self.assertEqual((self.tmp / "got" / "harness").read_text(), "7")
        # And on a pull request's branch.
        self.commit({"reviews/approvals/two.json": "{}", "reviews/batches/b.json": "{}"}, on_main=False)
        self.assertEqual(self.ask(), "7")

    def test_anything_else_is_tested(self):
        for files, remove in (({"harness/a.py": "2"}, ()), ({".github/workflows/check.yml": ""}, ()),
                              ({"reviews/findings/old.json": "[]"}, ()), ({}, ("reviews/findings/old.json",)),
                              ({"reviews/approvals/notes.txt": ""}, ()), ({"reviews/approvals/a/b.json": ""}, ()),
                              ({"reviews/other/b.json": ""}, ()), ({"reviews/approvals/b.json.txt": ""}, ()),
                              ({"results/reviews/approvals/b.json": ""}, ()),
                              ({"reviews/approvals/ü.json": ""}, ()), ({"reviews/approvals/a\nb.json": ""}, ())):
            with self.subTest(files=files, remove=remove):
                start = self.git("rev-parse", "HEAD")
                self.commit(files | {"reviews/approvals/also.json": "{}"}, on_main=False, remove=remove)
                self.assertEqual(self.ask(), "")
                self.git("reset", "-q", "--hard", start)

    def test_a_link_is_no_record(self):
        (self.repo / "reviews/approvals/link.json").symlink_to("one.json")
        self.commit({}, on_main=False)
        self.assertEqual(self.ask(), "")

    def test_a_record_moved_in_from_elsewhere_is_tested(self):
        self.commit({"reviews/approvals/a.py.json": "1"}, on_main=False, remove=["harness/a.py"])
        self.assertEqual(self.ask(), "")

    def test_the_newest_run_on_the_same_files_is_named(self):
        edited = self.commit({"harness/a.py": "2"})
        self.assertEqual(self.ask(), "")  # its own run hasn't passed yet
        self.runs.insert(0, self.run_of(edited, id=8))
        self.commit({"reviews/approvals/two.json": "{}"})
        self.assertEqual(self.ask(), "8")
        self.commit({"harness/a.py": "1"})  # and back: the first run had these files, but for a record
        self.assertEqual(self.ask(), "7")

    def test_a_run_after_an_edited_record_counts(self):
        later = self.commit({"reviews/findings/old.json": "[]"})
        self.assertEqual(self.ask(), "")
        self.runs.insert(0, self.run_of(later, id=9))
        self.assertEqual(self.ask(), "9")

    def test_the_folder_it_runs_in_does_not_matter(self):
        # check.yml's rust-harness job runs it from crates/harness.
        self.runs = [self.run_of(self.commit({"crates/harness/a.rs": "1"}), id=8)]
        self.git("config", "diff.relative", "true")
        inside = self.repo / "crates" / "harness"
        self.assertEqual((self.ask(), self.ask(inside)), ("8", "8"))
        self.commit({"docs/a.md": "1"}, on_main=False)
        self.assertEqual((self.ask(), self.ask(inside)), ("", ""))

    def test_only_a_recent_passed_run_on_main_counts(self):
        for run in ({"conclusion": "failure"}, {"conclusion": None}, {"event": "pull_request"},
                    {"event": "workflow_dispatch"}, {"head_branch": "other"}, {"days": 8}, {"head_sha": "0" * 40}):
            with self.subTest(run):
                self.runs = [self.run_of(self.code) | run if "days" not in run else self.run_of(self.code, **run)]
                self.assertEqual(self.ask(), "")
        self.runs = []
        self.assertEqual(self.ask(), "")

    def test_in_doubt_everything_is_tested(self):
        self.assertEqual(self.ask(down=True), "")
        self.assertEqual(self.ask(artifact=False), "")
        # A grep that can't say anything says nothing.
        (self.tmp / "bin" / "grep").write_text("#!/bin/sh\nexit 2\n")
        (self.tmp / "bin" / "grep").chmod(0o755)
        self.assertEqual(self.ask(), "")


if __name__ == "__main__":
    unittest.main()
