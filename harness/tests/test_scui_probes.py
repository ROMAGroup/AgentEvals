import os
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

from harness import systems

# Stands in for scui's `listbench`. It follows the listbench protocol and
# stays on the CPU, like the real one on a machine with no usable GPU. With
# TRIED_GPU set, auto mode logs what the real shell logs when its governor
# asked for the GPU and the GPU could not be made.
FAKE_LISTBENCH = '''#!/usr/bin/env python3
import os, sys, time
if os.environ.get("TRIED_GPU") and os.environ.get("SCUI_BACKEND") == "auto":
    print("scui: staying on the CPU: no GPU adapter", flush=True)
print(f"FIRST_FRAME_EPOCH_MS {time.time() * 1000:.0f}", flush=True)
secs = float(os.environ.get("BENCH_SECS") or 0.2)
time.sleep(min(secs, 0.2))
frames = int(os.environ.get("FAKE_FRAMES") or 60)
print(f"FRAMES {frames} PRESENTS 1 SKIPPED 0 SECS {secs:.3f} BACKEND Cpu GLYPH_BYTES 1", flush=True)
'''


@unittest.skipUnless(sys.platform.startswith("linux"), "scui probes read /proc")
class ScuiProbesTest(unittest.TestCase):
    def setUp(self):
        self.bin = Path(tempfile.mkdtemp()) / "listbench"
        self.bin.write_text(FAKE_LISTBENCH)
        self.bin.chmod(0o755)
        _, probes = systems.load("scui")
        self.probes = {p["id"]: p for p in probes}

    def run_probe(self, pid, **env):
        with mock.patch.dict(os.environ, {"DISPLAY": ":99"}):
            (r,) = systems.run_probes([self.probes[pid]], self.bin, env=env)
        return r

    def test_auto_stays_on_cpu_passes_when_nothing_asked_for_the_gpu(self):
        self.assertTrue(self.run_probe("auto-stays-on-cpu")["ok"])

    def test_auto_stays_on_cpu_fails_when_fast_frames_asked_for_the_gpu(self):
        # On a machine with no usable GPU (every machine the probes run on so
        # far) the GPU can't be made, so the run ends on the CPU even when
        # the governor asked for it with fast frames. Ending on the CPU is
        # not enough: the probe must see that no switch was tried.
        r = self.run_probe("auto-stays-on-cpu", TRIED_GPU="1")
        self.assertFalse(r["ok"], r)


if __name__ == "__main__":
    unittest.main()
