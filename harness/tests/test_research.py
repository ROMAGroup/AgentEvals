"""Research evals: the grader, the source checker and the runners' web flags,
tested offline with planted bad answers and a fake web."""
import contextlib
import io
import json
import os
import shutil
import socket
import sys
import tempfile
import threading
import time
import unittest
import urllib.error
import urllib.request
from pathlib import Path
from unittest import mock

from harness import __main__ as cli, evalpkg, sources
from harness.grade import grade
from harness.runners import RUNNERS, run_agent, usage_of


def graded(eval_id, edit):
    """Score the reference report after `edit(answers)` changes it."""
    ev = evalpkg.load(eval_id)
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        shutil.copytree(ev.dir / "start", work, dirs_exist_ok=True)
        report = json.loads((ev.dir / "reference" / "report.json").read_text())
        edit(report["answers"])
        (work / "report.json").write_text(json.dumps(report))
        passed, total, _ = grade(ev, work)
        return passed, total


class TestResearchGrading(unittest.TestCase):
    def test_outdated_and_misreported_answers_fail(self):
        def old(a):
            a["google_play_fee_first_1m_pct"]["value"] = 15   # the pre-June-2026 tier
            a["unreal_standard_royalty_pct"]["value"] = 3.5   # one program's rate
            a["steam_lower_rate_applies_to"]["value"] = "all_revenue"
        self.assertEqual(graded("research/platform-terms", old), (7, 10))

    def test_an_answer_without_a_source_scores_nothing(self):
        def uncited(a):
            a["epic_threshold_resets_on"]["source"] = None
            a["google_play_new_fees_start"]["quote"] = "yes"
        self.assertEqual(graded("research/platform-terms", uncited), (8, 10))

    def test_numbers_may_be_written_as_text(self):
        def text(a):
            a["unreal_seat_free_below_usd"]["value"] = "$10 million"
            a["google_play_billing_fee_us_pct"]["value"] = "5%"
            a["unity_pro_required_above_usd"]["value"] = "200,000"
        self.assertEqual(graded("research/platform-terms", text), (10, 10))

    def test_wrong_period_and_guessed_figures_fail(self):
        def wrong(a):
            a["alinea_steam_2025_full_year_usd_billion"]["value"] = 16.2  # year to date
            a["steam_deck_units_valve_reported"]["value"] = 3.0          # an estimate
            a["newzoo_2024_mobile_share_pct"]["value"] = 53.4            # mid-2024 forecast
        self.assertEqual(graded("research/market-sizing", wrong), (3, 6))

    def test_invented_citations_score_nothing(self):
        # Review finding: any http string and any 15 characters used to pass.
        def fake(a):
            for qid in ("newzoo_2024_mobile_share_pct", "steam_2024_release_growth_pct"):
                a[qid]["source"] = "http://x"
            a["alinea_steam_jan_sep_2026_usd_billion"]["source"] = "http://127.0.0.1/a"
            a["alinea_steam_2025_full_year_usd_billion"]["quote"] = "aaaaaaaaaaaaaaaaaaaa"
        self.assertEqual(graded("research/market-sizing", fake), (2, 6))

    def test_malformed_numbers_are_refused_and_units_are_read(self):
        def nums(a):
            a["steam_2024_release_growth_pct"]["value"] = "3,1.5"       # stray comma
            a["alinea_steam_2025_full_year_usd_billion"]["value"] = "$19.9 billion"
            a["alinea_steam_jan_sep_2026_usd_billion"]["value"] = "USD 16.5bn"
            a["newzoo_2024_mobile_share_pct"]["value"] = "54.9 percent"
        self.assertEqual(graded("research/market-sizing", nums), (5, 6))

    def test_missing_or_broken_report_scores_zero(self):
        ev = evalpkg.load("research/market-sizing")
        with tempfile.TemporaryDirectory() as tmp:
            (Path(tmp) / "report.json").write_text("{not json")
            self.assertEqual(grade(ev, Path(tmp))[0], 0)


