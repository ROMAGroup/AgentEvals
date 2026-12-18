import os
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

from harness import systems

# Stands in for scui's `listbench` in idle mode: one present, and as many
# drawn frames as FAKE_FRAMES says (a frame with no damage is drawn but not
# presented).
FAKE_LISTBENCH = '''#!/usr/bin/env python3
import os, time
print(f"FIRST_FRAME_EPOCH_MS {time.time() * 1000:.0f}", flush=True)
time.sleep(0.2)
frames = int(os.environ.get("FAKE_FRAMES") or 1)
print(f"FRAMES {frames} PRESENTS 1 SKIPPED {frames - 1} SECS 3.000 BACKEND Cpu GLYPH_BYTES 1",
      flush=True)
'''


@unittest.skipUnless(sys.platform.startswith("linux"), "scui probes read /proc")
class ScuiIdleProbeTest(unittest.TestCase):
    def setUp(self):
        self.bin = Path(tempfile.mkdtemp()) / "listbench"
        self.bin.write_text(FAKE_LISTBENCH)
        self.bin.chmod(0o755)
        _, probes = systems.load("scui")
        self.probe = next(p for p in probes if p["id"] == "idle-no-redraw")

    def run_probe(self, frames):
        with mock.patch.dict(os.environ, {"DISPLAY": ":99"}):
            (r,) = systems.run_probes([self.probe], self.bin, env={"FAKE_FRAMES": str(frames)})
        return r

    def test_one_frame_passes(self):
        self.assertTrue(self.run_probe(1)["ok"])

    def test_drawing_every_frame_while_idle_fails(self):
        # A scheduler that draws every refresh while nothing changes still
        # presents once (damage is empty, so nothing is presented), so
        # counting presents alone misses it. Seen with sched.rs changed to
        # draw whenever visible: 179 frames, 1 present in 3 s, probe passed.
        r = self.run_probe(179)
        self.assertFalse(r["ok"], r)


if __name__ == "__main__":
    unittest.main()
