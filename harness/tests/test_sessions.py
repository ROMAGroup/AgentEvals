"""Session analyzer, on made-up transcripts in both formats."""
import json
import tempfile
import unittest
from pathlib import Path

from harness import sessions

T0 = "2026-12-12T10:00:00Z"


def at(sec):
    import datetime as dt
    t = dt.datetime(2026, 12, 12, 10, 0, 0) + dt.timedelta(seconds=sec)
    return t.strftime("%Y-%m-%dT%H:%M:%S.000Z")


class Script:
    """Builds a local-format transcript: tool calls with results at given times."""
    def __init__(self):
        self.lines, self.n = [], 0

    def call(self, sec, dur, name, inp, error=False, out="ok", usage=None):
        self.n += 1
        tid = f"t{self.n}"
        self.lines.append({"type": "assistant", "timestamp": at(sec), "message": {
            "id": f"m{self.n}", "model": "claude-opus-5-5", "role": "assistant",
            "usage": usage or {"input_tokens": 10, "cache_read_input_tokens": 1000,
                               "cache_creation_input_tokens": 0, "output_tokens": 50},
            "content": [{"type": "tool_use", "id": tid, "name": name, "input": inp}]}})
        self.lines.append({"type": "user", "timestamp": at(sec + dur), "message": {
            "role": "user", "content": [{"type": "tool_result", "tool_use_id": tid,
                                         "is_error": error, "content": out}]}})
        return self

    def write(self, d, name="s.jsonl"):
        p = Path(d) / name
        p.write_text("\n".join(json.dumps(x) for x in self.lines) + "\n")
        return p


