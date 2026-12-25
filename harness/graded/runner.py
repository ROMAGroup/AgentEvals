"""Runs unittest files and says how each test did (see grade.py and run.rs).

Used as `python -I -B -c <this> DIR TOP FILES`, with a secret on stdin.
Results go out through a copy of stdout taken before any code under test
loads, one line per result, each marked with the secret. A test whose result
nobody reported has none, so losing a failure can't turn it into a pass.
"""
import os
import sys
import unittest


def main(write=os.write, end=os._exit):
    secret, out = sys.stdin.readline().strip(), os.dup(1)
    where, top, file = sys.argv[1:]
    os.dup2(2, 1)

    def say(kind, test="", why=""):
        # Only built-in methods: code under test can change a library's.
        words = [w.encode("utf-8", "replace").hex() for w in (kind, test, why)]
        data = (secret + " ".join(words) + "\n").encode()
        while data:
            data = data[write(out, data):]

    def last(err):
        kind, value = err[0], err[1]
        return f"{kind.__name__}: {value}"[-2000:]

    class Result(unittest.TestResult):
        def startTest(self, test):
            super().startTest(test)
            say("start", test.id())

        def addSuccess(self, test):
            say("ok", test.id())

        def addSkip(self, test, reason):
            say("skip", test.id())

        def addFailure(self, test, err):
            say("fail", test.id(), last(err))

        def addError(self, test, err):
            say("error", test.id(), last(err))

        def addExpectedFailure(self, test, err):
            say("ok", test.id())

        def addUnexpectedSuccess(self, test):
            say("fail", test.id())

        def addSubTest(self, test, subtest, err):
            if err is not None:
                failed = issubclass(err[0], test.failureException)
                say("fail" if failed else "error", test.id(), last(err))

    result = Result()
    loader = unittest.TestLoader()
    suite = loader.discover(where, pattern=file, top_level_dir=top)
    for problem in loader.errors:
        say("load", "", problem[-4000:])
    if not loader.errors:
        suite.run(result)
    say("done")
    end(0)


main()
