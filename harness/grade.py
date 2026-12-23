"""Language graders. Each copies hidden tests in, runs only those, and returns
(passed, total, log_tail). A build failure scores 0 of the expected count."""
import contextlib
import os
import re
import shutil
import signal
import subprocess
import sys
import threading
import time

PIPE_WAIT = 5  # seconds for the last output, once the graded code has ended
MAX_OUTPUT = 8_000_000  # bytes; code that prints more scores nothing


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
    """What `cmd` printed, as (stdout, stderr, why it can't be scored or None).
    The code it runs is the agent's, so whatever that does is a result
    and never ends the run. Pipes, not files, because it could empty a file
    again. Processes it left behind are stopped too, and one that made a
    session of its own can hold a pipe open for a few seconds only."""
    posix = os.name == "posix"
    proc = subprocess.Popen(cmd, cwd=work, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                            stderr=subprocess.PIPE, start_new_session=posix)

    def read(pipe, said):
        with pipe:
            while len(said) <= MAX_OUTPUT and (some := pipe.read1(65536)):
                said += some

    said = bytearray(), bytearray()
    readers = [threading.Thread(target=read, args=a, daemon=True)
               for a in zip((proc.stdout, proc.stderr), said)]
    for r in readers:
        r.start()
    void = None
    try:
        proc.wait(timeout)
    except subprocess.TimeoutExpired:
        void = f"stopped at the {timeout} s time limit"
    finally:
        with contextlib.suppress(ProcessLookupError, PermissionError):
            os.killpg(proc.pid, signal.SIGKILL) if posix else proc.kill()
        proc.wait()
    end = time.monotonic() + PIPE_WAIT
    for r in readers:
        r.join(max(0, end - time.monotonic()))
    if any(len(s) > MAX_OUTPUT for s in said):
        void = void or f"printed more than {MAX_OUTPUT} bytes"
    out, err = (bytes(s).decode("utf-8", "replace").replace("\r\n", "\n").replace("\r", "\n") for s in said)
    return out, err, void


def _void(expected, out, why):
    """The score of code that never ended or flooded its output: nothing. The
    real result is missing or cut off, and it can print a summary of its own."""
    return 0, expected, f"{out[-1900:]}\n{why}"


def grade_rust(eval_, work, timeout=300):
    tests = _install_tests(eval_, work)
    hidden = sorted(p.stem for p in tests.glob("*.rs"))
    # Its own build folder: in one shared through CARGO_TARGET_DIR, cargo takes
    # the last solution's build for this one and the start scores like it.
    cmd = ["cargo", "test", "--offline", "--quiet", "--target-dir", "target"]
    for name in hidden:  # run only the hidden suites, never the agent's own tests
        cmd += ["--test", name]
    out, err, void = _run(cmd, work, timeout)
    out += err
    if void:
        return _void(_count(eval_, r"^\s*#\[test\]", "*.rs"), out, void)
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
    _, out, void = _run([sys.executable, "-I", "-m", "unittest", "discover", "-s", "tests", "-t", "."], work, timeout)
    if void:
        return _void(_count(eval_, r"^\s+def test_", "test_*.py"), out, void)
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
