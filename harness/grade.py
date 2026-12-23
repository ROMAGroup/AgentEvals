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


def _count(eval_, pattern, glob):
    return sum(len(re.findall(pattern, f.read_text(), re.M))
               for f in (eval_.dir / "tests").glob(glob))


def _install_tests(eval_, work):
    tests = work / "tests"
    if tests.exists():
        shutil.rmtree(tests)  # anything the agent wrote there is ignored
    shutil.copytree(eval_.dir / "tests", tests)
    return tests


def _run(cmd, work, timeout):
    """What `cmd` printed, as (stdout, stderr). The code it runs is the
    agent's, so whatever that does is a result and never ends the run: bytes
    that aren't text are marked, and at the time limit it is stopped and what
    it printed until then counts. Files, not pipes, because a process it left
    behind would hold a pipe open. Those are stopped too."""
    posix = os.name == "posix"
    with tempfile.TemporaryFile() as out, tempfile.TemporaryFile() as err:
        proc = subprocess.Popen(cmd, cwd=work, stdin=subprocess.DEVNULL, stdout=out, stderr=err,
                                start_new_session=posix)
        late = ""
        try:
            proc.wait(timeout)
        except subprocess.TimeoutExpired:
            late = f"\nstopped at the {timeout} s time limit"
        finally:
            with contextlib.suppress(ProcessLookupError, PermissionError):
                os.killpg(proc.pid, signal.SIGKILL) if posix else proc.kill()
            proc.wait()

        def text(f):
            f.seek(0)
            return f.read().decode("utf-8", "replace").replace("\r\n", "\n")
        return text(out), text(err) + late


def grade_rust(eval_, work, timeout=300):
    tests = _install_tests(eval_, work)
    hidden = sorted(p.stem for p in tests.glob("*.rs"))
    cmd = ["cargo", "test", "--offline", "--quiet"]
    for name in hidden:  # run only the hidden suites, never the agent's own tests
        cmd += ["--test", name]
    out = "".join(_run(cmd, work, timeout))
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
    _, out = _run([sys.executable, "-I", "-m", "unittest", "discover", "-s", "tests", "-t", "."], work, timeout)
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
