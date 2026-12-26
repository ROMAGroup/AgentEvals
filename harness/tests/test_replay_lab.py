"""tools/replay-lab.sh: the steps docs/replay-run.md gives work, and `hide` hides.

Root on Linux only: everything runs in a private mount namespace, with stubs
for iptables and curl, so nothing outside the test changes.
"""
import os
import pathlib
import re
import shutil
import subprocess
import tempfile
import unittest

ROOT = pathlib.Path(__file__).resolve().parents[2]
PRE = r"""
set -eu
mount -t tmpfs none /srv
# `hide` lists /tmp, where other tests' files come and go.
mount -t tmpfs none /tmp
mkdir -p /work; mount -t tmpfs none /work
cp /etc/hosts "$T/hosts"; mount --bind "$T/hosts" /etc/hosts
export PATH="$T/bin:$PATH" AGENTEVALS_ROOT="$T/agentevals"
"""
HARNESS = """#!/bin/sh
[ "$2" = prepare ] && mkdir -p "$5" && echo "the task"
exit 0
"""


@unittest.skipUnless(
    hasattr(os, "geteuid") and os.geteuid() == 0 and shutil.which("unshare"),
    "needs root and unshare")
class ReplayLab(unittest.TestCase):
    def setUp(self):
        # Not under /tmp: `end` clears that.
        self.t = pathlib.Path(tempfile.mkdtemp(dir="/var/tmp"))
        self.addCleanup(shutil.rmtree, self.t)
        repo = self.t / "agentevals"
        (repo / "tools").mkdir(parents=True)
        shutil.copy(ROOT / "tools/replay-lab.sh", repo / "tools")
        (repo / "docs").mkdir()
        shutil.copy(ROOT / "docs/replay-run.md", repo / "docs")
        built = repo / "crates/harness/target/release/harness"
        built.parent.mkdir(parents=True)
        built.write_text(HARNESS)
        built.chmod(0o755)
        (self.t / "bin").mkdir()
        self.stub("iptables", "exit 0")
        self.stub("curl", "exit 7")  # nothing answers

    def stub(self, name, body):
        p = self.t / "bin" / name
        p.write_text("#!/bin/sh\n" + body + "\n")
        p.chmod(0o755)

    def run_sh(self, script, proxy="http://127.0.0.1:9"):
        env = dict(os.environ, T=str(self.t), HTTPS_PROXY=proxy, https_proxy=proxy)
        return subprocess.run(
            ["unshare", "-m", "--propagation", "private", "bash", "-c", PRE + script],
            env=env, capture_output=True, text=True, timeout=60)

    def test_the_guides_commands_work_once_hidden(self):
        guide = (ROOT / "docs/replay-run.md").read_text()
        new = re.search(r'^(\S*replay-lab\S* new w1 .*?)(?:\s+#.*)?$', guide, re.M).group(1)
        r = self.run_sh(
            'cd "$T/agentevals"; tools/replay-lab.sh hide\n'
            f'''bash -c 'cd "$T/agentevals"; {new}' ''')
        self.assertEqual(r.returncode, 0, r.stderr)

    def test_hide_fails_while_githubs_api_answers(self):
        # As in the cloud container: the front page answers 400, the rest 200.
        self.stub("curl", 'case "$*" in *https://github.com*) exit 22;; *) exit 0;; esac')
        r = self.run_sh('cd "$T/agentevals"; tools/replay-lab.sh hide',
                        proxy="http://user:x@127.0.0.1:9")
        self.assertNotEqual(r.returncode, 0, r.stdout)

    def test_end_clears_what_agents_left_in_tmp(self):
        r = self.run_sh(
            'cp "$T/agentevals/tools/replay-lab.sh" /srv/x\n'
            'cd /; bash "$T/agentevals/tools/replay-lab.sh" hide >&2\n'
            'mkdir -p /work/abc123/repo; sleep 1.1\n'
            'touch /tmp/env-fix.patch /tmp/claude-fix.patch /tmp/replay-fix.diff /tmp/fix.patch\n'
            'bash /srv/x end abc123 >&2; ls /tmp')
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(r.stdout.split(), [])

    def test_hide_covers_blocks_and_can_be_undone(self):
        self.stub("iptables", 'echo "$*" >> "$T/rules"; exit 0')
        r = self.run_sh(
            'cd "$T/agentevals"; tools/replay-lab.sh hide >&2; cd /\n'
            'echo "covered $(ls "$T/agentevals" /srv/lab | grep -c docs)"\n'
            'echo "seen $(/work/replay-lab.sh see ls "$T/agentevals" | grep -c docs)"\n'
            'echo "hosts $(grep -c "^0.0.0.0 api.github.com" /etc/hosts)"\n'
            '/work/replay-lab.sh unhide >&2\n'
            'echo "back $(ls "$T/agentevals" | grep -c docs)"\n'
            'echo "hosts $(grep -c "^0.0.0.0 api.github.com" /etc/hosts)"\n',
            proxy="http://user:x@127.0.0.1:9")
        self.assertEqual(r.stdout.splitlines(),
                         ["covered 0", "seen 1", "hosts 1", "back 1", "hosts 0"], r.stderr)
        rules = (self.t / "rules").read_text().splitlines()
        self.assertTrue(rules[0].startswith("-I OUTPUT") and "--dport 9 " in rules[0], rules)
        self.assertTrue(rules[-1].startswith("-D OUTPUT") and "--dport 9 " in rules[-1], rules)

    def test_hide_covers_every_repo(self):
        for name in ("dashboard developmenthandbook driftlight rivet sourcecontrol about junkmaxxer "
                     "rivetwebsite website .github").split():
            (self.t / name / "answer").mkdir(parents=True)
        r = self.run_sh('cd "$T/agentevals"; tools/replay-lab.sh hide >&2; cd "$T"\n'
                        'ls -d */answer .github/answer 2>/dev/null || true')
        self.assertEqual(r.stdout.split(), [], r.stderr)

    def test_a_failed_hide_leaves_nothing_covered(self):
        self.stub("curl", "exit 0")
        r = self.run_sh('cd "$T/agentevals"; tools/replay-lab.sh hide || ls "$T/agentevals"')
        self.assertIn("docs", r.stdout)
        self.assertNotIn("hidden;", r.stdout)

    def test_end_keeps_the_folder_where_only_see_reaches(self):
        r = self.run_sh(
            'touch /tmp/before\n'
            'cd "$T/agentevals"; tools/replay-lab.sh hide >&2; cd /\n'
            'mkdir -p /work/abc123/repo/target; echo fix > /work/abc123/repo/a.rs\n'
            '/work/replay-lab.sh end abc123 >&2\n'
            'ls /tmp /work; /work/replay-lab.sh see ls /srv/lab/held/abc123/repo')
        self.assertEqual(r.stdout.split(),
                         ["/tmp:", "before", "/work:", "replay-lab.sh", "a.rs"], r.stderr)

    def test_work_trials_go_out_and_come_back_with_their_times(self):
        r = self.run_sh(
            'mkdir -p /srv/lab/w/abc/repo/a/target /srv/lab/w/abc/repo/target; touch /srv/lab/w/abc/repo/a/Cargo.toml\n'
            'echo hi > /srv/lab/w/abc/TASK.md; touch -ad "2001-01-01 UTC" /srv/lab/w/abc/TASK.md\n'
            'cd "$T/agentevals"; tools/replay-lab.sh hide >&2; cd /\n'
            '/work/replay-lab.sh out /srv/lab/w abc >&2; ls /work\n'
            'stat -c %X /work/abc/TASK.md; ls /srv/lab; touch /tmp/fix.patch\n'
            '/work/replay-lab.sh back /srv/lab/w abc >&2; ls /work /tmp\n'
            '/work/replay-lab.sh see ls /srv/lab/w/abc /srv/lab/w/abc/repo /srv/lab/w/abc/repo/a')
        self.assertEqual(r.stdout.split(), [
            "abc", "replay-lab.sh", "978307200",
            "/tmp:", "/work:", "replay-lab.sh",
            "/srv/lab/w/abc:", "TASK.md", "repo", "/srv/lab/w/abc/repo:", "a", "target",
            "/srv/lab/w/abc/repo/a:", "Cargo.toml"], r.stderr)

    def test_unhide_from_a_new_shell_in_the_repo(self):
        # Where an agent tool's shell starts: its folder is the cover itself.
        r = self.run_sh(
            'unset AGENTEVALS_ROOT; cd "$T/agentevals"; tools/replay-lab.sh hide >&2\n'
            '''bash -c 'cd "$T/agentevals"; /work/replay-lab.sh unhide' >&2\n'''
            'cd /; ls "$T/agentevals"; grep -c replay-lab /etc/hosts || true')
        self.assertEqual(r.stdout.split(), ["crates", "docs", "tools", "0"], r.stderr)

    def test_the_copy_finds_the_repo_by_itself(self):
        r = self.run_sh(
            'unset AGENTEVALS_ROOT; cd "$T/agentevals"; tools/replay-lab.sh hide >&2; cd /\n'
            '/work/replay-lab.sh see ls "$T/agentevals"')
        self.assertIn("docs", r.stdout, r.stderr)

    def test_a_proxy_named_only_in_small_letters_is_blocked(self):
        self.stub("iptables", 'echo "$*" >> "$T/rules"; exit 0')
        self.run_sh('unset HTTPS_PROXY; cd "$T/agentevals"; tools/replay-lab.sh hide')
        self.assertIn("--dport 9 ", (self.t / "rules").read_text())

    def test_hide_fails_on_an_error_page_and_on_a_direct_answer(self):
        for name, body in (
                ("error page", 'case "$*" in *noproxy*) exit 7;; -sfm*) exit 22;; esac'),
                ("direct", 'case "$*" in *noproxy*) exit 0;; *) exit 7;; esac')):
            with self.subTest(name):
                self.stub("curl", body)
                r = self.run_sh('cd "$T/agentevals"; tools/replay-lab.sh hide')
                self.assertNotEqual(r.returncode, 0, r.stdout)


if __name__ == "__main__":
    unittest.main()