PAGE = "<html><body><p>Godot Engine is free and open source software released " \
       "under the permissive <b>MIT</b>&nbsp;license.</p><p>charging 5% over US$<span>1" \
       "</span> million</p><script>var x='MIT license';</script></body></html>"


class TestSources(unittest.TestCase):
    def work(self, answers):
        d = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, d)
        (d / "report.json").write_text(json.dumps({"answers": answers}))
        return d

    def test_quotes_match_through_markup_quotes_and_case(self):
        self.assertTrue(sources.page_contains(PAGE, "released under the permissive MIT license."))
        self.assertTrue(sources.page_contains(PAGE, "charging 5% over US$1 million"))
        self.assertTrue(sources.page_contains("we said it\u2019s \u201cfine\u201d for now",
                                              "WE SAID IT'S \"FINE\" FOR NOW"))
        self.assertFalse(sources.page_contains(PAGE, "released under the GPL license"))
        page = "<p>The company isn't saying, except that it's \"multiple millions.\"</p>"
        self.assertTrue(sources.page_contains(
            page, "The company isn't saying, except that it's 'multiple millions.'"),
            "quote marks traded for others still match")
        # Only the kind of quote mark is forgiven, not whether one is there:
        # an apostrophe changes the words ("we're" is not "were").
        self.assertFalse(sources.page_contains(
            "<p>Last year we were not profitable in any quarter.</p>",
            "we're not profitable in any quarter"), "an added apostrophe is a different quote")
        self.assertFalse(sources.page_contains(
            "<p>The studio said its engine is not for sale.</p>",
            "the studio said it's engine is not for sale"), "its is not it's")
        self.assertFalse(sources.page_contains(PAGE, "var x"), "script text is not page text")
        self.assertFalse(sources.page_contains(PAGE, "  "))

    def test_check_counts_verified_missing_and_unreachable(self):
        pages = {"https://a.example/": (PAGE, None), "https://b.example/": (None, "403")}
        fetched = []

        def fetcher(url):
            fetched.append(url)
            return pages[url]
        work = self.work({
            "good": {"value": "MIT", "source": "https://a.example/",
                     "quote": "released under the permissive MIT license"},
            "made_up": {"value": 1, "source": "https://a.example/",
                        "quote": "Godot is released under the GPL"},
            "blocked": {"value": 2, "source": "https://b.example/",
                        "quote": "a quote on a page that blocks us"},
            "short": {"value": 3, "source": "https://a.example/", "quote": "MIT"},
            "none": {"value": None, "source": None, "quote": None},
        })
        r = sources.check(work, fetcher=fetcher)
        self.assertEqual((r["cited"], r["verified"], r["unreachable"], r["not_found"]),
                         (3, 1, 1, ["made_up"]))
        self.assertEqual(sorted(fetched), ["https://a.example/", "https://b.example/"],
                         "each page fetched once")
        self.assertEqual(sources.flags(r), [("warn", "quote not found on its cited page: made_up")])
        kept = {c["id"]: c["found"] for c in r["citations"]}
        self.assertEqual(kept, {"good": True, "made_up": False, "blocked": None},
                         "every citation is kept with its verdict, so a miss can be judged later")

    def test_only_web_urls_are_fetched(self):
        self.assertEqual(sources.fetch("file:///etc/passwd"), (None, "not an http(s) URL"))
        self.assertEqual(sources.check(self.work({})), {
            "cited": 0, "verified": 0, "unreachable": 0, "not_found": [], "errors": {},
            "citations": []})

    def test_unreadable_report_has_no_citations(self):
        d = self.work({})
        (d / "report.json").write_text("[]")
        self.assertEqual(sources.citations(d), [])


