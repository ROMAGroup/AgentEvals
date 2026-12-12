import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

from harness import systems

# Stands in for an `sc` that works: every command succeeds.
FAKE_SC = '''#!/usr/bin/env python3
import sys
from pathlib import Path
if sys.argv[1] == "clone":
    Path(sys.argv[3]).mkdir()
'''

_write, _unlink = Path.write_text, Path.unlink


def folded(p):
    """Names in a working copy as a case-insensitive file system (macOS,
    Windows) stores them: Readme.txt and README.txt are one file."""
    return p.with_name(p.name.casefold()) if p.parent.name == "a" else p


@unittest.skipIf(sys.platform == "win32", "shebang binary")
class CaseFoldProbeTest(unittest.TestCase):
    def test_folding_file_system_is_not_a_failure_or_a_crash(self):
        b = Path(tempfile.mkdtemp()) / "sc"
        b.write_text(FAKE_SC)
        b.chmod(0o755)
        _, probes = systems.load("sourcecontrol")
        p = next(p for p in probes if p["id"] == "case-fold-collision")
        with mock.patch.object(Path, "write_text", lambda s, *a, **k: _write(folded(s), *a, **k)), \
                mock.patch.object(Path, "unlink", lambda s, *a, **k: _unlink(folded(s), *a, **k)):
            (r,) = systems.run_probes([p], b)
        self.assertTrue(r["ok"], r)
        self.assertIn("folds these names", " ".join(r["notes"]))


if __name__ == "__main__":
    unittest.main()