class TestSessions(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()

    def tearDown(self):
        self.tmp.cleanup()

    def stats(self, script):
        return sessions.analyze(sessions.load(script.write(self.tmp.name)))

    def test_phases_tokens_errors_retries(self):
        s = (Script()
             .call(0, 2, "Read", {"file_path": "/r/a.rs"})
             .call(5, 1, "Read", {"file_path": "/r/a.rs"})            # re-read, no edit between
             .call(8, 1, "Edit", {"file_path": "/r/a.rs"})
             .call(10, 1, "Read", {"file_path": "/r/a.rs"})           # after an edit: fine
             .call(12, 60, "Bash", {"command": "cargo test"}, out="Exit code 101")
             .call(80, 60, "Bash", {"command": "cargo test"}, out="Exit code 101")   # retry
             .call(150, 90, "Bash", {"command": "cargo build --release"})
             .call(250, 120, "Bash", {"command": "sleep 120"})
             .call(380, 3, "Bash", {"command": "git push -u origin x"}))
        st = self.stats(s)
        self.assertEqual((st["tool_calls"], st["errors"], st["retries"], st["rereads"]), (9, 2, 1, 1))
        self.assertEqual(st["phase_s"]["verify"], 120)
        self.assertEqual(st["phase_s"]["build"], 90)
        self.assertEqual(st["phase_s"]["wait"], 120)
        self.assertEqual(st["sleep_s"], 120)
        self.assertEqual(st["tokens"]["output_tokens"], 9 * 50)
        self.assertEqual(st["wall_s"], 383)
        self.assertEqual(st["slowest"][0][:3], (120.0, "Bash", "sleep 120"))
        text = sessions.report(st, 1)
        self.assertIn("time by phase", text)
        self.assertNotIn("Exit code", text, "never prints command output")

    def test_labels_never_show_arguments(self):
        # Labels are printed and kept in --json: the program and its
        # subcommand only, never a secret, path or URL from the arguments.
        for cmd, want in [("echo ghp_abc123secret | gh auth login --with-token", "echo"),
                          ("cat /home/someone/private/notes.md", "cat"),
                          ("curl https://internal.example.com/api", "curl"),
                          ("/home/someone/bin/deploy.sh --prod", "deploy.sh"),
                          ("git push -u origin x", "git push"),
                          ("cargo test -p a", "cargo test"),
                          ("sleep 120", "sleep 120")]:
            self.assertEqual(sessions.command_label(cmd), want, cmd)

    def test_a_long_build_is_work_not_waiting(self):
        # A 10-minute build has no events inside it; that gap is the build,
        # not a person, so it stays in active time and its share is <= 100%.
        s = (Script().call(0, 600, "Bash", {"command": "cargo build --release"})
             .call(660, 1, "Read", {"file_path": "a"}))
        st = self.stats(s)
        self.assertEqual(st["phase_s"]["build"], 600)
        self.assertEqual((st["idle_s"], st["active_s"]), (0, 661))
        self.assertTrue(all("1000%" not in c and "Builds: 9" in c
                            for c in sessions.causes(st) if c.startswith("Builds")), sessions.causes(st))

    def test_idle_gap_is_not_work(self):
        s = Script().call(0, 1, "Read", {"file_path": "a"}).call(4000, 1, "Read", {"file_path": "b"})
        st = self.stats(s)
        self.assertEqual(st["idle_s"], 3999)
        self.assertEqual(st["active_s"], 2)

    def test_long_wait_on_a_non_build_tool_is_a_person(self):
        st = self.stats(Script().call(0, 900, "Edit", {"file_path": "a"}))
        self.assertEqual(st["phase_s"]["edit"], 0)

    def test_streamed_usage_counted_once(self):
        s = Script().call(0, 1, "Read", {"file_path": "a"})
        dup = json.loads(json.dumps(s.lines[0]))
        s.lines.insert(1, dup)
        self.assertEqual(self.stats(s)["tokens"]["output_tokens"], 50)

    def test_causes(self):
        s = Script()
        t = 0
        for i in range(6):
            s.call(t, 300, "Bash", {"command": "sleep 300"})
            t += 301
        s.call(t, 5, "Bash", {"command": "ls"})
        cs = sessions.causes(self.stats(s))
        self.assertTrue(cs[0].startswith("Polling"))

    def test_remote_event_format(self):
        lines = [
            {"created_at": T0, "assistant": {"internal_anthropic_catchall": {
                "timestamp": at(0), "message": {"id": "m1", "model": "m", "usage": {"output_tokens": 7},
                                                "content": [{"type": "tool_use", "id": "a", "name": "Bash",
                                                             "input": {"command": "npm test"}}]}}}},
            {"created_at": T0, "user": {"internal_anthropic_catchall": {
                "timestamp": at(30), "message": {"content": [{"type": "tool_result", "tool_use_id": "a",
                                                              "content": "ok"}]}}}},
            {"created_at": T0, "system": {"x": 1}},
        ]
        p = Path(self.tmp.name) / "r.jsonl"
        p.write_text("\n".join(json.dumps(x) for x in lines) + "\nnot json\n")
        st = sessions.analyze(sessions.load(p))
        self.assertEqual((st["phase_s"]["verify"], st["tokens"]["output_tokens"]), (30, 7))

    def test_turn_results(self):
        ev = {"result": {"internal_anthropic_catchall": {
            "duration_ms": 1_753_271, "duration_api_ms": 1_027_612, "num_turns": 122,
            "total_cost_usd": 9.19, "usage": {"input_tokens": 203, "cache_creation_input_tokens": 279_566,
                                              "cache_read_input_tokens": 23_532_150, "output_tokens": 112_218,
                                              "output_tokens_details": {"thinking_tokens": 26_343}}}}}
        empty = {"result": {"internal_anthropic_catchall": {"duration_ms": 16, "num_turns": 0}}}
        p = Path(self.tmp.name) / "t.jsonl"
        p.write_text(json.dumps(ev) + "\n" + json.dumps(empty) + "\n")
        t = sessions.turn_summary(sessions.load_turns(p))
        self.assertEqual((t["turns"], t["model_share"], t["context_per_call"], t["cost_usd_list"]),
                         (1, 0.586, 195_179, 9.19))

    def test_cost_of_several_sessions_is_their_sum(self):
        # total_cost_usd is cumulative within one session, so the latest per
        # file counts; two sessions cost both, not the dearer one.
        def result(cost):
            return {"result": {"duration_ms": 60_000, "duration_api_ms": 30_000, "num_turns": 3,
                               "total_cost_usd": cost, "usage": {"output_tokens": 10}}}
        for name, costs in (("a.jsonl", (1.0, 4.0)), ("b.jsonl", (5.0,))):
            (Path(self.tmp.name) / name).write_text(
                "".join(json.dumps(result(c)) + "\n" for c in costs))

        class A:
            paths, json, top = [self.tmp.name], True, 5
        import io
        import contextlib
        buf = io.StringIO()
        with contextlib.redirect_stdout(buf):
            sessions.cmd_sessions(A)
        self.assertEqual(json.loads(buf.getvalue())["turns"]["cost_usd_list"], 9.0)

    def test_sidechain_skipped_and_merge(self):
        s = Script().call(0, 10, "Read", {"file_path": "a"})
        side = json.loads(json.dumps(s.lines[0]))
        side["isSidechain"] = True
        side["message"]["id"] = "side"
        s.lines.append(side)
        st = self.stats(s)
        self.assertEqual(st["tool_calls"], 1)
        total = sessions.merge([st, st])
        self.assertEqual((total["tool_calls"], total["phase_s"]["explore"]), (2, 20))

    def test_cli_on_folder(self):
        Script().call(0, 2, "Read", {"file_path": "a"}).write(self.tmp.name, "a.jsonl")
        Script().call(0, 3, "Read", {"file_path": "b"}).write(self.tmp.name, "b.jsonl")

        class A:
            paths, json, top = [self.tmp.name], True, 5
        import io
        import contextlib
        buf = io.StringIO()
        with contextlib.redirect_stdout(buf):
            self.assertEqual(sessions.cmd_sessions(A), 0)
        self.assertEqual(json.loads(buf.getvalue())["sessions"], 2)


if __name__ == "__main__":
    unittest.main()