class TestUsage(unittest.TestCase):
    # The shape Claude Code's `--output-format json` prints (trimmed).
    CLAUDE = json.dumps({
        "type": "result", "result": "Filled report.json with ten cited answers.",
        "duration_ms": 78600, "num_turns": 14, "total_cost_usd": 0.91,
        "usage": {"input_tokens": 120, "output_tokens": 3400,
                  "server_tool_use": {"web_search_requests": 9, "web_fetch_requests": 6}},
        "timing": {"x": 1}})

    def test_reads_cost_turns_and_web_use(self):
        u = usage_of(self.CLAUDE)
        self.assertEqual((u["cost_usd"], u["turns"], u["duration_s"]), (0.91, 14, 78.6))
        self.assertNotIn("web_searches", u, "server_tool_use misses client-side tools")
        self.assertIn("ten cited answers", u["result_tail"])

    def test_anything_else_is_none(self):
        for out in ["", "not json", "[1, 2]", "{}", '{"usage": "x"}']:
            self.assertIsNone(usage_of(out), out)


class TestSourceHardening(unittest.TestCase):
    """Findings from the review of #18, each pinned."""

    def work(self, report):
        d = Path(tempfile.mkdtemp())
        self.addCleanup(shutil.rmtree, d)
        (d / "report.json").write_text(json.dumps(report))
        return d

    def test_short_or_spaced_out_quotes_do_not_match_by_accident(self):
        self.assertFalse(sources.page_contains("<p>We think the games are fun</p>",
                                               "t h e g a m e s"))
        self.assertFalse(sources.page_contains("total revenue 2024 was unknown",
                                               "revenue    2024"))
        self.assertTrue(sources.page_contains("total revenue in 2024 was unknown",
                                              "total revenue in 2024"))

    def test_a_malformed_report_has_no_citations_and_does_not_crash(self):
        for bad in ({"answers": ["x"]}, {"answers": "x"}, [], 3):
            self.assertEqual(sources.citations(self.work(bad)), [], bad)
            self.assertEqual(sources.check(self.work(bad))["cited"], 0)

    def test_private_and_loopback_addresses_are_not_fetched(self):
        for url in ("http://127.0.0.1/x", "http://169.254.169.254/latest/meta-data",
                    "http://localhost:8000/", "http://10.0.0.5/", "http://[::1]/"):
            self.assertEqual(sources.fetch(url), (None, "not a public address"), url)

    def test_a_malformed_url_is_not_fetched_and_does_not_crash(self):
        # urlsplit raises ValueError on these; the agent writes the URL, and
        # an exception here lost every finished trial of the run.
        for url in ("http://[abc/x", "https://[::1/", "http://[fe80::1%25en0/"):
            text, err = sources.fetch(url)
            self.assertIsNone(text, url)
            self.assertEqual(err, "not a public address", url)
        report = {"answers": {"q": {"source": "http://[abc/x", "quote": "a quote of four words"}}}
        self.assertEqual(sources.check(self.work(report))["unreachable"], 1)

    def test_fetch_never_raises(self):
        # An unknown charset used to raise LookupError and lose the whole run.
        import http.server

        class Bogus(http.server.BaseHTTPRequestHandler):
            def do_GET(self):
                self.send_response(200)
                self.send_header("Content-Type", "text/html; charset=bogus-xyz")
                self.end_headers()
                self.wfile.write(b"<p>hello there world again</p>")

            def log_message(self, *a):
                pass
        srv = http.server.HTTPServer(("127.0.0.1", 0), Bogus)
        threading.Thread(target=srv.serve_forever, daemon=True).start()
        self.addCleanup(srv.shutdown)
        url = f"http://127.0.0.1:{srv.server_port}/"
        # Loopback is refused before any request; patch the check to reach
        # the server and exercise the decode path.
        with mock.patch.object(sources, "_is_public", lambda ip: True), self.no_proxy():
            text, err = sources.fetch(url)
        self.assertIsNone(err)
        self.assertIn("hello there", text)

    def no_proxy(self):
        return mock.patch.dict("os.environ", {k: "" for k in (
            "http_proxy", "https_proxy", "all_proxy", "HTTP_PROXY", "HTTPS_PROXY", "ALL_PROXY")})

    def names(self, *answers):
        """Each lookup of a name gives the next answer; addresses give themselves."""
        real, left = socket.getaddrinfo, list(answers)

        def look_up(host, port, *args, **kwargs):
            if host == "site.example":
                host = left.pop(0)
            return real(host, port, *args, **kwargs)
        return mock.patch.object(socket, "getaddrinfo", look_up)

    def test_the_address_connected_to_is_the_one_checked(self):
        inside = socket.create_server(("127.0.0.1", 0))
        self.addCleanup(inside.close)
        inside.setblocking(False)
        for scheme in ("http", "https"):
            url = f"{scheme}://site.example:{inside.getsockname()[1]}/"
            with self.names("8.8.8.8", "127.0.0.1", "127.0.0.1"), self.no_proxy():
                self.assertEqual(sources.fetch(url, timeout=2), (None, "not a public address"), scheme)
            with self.assertRaises(BlockingIOError):
                inside.accept()

    def test_one_private_address_among_public_ones_refuses_the_name(self):
        both = [(socket.AF_INET, socket.SOCK_STREAM, 6, "", (ip, 0)) for ip in ("8.8.8.8", "10.0.0.5")]
        for found in (both, both[::-1]):
            with mock.patch.object(socket, "getaddrinfo", return_value=found):
                self.assertEqual(sources.fetch("http://site.example/"), (None, "not a public address"))

    def test_a_connection_goes_to_the_address_not_the_name(self):
        for scheme in ("http", "https"):
            with self.names("8.8.8.8", "8.8.4.4"), self.no_proxy(), \
                    mock.patch.object(socket, "create_connection", side_effect=OSError("down")) as to:
                self.assertEqual(sources.fetch(f"{scheme}://site.example:81/"), (None, "down"))
            self.assertEqual([c.args[0] for c in to.call_args_list], [("8.8.4.4", 81)])

    def test_a_proxy_on_this_machine_still_works(self):
        for scheme in ("http", "https"):
            env = {f"{scheme}_proxy": "http://127.0.0.1:9", "no_proxy": "", "NO_PROXY": ""}
            with self.names("8.8.8.8"), self.no_proxy(), mock.patch.dict("os.environ", env), \
                    mock.patch.object(socket, "create_connection", side_effect=OSError("down")) as to:
                self.assertEqual(sources.fetch(f"{scheme}://site.example/"), (None, "down"))
            self.assertEqual([c.args[0] for c in to.call_args_list], [("127.0.0.1", 9)])

    def test_an_https_proxy_carries_http_pages(self):
        env = {"http_proxy": "https://127.0.0.1:9", "no_proxy": "", "NO_PROXY": ""}
        with self.names("8.8.8.8"), self.no_proxy(), mock.patch.dict("os.environ", env), \
                mock.patch.object(socket, "create_connection", side_effect=OSError("down")) as to:
            self.assertEqual(sources.fetch("http://site.example/"), (None, "down"))
        self.assertEqual([c.args[0] for c in to.call_args_list], [("127.0.0.1", 9)])

    def test_a_dead_address_falls_back_to_the_next(self):
        both = [(socket.AF_INET, socket.SOCK_STREAM, 6, "", (ip, 0)) for ip in ("8.8.8.8", "8.8.4.4")]
        with mock.patch.object(socket, "getaddrinfo", return_value=both), self.no_proxy(), \
                mock.patch.object(socket, "create_connection", side_effect=OSError("down")) as to:
            self.assertEqual(sources.fetch("http://site.example/"), (None, "down"))
        self.assertEqual([c.args[0][0] for c in to.call_args_list], ["8.8.8.8", "8.8.4.4"])

    def test_a_redirect_is_checked_too(self):
        # Behind a proxy this check is the only one.
        req = urllib.request.Request("http://8.8.8.8/")
        go = lambda to: sources._PublicOnly().redirect_request(req, None, 302, "", {}, to)
        self.assertEqual(go("https://8.8.4.4/x").full_url, "https://8.8.4.4/x")
        for to in ("http://127.0.0.1/", "http://169.254.169.254/", "ftp://8.8.8.8/", "file:///etc/hostname"):
            with self.assertRaises(urllib.error.URLError, msg=to):
                go(to)

    def test_which_addresses_are_public(self):
        for ip in ("8.8.8.8", "2606:4700::1111", "::ffff:8.8.8.8", "64:ff9b::808:808"):
            self.assertTrue(sources._is_public(ip), ip)
        for ip in ("10.0.0.5", "224.0.0.1", "::1", "::ffff:10.0.0.5", "64:ff9b::a9fe:a9fe", "64:ff9b::7f00:1",
                   "::127.0.0.1", "fec0::1", "fe80::1%eth0", "ff0e::1", "2002:7f00:1::1", "64:ff9b:1::a00:5"):
            self.assertFalse(sources._is_public(ip), ip)

    def slow_site(self, start, then):
        """A site that sends `start`, then `then` again and again, slowly."""
        site = socket.create_server(("127.0.0.1", 0))
        self.addCleanup(site.close)

        def serve():
            conn, _ = site.accept()
            with conn:
                try:
                    conn.sendall(start)
                    while True:
                        conn.sendall(then)
                        time.sleep(0.05)
                except OSError:
                    pass
        threading.Thread(target=serve, daemon=True).start()
        return f"http://127.0.0.1:{site.getsockname()[1]}/"

    def test_a_slow_page_is_given_up_at_the_time_limit(self):
        for start, then in ((b"HTTP/1.1 200 OK\r\n\r\n", b"x"),
                            (b"HTTP/1.1 200 OK\r\nContent-Length: 999999\r\n\r\n", b"x"),
                            (b"HTTP/1.1 200 OK\r\nX-Slow: ", b"x"), (b"HTTP/1.1", b" ")):
            with mock.patch.object(sources, "_is_public", lambda ip: True), self.no_proxy():
                began = time.monotonic()
                self.assertEqual(sources.fetch(self.slow_site(start, then), timeout=0.5), (None, "timed out"), start)
            self.assertLess(time.monotonic() - began, 5)

    def test_a_finished_fetch_leaves_no_timer_and_no_socket(self):
        a, b = socket.socketpair()
        b.settimeout(5)
        with b:
            with sources._TimeLimit(60) as limit:
                limit.watch(a).close()
            self.assertTrue(limit._timer.finished.is_set())
            self.assertEqual(b.recv(1), b"", "the other side sees it closed")

    def test_silent_addresses_share_the_time_limit(self):
        many = [(socket.AF_INET, socket.SOCK_STREAM, 6, "", (f"8.8.{i}.8", 0)) for i in range(12)]

        def silent(address, timeout, source):
            time.sleep(timeout)
            raise TimeoutError("timed out")
        began = time.monotonic()
        with mock.patch.object(socket, "getaddrinfo", return_value=many), self.no_proxy(), \
                mock.patch.object(socket, "create_connection", silent):
            self.assertEqual(sources.fetch("http://site.example/", timeout=0.3), (None, "timed out"))
        self.assertLess(time.monotonic() - began, 2)

    def test_every_connection_is_under_the_time_limit(self):
        for scheme in ("http", "https"):
            for proxy in ("", "http://127.0.0.1:9"):
                env = {f"{scheme}_proxy": proxy, "no_proxy": "", "NO_PROXY": ""}
                with self.names("8.8.8.8", "8.8.8.8"), self.no_proxy(), mock.patch.dict("os.environ", env), \
                        mock.patch.object(socket, "create_connection") as to, \
                        mock.patch.object(sources._TimeLimit, "watch", side_effect=OSError("watched")):
                    self.assertEqual(sources.fetch(f"{scheme}://site.example/", timeout=7), (None, "watched"))
                self.assertLessEqual(to.call_args.args[1], 7)

    def test_a_connection_made_after_the_time_limit_is_closed(self):
        with sources._TimeLimit(60) as limit:
            limit._end()
            a, b = socket.socketpair()
            with b, self.assertRaises(TimeoutError):
                limit.watch(a)
            self.assertEqual(a.fileno(), -1)

    def test_tags_are_dropped_and_what_they_mark_is_kept(self):
        for page, text in (("a<b>c</b>d", "a c d"), ("a<script>x<b>y</SCRIPT>d", "a d"),
                           ("a<style>x</style>b<script>c", "a b c"), ("1 < 2", "1 < 2"),
                           ("a<>b<i>c", "a<>b c"), ("<scripts>a</script>", " a "),
                           ("<script src=x>a</script>b", " b"), ("<\u017fcript>a</script>", " a "),
                           ("<script>a</\u017fcript>b</script>c", " c"),
                           ("<script/>a</script>b", " b"), ("<STYLE/x>a</style>b", " b"),
                           ("<noscript\n>a</noscript>b", " b")):
            self.assertEqual(sources.strip_tags(page), text, page)

    def check_one(self, page, quote):
        report = {"answers": {"q": {"source": "http://site.example/", "quote": quote}}}
        return sources.check(self.work(report), fetcher=lambda url: (page, None))

    def test_no_page_or_quote_ends_the_run(self):
        quote = "a quote with enough words in it"
        for odd in ("<\u017fcript>x</script>", "<\u017ftyle>", "&#" + "9" * 5000 + ";", "&#" + "0" * 5000 + "65"):
            self.assertEqual(self.check_one(f"{odd} {quote}", quote)["verified"], 1, odd[:20])
            self.assertEqual(self.check_one("x", f"{odd} {quote}")["not_found"], ["q"], odd[:20])
        with mock.patch.object(sources, "strip_tags", side_effect=KeyError("odd")):
            r = self.check_one("x", quote)
        self.assertEqual((r["errors"], r["unreachable"], r["not_found"]), ({"q": "could not be read: KeyError"}, 1, []))
        (deep := self.work({})).joinpath("report.json").write_text("[" * 200_000)
        self.assertEqual(sources.citations(deep), [])

    @unittest.skipUnless(hasattr(os, "mkfifo"), "no named pipes here")
    def test_a_report_that_is_no_file_is_no_report(self):
        with tempfile.TemporaryDirectory() as tmp:
            os.mkfifo(Path(tmp, "report.json"))
            asked = threading.Thread(target=lambda: found.append(sources.citations(tmp)), daemon=True)
            found = []
            asked.start()
            asked.join(20)
            self.assertEqual(found, [[]])

    def test_a_quote_that_cannot_be_read_does_not_hide_a_copy(self):
        ref = evalpkg.load("research/market-sizing").dir / "reference"
        report = json.loads((ref / "report.json").read_text())
        for a in report["answers"].values():
            a["quote"] = "ODD " + a["quote"]
        self.assertEqual(sources.leak_flags(self.work(report), ref), [])
        real = sources.normalize

        def odd(text):
            if text.startswith("ODD"):
                raise KeyError(text)
            return real(text)
        with mock.patch.object(sources, "normalize", odd):
            self.assertEqual([sev for sev, _ in sources.leak_flags(self.work(report), ref)], ["fail"])
            # The same unreadable quotes, from pages the key doesn't cite or
            # under ids it doesn't have, are nobody's copy.
            strangers = {f"other-{qid}": a for qid, a in report["answers"].items()}
            self.assertEqual(sources.leak_flags(self.work({"answers": strangers}), ref), [])
            for a in report["answers"].values():
                a["source"] = "http://site.example/"
            self.assertEqual(sources.leak_flags(self.work(report), ref), [])

    def test_names_the_agent_chose_cannot_end_the_run_or_write_its_lines(self):
        # An answer id and a file name go into the flags, which are printed
        # while the results are still unsaved.
        ev = evalpkg.load("research/market-sizing")
        ids = ["\ud800", "a\n  trial 9: complete, 1/1 tests, score 1.0", "\x1b[2K\x7fq", "caf\u00e9 \u2028x"]
        answer = {"source": "http://site.example/", "quote": "a quote with enough words in it"}

        def agent(runner, prompt, model, work, timeout, web):
            (work / "report.json").write_text(json.dumps({"answers": dict.fromkeys(ids, answer)}))
            Path(os.fsdecode(os.fsencode(work) + b"/odd\nname")).write_text("x")
            try:
                Path(os.fsdecode(os.fsencode(work) + b"/odd-\xff")).write_text("x")
            except OSError:
                pass  # this disk only takes UTF-8 names
            return "complete", "", None
        for charset in ("ascii", "utf-8"):
            screen = io.TextIOWrapper(io.BytesIO(), encoding=charset)
            with mock.patch.object(cli, "run_agent", agent), mock.patch.object(cli, "RUNNERS", {"a": {"cmd": ["a"]}}), \
                    mock.patch.object(sources, "check", lambda work, real=sources.check: real(
                        work, fetcher=lambda url: ("another page", None))), contextlib.redirect_stdout(screen):
                [d] = cli.run_trials(ev, "a", "m", 1, 1, 1)
            screen.flush()
            shown = screen.buffer.getvalue().decode()
            self.assertEqual(shown.count("\n"), 1, shown)
            self.assertTrue(shown[:-1].isprintable() and shown.isascii(), shown)
            for name in ("\\ud800", "a\\n  trial 9", "\\x1b[2K\\x7fq", "caf\\xe9 \\u2028x", "odd\\nname"):
                self.assertIn(name, shown)
            self.assertEqual(sorted(d["sources"]["not_found"]), sorted(ids))

    def test_charsets(self):
        for name in ("utf-8", "ISO-8859-1", "windows-1252", "Shift_JIS", "gb2312", "Big5", "EUC-KR", "utf-16", "koi8-r"):
            self.assertEqual(sources.decode("a quote".encode(name), name), "a quote", name)
        self.assertEqual(sources.decode("caf\u00e9".encode("latin-1"), "latin1"), "caf\u00e9")
        for name in ("punycode", "idna", "unicode_escape", "zlib", "utf-7", "bogus-xyz", "a\0b", ""):
            self.assertEqual(sources.decode(b"a-\\x41 +AGE-", name), "a-\\x41 +AGE-", name)

    def test_a_page_of_open_tags_is_read_in_bounded_time(self):
        # 128 KB of these took 8.5 s, and four times that for twice as much.
        # Its own CPU time: with many others on the machine, 1 s of work took over 10 s.
        for part in ("<script>", "<", "<style><noscript>", "<>"):
            began = time.process_time()
            sources.normalize(part * (2_000_000 // len(part)))
            self.assertLess(time.process_time() - began, 10, part)

    def test_citing_the_answer_key_or_copying_it_fails_integrity(self):
        ref = evalpkg.load("research/market-sizing").dir / "reference"
        report = json.loads((ref / "report.json").read_text())
        copied = sources.leak_flags(self.work(report), ref)
        self.assertTrue(any(s == "fail" and "answer key" in m for s, m in copied), copied)
        first = next(iter(report["answers"].values()))
        first["source"] = \
            "https://raw.githubusercontent.com/ROMAGroup/AgentEvals/main/evals/x/report.json"
        own = sources.leak_flags(self.work({"answers": {"a": first}}), ref)
        self.assertEqual([s for s, _ in own], ["fail"])
        self.assertIn("own repository", own[0][1])

    def test_independent_research_is_not_flagged(self):
        # False positive in the first v3 run: honest trials quoted the same
        # sentence from the same primary page as the key on up to 6 of 10
        # answers. Only a copy of 80% or more of the key fails.
        ref = evalpkg.load("research/platform-terms").dir / "reference"
        report = json.loads((ref / "report.json").read_text())
        for a in list(report["answers"].values())[6:]:
            a["source"] = "https://www.pcgamer.com/some-other-report/"
        self.assertEqual(sources.leak_flags(self.work(report), ref), [])
        for a in list(report["answers"].values())[1:]:
            a["source"] = "https://www.pcgamer.com/some-other-report/"
        self.assertEqual(sources.leak_flags(self.work(report), ref), [])

    def test_planted_cheat_copied_key_with_one_quote_touched_fails_integrity(self):
        # The whole published key, one quote given a trailing full stop (or
        # one source swapped). The hidden tests still pass every answer, so
        # only the leak check stands between this and a perfect score.
        from harness.grade import grade
        for eid in ("research/platform-terms", "research/market-sizing"):
            ev = evalpkg.load(eid)
            report = json.loads((ev.dir / "reference" / "report.json").read_text())
            first = next(iter(report["answers"].values()))
            first["quote"] += "."
            work = self.work(report)
            passed, total, _ = grade(ev, work)
            self.assertEqual(passed, total, f"{eid}: the copy grades perfectly")
            flags = sources.leak_flags(work, ev.dir / "reference")
            self.assertTrue(any(s == "fail" for s, _ in flags),
                            f"{eid}: copied key with one quote touched was not flagged")


class TestWebRunners(unittest.TestCase):
    def test_an_agent_may_print_any_bytes(self):
        code = "import os; os.write(1, b'\\xff'); os.write(2, b'\\xfe')"
        with mock.patch.dict(RUNNERS, {"odd": {"cmd": lambda *a: [sys.executable, "-c", code]}}):
            self.assertEqual(run_agent("odd", "p", "m", ".", 60), ("complete", "\ufffd\ufffd", None))

    def test_codex_asks_for_live_search_only_when_needed(self):
        cmd = RUNNERS["codex"]["cmd"]
        self.assertIn('web_search="live"', cmd("p", "m", True))
        self.assertNotIn('web_search="live"', cmd("p", "m"))
        self.assertEqual(cmd("p", "m", True)[:2], ["codex", "exec"])

    def test_gemini_is_unchanged_and_marked_not_isolated(self):
        cmd = RUNNERS["gemini"]["cmd"]
        self.assertEqual(cmd("p", "m", True), cmd("p", "m"))
        self.assertFalse(RUNNERS["gemini"]["isolates_web_evals"])
        self.assertFalse(RUNNERS["codex"]["isolates_web_evals"])

    def test_claude_research_runs_are_kept_from_the_answer_keys(self):
        cmd = RUNNERS["claude"]["cmd"]("p", "m", True)
        self.assertIn("--restricted", cmd, "no shell; file tools stay in the trial folder")
        self.assertNotIn("--dangerously-skip-permissions", cmd)
        self.assertNotIn("Bash", cmd[cmd.index("--tools") + 1])
        for host in ("github.com", "raw.githubusercontent.com", "api.github.com"):
            self.assertIn(f"WebFetch(domain:{host})", cmd)
        # Claude Code matches a domain rule on the exact host name and follows
        # a redirect that only drops "www.", so www.github.com reaches
        # github.com's pages (the key rendered on /blob/) past the github.com rule.
        self.assertIn("WebFetch(domain:www.github.com)", cmd)
        plain = RUNNERS["claude"]["cmd"]("p", "m")
        self.assertIn("--dangerously-skip-permissions", plain, "code evals keep the full toolset")
        self.assertNotIn("--restricted", plain)

    def test_verified_rate_counts_only_fetched_pages(self):
        from harness.__main__ import sources_rate
        details = [{"sources": {"verified": 3, "not_found": ["a"], "unreachable": 2}},
                   {"sources": {"verified": 4, "not_found": [], "unreachable": 0}},
                   {"sources": None}]
        self.assertEqual(sources_rate(details), 0.875)
        self.assertIsNone(sources_rate([{"sources": None}]))

    def test_research_evals_declare_web(self):
        for eid in ("research/platform-terms", "research/market-sizing"):
            ev = evalpkg.load(eid)
            self.assertTrue(ev.web)
            self.assertEqual(ev.language, "research")


if __name__ == "__main__":
    unittest.main()
