import sys
import tempfile
import unittest
from pathlib import Path

from harness import systems

PROBES = '''
from harness.systems import ProbeFailed, probe

@probe("echo-works", "correctness", what="the binary answers")
def echo(ctx):
    r = ctx.run("hello")
    return {"ok": r.stdout.strip() == "hello", "metrics": {"call_ms": 1.0}}

@probe("broken", "security")
def broken(ctx):
    ctx.run("--fail")
'''

FAKE_BIN = '''#!/usr/bin/env python3
import sys
if "--fail" in sys.argv:
    sys.stderr.write("refused\\n"); sys.exit(3)
print(" ".join(sys.argv[1:]))
'''


class SystemsTest(unittest.TestCase):
    def setUp(self):
        self.d = Path(tempfile.mkdtemp())
        (self.d / "fake").mkdir()
        (self.d / "fake" / "system.toml").write_text('build = "true"\nbinary = "bin/fake"\n')
        (self.d / "fake" / "probes.py").write_text(PROBES)
        b = self.d / "bin" / "fake"
        b.parent.mkdir()
        b.write_text(FAKE_BIN)
        b.chmod(0o755)
        self.bin = b

    @unittest.skipIf(sys.platform == "win32", "shebang binary")
    def test_run_probes_pass_and_fail(self):
        cfg, probes = systems.load("fake", self.d)
        self.assertEqual([p["id"] for p in probes], ["echo-works", "broken"])
        out = systems.run_probes(probes, self.bin)
        self.assertTrue(out[0]["ok"])
        self.assertEqual(out[0]["metrics"], {"call_ms": 1.0})
        self.assertFalse(out[1]["ok"])
        self.assertIn("exited 3: refused", out[1]["error"])
        only = systems.run_probes(probes, self.bin, only={"broken"})
        self.assertEqual([p["id"] for p in only], ["broken"])

    def test_bad_kind_rejected(self):
        with self.assertRaises(ValueError):
            systems.probe("x", "vibes")

    def test_compare_flags_slowdowns_on_same_host_only(self):
        h = {"os": "Linux", "machine": "x", "cpus": 4, "python": "3.12"}
        prev = {"host": h, "probes": [{"id": "p", "version": 1, "metrics": {"land_ms": 10, "n": 5}}]}
        cur = {"host": h, "probes": [{"id": "p", "version": 1, "metrics": {"land_ms": 20, "n": 50}}]}
        self.assertEqual(systems.compare(prev, cur), ["p.land_ms: 10 -> 20 ms (+100%)"])
        cur["probes"][0]["metrics"]["land_ms"] = 12
        self.assertEqual(systems.compare(prev, cur), [])
        cur["probes"][0]["metrics"]["land_ms"] = 20
        self.assertEqual(systems.compare(prev, {**cur, "host": {**h, "cpus": 8}}), [])
        cur["probes"][0]["version"] = 2
        self.assertEqual(systems.compare(prev, cur), [])

    def test_real_systems_load(self):
        for name in systems.systems():
            cfg, probes = systems.load(name)
            self.assertIn("build", cfg)
            self.assertTrue(probes)
            ids = [p["id"] for p in probes]
            self.assertEqual(len(ids), len(set(ids)), f"{name}: duplicate probe ids")


if __name__ == "__main__":
    unittest.main()
