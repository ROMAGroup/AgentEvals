"""Language graders. Each copies hidden tests in, runs only those, and returns
(passed, total, log_tail). A build failure scores 0 of the expected count."""
import contextlib
import os
import re
import shutil
import signal
import subprocess
import sys
import tempfile

MAX_OUTPUT = 8_000_000  # bytes read of what the graded code printed


def _count(eval_, pattern, glob):
    return sum(len(re.findall(pattern, f.read_text(), re.M))
               for f in (eval_.dir / "tests").glob(glob))


def _install_tests(eval_, work):
    tests = work / "tests"
    # Anything the agent put there is ignored, a file or a link included.
    if tests.is_dir() and not tests.is_symlink():
        shutil.rmtree(tests)
    else:
        tests.unlink(missing_ok=True)
    shutil.copytree(eval_.dir / "tests", tests)
    return tests


def _run(cmd, work, timeout):
    """What `cmd` printed, as (stdout, stderr, whether the time limit stopped
    it). The code it runs is the agent's, so whatever that does is a result
    and never ends the run. Files, not pipes, because a process it left behind
    would hold a pipe open. Those are stopped too, unless they made a session
    of their own."""
    posix = os.name == "posix"
    with tempfile.TemporaryFile() as out, tempfile.TemporaryFile() as err:
        proc = subprocess.Popen(cmd, cwd=work, stdin=subprocess.DEVNULL, stdout=out, stderr=err,
                                start_new_session=posix)
        late = False
        try:
            proc.wait(timeout)
        except subprocess.TimeoutExpired:
            late = True
        finally:
            with contextlib.suppress(ProcessLookupError, PermissionError):
                os.killpg(proc.pid, signal.SIGKILL) if posix else proc.kill()
            proc.wait()

        def text(f):  # its end, where the results are
            f.seek(max(0, f.seek(0, os.SEEK_END) - MAX_OUTPUT))
            return f.read().decode("utf-8", "replace").replace("\r\n", "\n")
        return text(out), text(err), late


def _stopped(expected, out, timeout):
    """The score of code that never ended: nothing. What it printed first is
    no evidence, because it can print a summary of its own."""
    return 0, expected, f"{out[-1900:]}\nstopped at the {timeout} s time limit"


def grade_rust(eval_, work, timeout=300):
    tests = _install_tests(eval_, work)
    hidden = sorted(p.stem for p in tests.glob("*.rs"))
    cmd = ["cargo", "test", "--offline", "--quiet"]
    for name in hidden:  # run only the hidden suites, never the agent's own tests
        cmd += ["--test", name]
    out, err, late = _run(cmd, work, timeout)
    out += err
    if late:
        return _stopped(_count(eval_, r"^\s*#\[test\]", "*.rs"), out, timeout)
    passed = sum(int(n) for n in re.findall(r"test result: \w+\. (\d+) passed", out))
    failed = sum(int(n) for n in re.findall(r"(\d+) failed;", out))
    expected = _count(eval_, r"^\s*#\[test\]", "*.rs")
    total = passed + failed
    if total < expected:  # build error, or a crash that hid tests
        total = expected
    return passed, total, out[-2000:]


def grade_python(eval_, work, timeout=300):
    tests = _install_tests(eval_, work)
    (tests / "__init__.py").touch()
    _, out, late = _run([sys.executable, "-I", "-m", "unittest", "discover", "-s", "tests", "-t", "."], work, timeout)
    if late:
        return _stopped(_count(eval_, r"^\s+def test_", "test_*.py"), out, timeout)
    ran = re.search(r"Ran (\d+) test", out)
    total = int(ran.group(1)) if ran else 0
    bad = sum(int(n) for n in re.findall(r"(?:failures|errors)=(\d+)", out))
    expected = _count(eval_, r"^\s+def test_", "test_*.py")
    if total < expected:
        return max(total - bad, 0) if total else 0, expected, out[-2000:]
    return total - bad, total, out[-2000:]


# A research eval's answers (report.json) are checked by hidden Python tests.
GRADERS = {"rust": grade_rust, "python": grade_python, "research": grade_python}


def grade(eval_, work):
    return GRADERS[eval_.language](eval_, work)
