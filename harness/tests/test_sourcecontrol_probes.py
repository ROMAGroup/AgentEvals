import os
import sys
import tempfile
import threading
import unittest
from pathlib import Path

from harness import systems

# A stand-in for `sc`: every command succeeds except `commit` in the
# working copy named in FAIL_IN, which is refused.
FAKE_SC = '''#!/usr/bin/env python3
import os, sys
from pathlib import Path
cmd = sys.argv[1]
if cmd == "clone":
    Path(sys.argv[3]).mkdir()
if cmd == "commit" and Path.cwd().name == os.environ.get("FAIL_IN"):
    sys.stderr.write("refused\\n"); sys.exit(2)
'''


@unittest.skipIf(sys.platform == "win32", "shebang binary")
class ConcurrencyProbesTest(unittest.TestCase):
    def setUp(self):
        self.bin = Path(tempfile.mkdtemp()) / "sc"
        self.bin.write_text(FAKE_SC)
        self.bin.chmod(0o755)
        _, probes = systems.load("sourcecontrol")
        self.probes = {p["id"]: p for p in probes}

    def run_probe(self, pid, fail_in):
        out = []
        t = threading.Thread(target=lambda: out.extend(systems.run_probes(
            [self.probes[pid]], self.bin, env={"FAIL_IN": fail_in})), daemon=True)
        t.start()
        t.join(30)
        self.assertFalse(t.is_alive(), f"{pid} hung: a worker failed before the barrier "
                                       "and the others waited for it forever")
        return out[0]

    def test_parallel_land_worker_failure_is_reported_not_a_hang(self):
        r = self.run_probe("parallel-land", "w3")
        self.assertFalse(r["ok"])
        self.assertIn("refused", r["error"])

    def test_race_same_file_worker_failure_is_reported_not_a_hang(self):
        r = self.run_probe("race-same-file", "b")
        self.assertFalse(r["ok"])
        self.assertIn("refused", r["error"])


if __name__ == "__main__":
    unittest.main()
