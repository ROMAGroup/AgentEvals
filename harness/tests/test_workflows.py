"""CI workflows fail when the command they run fails."""
import re
import unittest
from pathlib import Path

WORKFLOWS = Path(__file__).resolve().parents[2] / ".github" / "workflows"


def steps(text):
    """Each step of a workflow as text, split at its `- ` line."""
    return re.split(r"\n(?=\s*- )", text)


class TestWorkflows(unittest.TestCase):
    def test_run_piped_into_tee_fails_when_the_command_fails(self):
        # GitHub's default `run` shell is `bash -e {0}` without pipefail, so
        # `cmd | tee` passes when cmd fails. `shell: bash` adds -o pipefail.
        for wf in sorted(WORKFLOWS.glob("*.y*ml")):
            text = wf.read_text()
            default_bash = re.search(r"^defaults:\s*\n\s+run:\s*\n\s+shell:\s*bash\b", text, re.M)
            for step in steps(text):
                if not re.search(r"^\s*-?\s*run:", step, re.M) or not re.search(r"\|\s*tee\b", step):
                    continue
                with self.subTest(workflow=wf.name, step=step.strip()[:60]):
                    self.assertTrue(default_bash or re.search(r"^\s*shell:\s*bash\b", step, re.M)
                                    or "pipefail" in step,
                                    "piped run step needs `shell: bash` (pipefail)")

    def test_everything_runs_on_main(self):
        # Only a pull request may leave tests out (handbook: speed.md), so
        # whatever names a tested run is asked for pull requests alone.
        text = (WORKFLOWS / "check.yml").read_text()
        asks = [s for s in steps(text) if re.search(r"run:.*tested\.sh", s)]
        self.assertEqual(len(asks), 3)
        for step in asks:
            self.assertRegex(step, r"\n\s+if: github\.event_name == 'pull_request'\n")

    def test_the_scoreboard_keeps_its_cache_even_when_stopped(self):
        every = steps((WORKFLOWS / "scoreboard.yml").read_text())
        restore, = [s for s in every if "actions/cache/restore@" in s]
        save, = [s for s in every if "actions/cache/save@" in s]
        score, = [s for s in every if "harness prs" in s]
        file = re.search(r"--cache (\S+?)\"", score).group(1)
        for step in (restore, save):
            self.assertRegex(step, rf"\n\s+path: {re.escape(file)}\n")
        key = lambda step: re.search(r"\n\s+key: (.*)", step).group(1)
        self.assertEqual(key(restore), key(save))
        prefix = re.search(r"\n\s+restore-keys: (\S+)", restore).group(1)
        self.assertTrue(key(save).startswith(prefix))
        self.assertRegex(save, r"\n\s+if: always\(\)\n")
        self.assertRegex(score, r"\n\s+timeout-minutes: 4\n")  # under the job's 5: time to save


if __name__ == "__main__":
    unittest.main()
