"""crates/harness/parity.sh says why the two harnesses differ."""
import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parents[2] / "crates" / "harness" / "parity.sh"


@unittest.skipUnless(os.name == "posix" and shutil.which("bash") and SCRIPT.is_file(), "needs bash and parity.sh")
class TestParity(unittest.TestCase):
    def ledger(self, rust):
        """The short comparison, with the script `rust` as the Rust harness."""
        with tempfile.TemporaryDirectory() as d:
            harness = Path(d) / "harness"
            harness.write_text(f"#!/bin/sh\n{rust}\n")
            harness.chmod(0o755)
            r = subprocess.run(["bash", str(SCRIPT), "ledger"], capture_output=True, text=True, timeout=120,
                               env=os.environ | {"HARNESS_BIN": str(harness), "PYTHON": sys.executable})
        return r.returncode, r.stdout

    def test_a_difference_comes_with_what_each_said_on_stderr(self):
        code, out = self.ledger("echo 'FAIL: test_it' >&2; exit 1")
        self.assertEqual(code, 1, out)
        self.assertIn("DIFF  ledger: check\n", out)
        self.assertIn("      what the Rust harness said on stderr:\n      | FAIL: test_it\n", out)
        # The Python harness runs its one unit test for `check`.
        python = out.split("what the Python harness said on stderr:\n")[1].split("what the Rust")[0]
        self.assertIn("      | Ran 1 test in ", python)

    def test_one_that_was_killed_comes_with_it_too(self):
        code, out = self.ledger("echo 'last words' >&2; kill -9 $$")
        self.assertEqual(code, 1, out)
        self.assertRegex(out, r"DIED  ledger: check: .* ended with 'exit 137'\n")
        self.assertIn("      | last words\n", out)
        self.assertNotIn("same  ", out)


if __name__ == "__main__":
    unittest.main()
