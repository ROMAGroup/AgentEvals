import os
import sys
import tempfile
import threading
import unittest
from pathlib import Path

from harness import systems

# A stand-in for `sc`: every command succeeds except `commit` in the
# working copy named in FAIL_IN, which is refused.
FAKE_SC = '''#!/bin/sh
case $1 in
clone) mkdir "$3" ;;
commit) if [ "${PWD##*/}" = "$FAIL_IN" ]; then echo refused >&2; exit 2; fi ;;
esac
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
