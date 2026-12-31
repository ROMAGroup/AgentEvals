import json
import os
import shutil
import subprocess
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

    @unittest.skipIf(sys.platform == "win32", "shebang binary")
    def test_slowdown_compared_with_last_run_on_this_host_not_the_last_run(self):
        # A run from another kind of host recorded since must not hide a
        # slowdown against the last run on this one (docs/systems.md).
        import argparse
        import contextlib
        import io
        import json
        from unittest import mock
        res = self.d / "results"
        (res / "fake").mkdir(parents=True)
        here = systems.host()
        other = {**here, "os": "Elsewhere"}

        def rec(name, h, ms):
            (res / "fake" / name).write_text(json.dumps({
                "host": h, "probes": [{"id": "echo-works", "version": 1, "ok": True,
                                       "metrics": {"call_ms": ms}}]}))
        rec("2026-01-01T000000Z-a.json", here, 0.1)
        rec("2026-01-02T000000Z-b.json", other, 1.0)
        a = argparse.Namespace(action="run", system="fake", checkout=str(self.d), no_build=True,
                               probe=["echo-works"], run_by=None, json=False, record=False)
        out = io.StringIO()
        with mock.patch.object(systems, "SYSTEMS", self.d), \
                mock.patch.object(systems, "RESULTS", res), contextlib.redirect_stdout(out):
            systems.cmd_system(a)
        self.assertIn("echo-works.call_ms: 0.1 -> 1.0 ms", out.getvalue())

    def test_compare_flags_memory_growth_too(self):
        h = {"os": "Linux", "machine": "x", "cpus": 4, "python": "3.12"}
        prev = {"host": h, "probes": [{"id": "p", "version": 1, "metrics": {"push_mb": 10, "push_ms": 5}}]}
        cur = {"host": h, "probes": [{"id": "p", "version": 1, "metrics": {"push_mb": 40, "push_ms": 5}}]}
        self.assertEqual(systems.compare(prev, cur), ["p.push_mb: 10 -> 40 MB (+300%)"])
        cur["probes"][0]["metrics"]["push_mb"] = None  # not measured on this platform
        self.assertEqual(systems.compare(prev, cur), [])

    def test_measure_reports_the_childs_own_peak(self):
        env = dict(os.environ)
        small = [sys.executable, "-c", "print('hi')"]
        big = [sys.executable, "-c", "x = bytearray(200 << 20); x[::4096] = b'1' * len(x[::4096]); print(len(x))"]
        r, ms, small_mb = systems.run_measured(small, self.d, env, 60)
        self.assertEqual((r.returncode, r.stdout.strip()), (0, "hi"))
        self.assertGreater(ms, 0)
        r, _, big_mb = systems.run_measured(big, self.d, env, 60)
        self.assertEqual(r.stdout.strip(), str(200 << 20))
        if small_mb is None:  # a platform with no way to read it
            return
        # A Python that touched 200 MB peaks above 200 MB; one that only
        # printed stays far below. If the parent's own size leaked into the
        # child's figure, both would read the same.
        self.assertGreater(big_mb, 200)
        self.assertLess(small_mb, 100)

    def test_measure_keeps_exit_code_output_and_timeout(self):
        env = dict(os.environ)
        r, _, _ = systems.run_measured(
            [sys.executable, "-c", "import sys; sys.stderr.write('no'); sys.exit(3)"], self.d, env, 60)
        self.assertEqual((r.returncode, r.stderr), (3, "no"))
        with self.assertRaises(subprocess.TimeoutExpired):
            systems.run_measured([sys.executable, "-c", "import time; time.sleep(30)"], self.d, env, 1)

    @unittest.skipIf(sys.platform == "win32", "Windows reads the child's own handle")
    def test_measure_never_reports_the_harness_size_for_a_quick_child(self):
        # Review finding 2026-12-17-agentevals-88-measure-reports-harness-size:
        # a child that exits before the first /proc sample read as the
        # harness's own peak (300 MB here) instead of its own (about 1 MB).
        quick = shutil.which("true")
        if not quick:
            self.skipTest("no `true` program")
        code = ("import json, os, sys; sys.path.insert(0, sys.argv[1]); from harness import systems; "
                "b = bytearray(300 << 20); b[::4096] = b'1' * len(b[::4096]); "
                "print(json.dumps([systems.run_measured([sys.argv[2]], sys.argv[3], dict(os.environ), 30)[2] "
                "for _ in range(20)]))")
        root = Path(systems.__file__).resolve().parent.parent
        r = subprocess.run([sys.executable, "-c", code, str(root), quick, str(self.d)],
                           capture_output=True, text=True, timeout=120)
        self.assertEqual(r.returncode, 0, r.stderr)
        peaks = json.loads(r.stdout)
        # Unknown (None) is honest; the harness's 300 MB is not the child's.
        self.assertEqual([mb for mb in peaks if mb is not None and mb >= 100], [], peaks)

    @unittest.skipUnless(sys.platform.startswith("linux"), "sizes are sampled from /proc")
    def test_measure_waits_for_the_program_to_be_loaded(self):
        # On Linux 7.0 Popen could return while the child was still a copy of
        # the harness, whose size was then given as the program's. Here it is
        # one for 0.1 s each time.
        code = ("import json, os, sys, time, types; sys.path.insert(0, sys.argv[1]); from harness import systems\n"
                "def early(argv, **_):\n"
                "    pid = os.fork()\n"
                "    if pid == 0:\n"
                "        time.sleep(0.1)\n"
                "        os.execvp(argv[0], argv)\n"
                "    return types.SimpleNamespace(pid=pid, returncode=None, kill=lambda: None)\n"
                "systems.subprocess.Popen = early\n"
                "b = bytearray(300 << 20); b[::4096] = b'1' * len(b[::4096])\n"
                "print(json.dumps([systems.run_measured(['sleep', s], sys.argv[2], dict(os.environ), 30)[2] "
                "for s in ('0', '1')]))")
        root = Path(systems.__file__).resolve().parent.parent
        r = subprocess.run([sys.executable, "-c", code, str(root), str(self.d)],
                           capture_output=True, text=True, timeout=120)
        self.assertEqual(r.returncode, 0, r.stderr)
        quick, slow = json.loads(r.stdout)
        self.assertLess(quick or 0, 100)
        self.assertIsNotNone(slow, "a program that runs for a second has a size")
        self.assertLess(slow, 100)

    def test_real_systems_load(self):
        for name in systems.systems():
            cfg, probes = systems.load(name)
            self.assertIn("build", cfg)
            self.assertTrue(probes)
            ids = [p["id"] for p in probes]
            self.assertEqual(len(ids), len(set(ids)), f"{name}: duplicate probe ids")


if __name__ == "__main__":
    unittest.main()
