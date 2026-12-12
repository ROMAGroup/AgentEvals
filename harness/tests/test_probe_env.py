import argparse
import contextlib
import io
import os
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

from harness import systems

# Stands in for `sc`: notes which vault settings each call saw.
FAKE_SC = '''#!/usr/bin/env python3
import os, sys
from pathlib import Path
with open(os.environ["PROBE_ENV_LOG"], "a") as f:
    f.write(repr([os.environ.get(k) for k in ("SC_VAULT_DIR", "SC_VAULT_KEY_FILE", "SC_VAULT_KEY")]) + "\\n")
if sys.argv[1] == "clone":
    Path(sys.argv[3]).mkdir()
'''


@unittest.skipIf(sys.platform == "win32", "shebang binary")
class ProbeEnvTest(unittest.TestCase):
    def test_probes_never_see_the_users_vault(self):
        # A person who uses sc has SC_VAULT_DIR and a key set. Probes inherited
        # them, so private-never-plaintext ("no vault configured") wrote its
        # files into that person's real vault, and a stale setting failed
        # every probe.
        d = Path(tempfile.mkdtemp())
        b = d / "target" / "release" / "sc"
        b.parent.mkdir(parents=True)
        b.write_text(FAKE_SC)
        b.chmod(0o755)
        log = d / "env.log"
        user = {"SC_VAULT_DIR": str(d / "my-vault"), "SC_VAULT_KEY_FILE": str(d / "my.key"),
                "SC_VAULT_KEY": "x", "PROBE_ENV_LOG": str(log)}
        a = argparse.Namespace(action="run", system="sourcecontrol", checkout=str(d),
                               no_build=True, probe=["undo-redo"], run_by=None, json=False,
                               record=False)
        with mock.patch.dict(os.environ, user), contextlib.redirect_stdout(io.StringIO()):
            systems.cmd_system(a)
        calls = log.read_text().splitlines()
        self.assertTrue(calls)
        self.assertEqual(set(calls), {repr([None, None, None])})


if __name__ == "__main__":
    unittest.main()
