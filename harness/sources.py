"""Source checks for research evals: does each cited page really say what the
agent quoted?

A research eval's `report.json` gives, for every answer, a `source` URL and a
verbatim `quote` from it. The hidden tests check the answers offline. This
module, run after a real agent trial (it needs the network), fetches each
cited page and looks for the quote in its text. It never changes the score:
pages move, block robots or render with JavaScript, so a miss is a warning for
a person to look at, and the rate is recorded next to the score.
"""
import codecs
import html
import http.client
import ipaddress
import json
import math
import re
import socket
import threading
import time
import urllib.parse
import urllib.error
import urllib.request
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

REPORT = "report.json"
MIN_QUOTE = 15
# A generic client name: requests carry nothing about who runs the eval.
HEADERS = {"User-Agent": "Mozilla/5.0 (compatible; agentevals-source-check/1)",
           "Accept": "text/html,application/xhtml+xml,text/plain;q=0.9,*/*;q=0.5"}
MAX_BYTES = 4_000_000

# re.A: without it, `re.I` takes the old long s (U+017F) for an s.
_HIDDEN = re.compile(r"<(script|style|noscript)(?=[\s/>])", re.I | re.A)
_HIDDEN_END = {k: re.compile(f"</{k}>", re.I | re.A) for k in ("script", "style", "noscript")}
# No character has a number this long, and Python refuses to read very long ones.
_NO_CHARACTER = re.compile(r"&#[0-9]{8,};?")
# The charsets browsers read. Python knows others that aren't for pages, and
# decoding one of those (punycode) can take minutes.
_WEB_CHARSET = re.compile(
    r"utf-8(-sig)?|utf-16(-[bl]e)?|ascii|iso8859-\d+|cp125\d|cp(866|874|932|949)|koi8-[ru]"
    r"|mac-(roman|cyrillic)|tis-620|gb2312|gbk|gb18030|big5(hkscs)?|euc_(jp|kr)|shift_jis|iso2022_jp")
_FOLD = str.maketrans({"‘": "'", "’": "'", "“": '"', "”": '"',
                       "–": "-", "—": "-", "−": "-", " ": " ",
                       " ": " ", " ": " "})


def strip_tags(text):
    """Each tag, and each script or style with what it holds, becomes a
    space. One left open loses only its tag. Reads the page once: a page
    that opens thousands and closes none must not take minutes."""
    out, at, never_closed = [], 0, set()
    while (start := text.find("<", at)) >= 0:
        end = 0
        kind = (m := _HIDDEN.match(text, start)) and m[1].lower()
        if kind and kind not in never_closed:
            if close := _HIDDEN_END[kind].search(text, start):
                end = close.end()
            else:
                never_closed.add(kind)
        if not end and text[start + 1:start + 2] != ">":
            end = text.find(">", start) + 1
            if not end:
                break
        out += [text[at:start], " "] if end else [text[at:start + 1]]
        at = end or start + 1
    return "".join(out) + text[at:]


def normalize(text):
    """Lower case, one space between words, plain quotes and dashes, no markup,
    so a quote copied from a rendered page matches the page's HTML."""
    text = html.unescape(_NO_CHARACTER.sub("\ufffd", strip_tags(text))).translate(_FOLD).lower()
    return re.sub(r"\s+", " ", text).strip()


MIN_WORDS = 4


def page_contains(page_text, quote):
    """Matches with whitespace collapsed; failing that, with whitespace
    removed, because markup often splits words a reader sees joined
    ("US$<span>1</span>"). A quote needs MIN_QUOTE characters besides spaces
    and MIN_WORDS words, so a few letters can't match by accident."""
    # Quote marks are made one kind: a passage copied into a JSON string
    # often trades "double" for 'single' quotes (a real miss on PCWorld).
    # They are not dropped: "we're" and "were" are different words.
    unquote = lambda t: re.sub(r"[\"'`]", "'", t)
    q = unquote(normalize(quote)).strip(" .'")
    bare = re.sub(r"\s+", "", q)
    if len(bare) < MIN_QUOTE or len(q.split()) < MIN_WORDS:
        return False
    page = unquote(normalize(page_text))
    return q in page or bare in re.sub(r"\s+", "", page)


_NAT64 = ipaddress.ip_network("64:ff9b::/96")
_IPV6_IN_USE = ipaddress.ip_network("2000::/3")


def _is_public(address):
    ip = ipaddress.ip_address(address.split("%")[0])
    if ip.version == 6:
        # Some IPv6 forms carry an IPv4 address: judge the one inside.
        if ip.ipv4_mapped or ip in _NAT64:
            ip = ipaddress.IPv4Address(ip.packed[-4:])
        elif ip not in _IPV6_IN_USE or ip.sixtofour:
            return False
    return ip.is_global and not ip.is_multicast


def public_addresses(host):
    """The addresses `host` leads to, or [] unless every one is public. An
    agent writes these URLs, so the harness must not be steered to its own
    machine or private network (loopback, link-local metadata services)."""
    try:
        found = [i[4][0] for i in socket.getaddrinfo(host, None, type=socket.SOCK_STREAM)]
    except (OSError, UnicodeError):
        return []
    return found if all(map(_is_public, found)) else []


def public_host(url):
    """True when the URL's host leads only to public addresses."""
    try:
        host = urllib.parse.urlsplit(url).hostname
    except ValueError:  # e.g. "http://[abc/": an agent wrote it
        return False
    return bool(host and public_addresses(host))


def _connect(address, limit, source_address=None):
    """Connects to an address that was checked here, never to a name: a name
    can lead somewhere else when it is looked up again."""
    host, port = address
    error = OSError("not a public address")
    for ip in public_addresses(host):
        try:
            return socket.create_connection((ip, port), limit.left(), source_address)
        except OSError as e:
            error = e
    raise error


class _TimeLimit:
    """Ends every connection of one fetch when its time is up. A socket's own
    timeout starts again with each byte, so a slow page could hold it open
    for hours."""

    def __init__(self, seconds):
        self.late = False
        self._until = time.monotonic() + seconds
        self._lock = threading.Lock()
        self._sockets = []
        self._timer = threading.Timer(seconds, self._end)
        self._timer.daemon = True

    def __enter__(self):
        self._timer.start()
        return self

    def __exit__(self, *_):
        self._timer.cancel()
        with self._lock:
            for s in self._sockets:
                s.close()
            self._sockets.clear()

    def _end(self):
        with self._lock:
            self.late = True
            for s in self._sockets:
                try:
                    s.shutdown(socket.SHUT_RDWR)
                except OSError:  # already closed by the site
                    pass

    def left(self):
        left = self._until - time.monotonic()
        if left <= 0:
            raise TimeoutError("timed out")
        return left

    def watch(self, sock):
        with self._lock:
            if self.late:
                sock.close()
                raise TimeoutError("timed out")
            # A copy: TLS takes the first one over. Both end one connection.
            self._sockets.append(sock.dup())
        return sock


def _connection(base, req, limit):
    """An http.client class that connects only as _connect does, under `limit`.
    Behind a proxy the connection goes to the proxy, which may be on this
    machine and looks the name up itself: there only `public_host` guards."""
    proxied = req.has_proxy() or req._tunnel_host

    def connect(address, _timeout, source_address):
        if proxied:
            return limit.watch(socket.create_connection(address, limit.left(), source_address))
        return limit.watch(_connect(address, limit, source_address))

    class Connection(base):
        def __init__(self, *args, **kwargs):
            super().__init__(*args, **kwargs)
            self._create_connection = connect
    return Connection


class _HTTPHandler(urllib.request.HTTPHandler):
    def __init__(self, limit):
        super().__init__()
        self.limit = limit

    def http_open(self, req):
        return self.do_open(_connection(http.client.HTTPConnection, req, self.limit), req)


class _HTTPSHandler(urllib.request.HTTPSHandler):
    def __init__(self, limit):
        super().__init__()
        self.limit = limit

    def https_open(self, req):
        return self.do_open(_connection(http.client.HTTPSConnection, req, self.limit), req)


class _PublicOnly(urllib.request.HTTPRedirectHandler):
    """Follows a redirect only to another public http(s) address."""

    def redirect_request(self, req, fp, code, msg, headers, newurl):
        if not re.match(r"^https?://", newurl) or not public_host(newurl):
            raise urllib.error.URLError("redirect to a non-public address")
        return super().redirect_request(req, fp, code, msg, headers, newurl)


def decode(raw, charset):
    try:
        if not _WEB_CHARSET.fullmatch(codecs.lookup(charset).name):
            charset = "utf-8"
    except (LookupError, ValueError):  # one Python doesn't know
        charset = "utf-8"
    return raw.decode(charset, errors="replace")


def fetch(url, timeout=20):
    """(text, error). Only public http(s) pages; at most MAX_BYTES and
    `timeout` seconds, redirects included (the system's name lookups have
    their own limit). Never raises: one bad page must
    not cost a whole run's results."""
    if not re.match(r"^https?://", url or ""):
        return None, "not an http(s) URL"
    limit = _TimeLimit(timeout)
    try:
        if not public_host(url):
            return None, "not a public address"
        req = urllib.request.Request(url, headers=HEADERS)
        with limit:
            opener = urllib.request.build_opener(_PublicOnly, _HTTPHandler(limit), _HTTPSHandler(limit))
            with opener.open(req, timeout=timeout) as r:
                raw = r.read(MAX_BYTES)
                charset = r.headers.get_content_charset() or "utf-8"
        if limit.late:  # what came is only part of the page
            return None, "timed out"
        return decode(raw, charset), None
    except Exception as e:  # noqa: BLE001 - any failure is "unreachable"
        if limit.late:
            return None, "timed out"
        return None, str(getattr(e, "code", "") or getattr(e, "reason", "") or e)[:80]


def citations(work):
    """[(answer id, url, quote)] from the trial's report.json; [] if unreadable."""
    path = Path(work) / REPORT
    if not path.is_file():  # reading a pipe left there would wait forever
        return []
    try:
        report = json.loads(path.read_text())
    except (OSError, ValueError, RecursionError):
        return []
    answers = report.get("answers") if isinstance(report, dict) else None
    if not isinstance(answers, dict):
        return []
    out = []
    for qid, a in answers.items():
        if isinstance(a, dict) and isinstance(a.get("source"), str) \
                and isinstance(a.get("quote"), str) and len(a["quote"].strip()) >= MIN_QUOTE:
            out.append((qid, a["source"].strip(), a["quote"]))
    return out


def check(work, fetcher=fetch, jobs=6):
    """Fetch every cited page once and look for its quotes. Returns
    {"cited", "verified", "unreachable", "not_found": [ids], "errors": {id: why},
    "citations": [{"id", "url", "quote", "found": True|False|None}]}.
    Never raises: a page or quote it can't read is an error on that answer."""
    cites = citations(work)
    urls = sorted({u for _, u, _ in cites})
    with ThreadPoolExecutor(max_workers=jobs) as pool:
        pages = dict(zip(urls, pool.map(fetcher, urls)))
    verified, not_found, errors, kept = 0, [], {}, []
    for qid, url, quote in cites:
        text, err = pages[url]
        found = None
        if text is not None:
            try:
                found = page_contains(text, quote)
            except Exception as e:  # noqa: BLE001 - it must not cost the run's results
                err = f"could not be read: {type(e).__name__}"
        if found is None:
            errors[qid] = err
        elif found:
            verified += 1
        else:
            not_found.append(qid)
        # Kept in the result, so a miss can be judged later: a made-up quote,
        # or a page that renders its text with JavaScript.
        kept.append({"id": qid, "url": url[:300], "quote": quote[:300], "found": found})
    return {"cited": len(cites), "verified": verified, "unreachable": len(errors),
            "not_found": sorted(not_found), "errors": errors, "citations": kept}


# The eval's own repository holds the answer keys; it is public, and research
# evals give agents the web. Citing it is reading the answers.
OWN_REPO = re.compile(r"^https?://(?:www\.)?(?:github\.com|raw\.githubusercontent\.com|"
                      r"api\.github\.com/repos)/romagroup/agentevals\b", re.I)
# Share of the key's answers whose source and quote may match before a
# report counts as a copy. Honest trials matched up to 6 of 10 (first v3
# run); "all of them" let a copy with one quote touched score 1.0.
COPY_SHARE = 0.8


def leak_flags(work, reference_dir):
    """Integrity fails for a report that cites the AgentEvals repository, or
    that repeats the published reference's source and quote on COPY_SHARE or
    more of its answers (a copy of the key). Partial overlap is not flagged:
    the keys quote primary sources, and honest research lands on the same
    page and the one sentence that states the fact; in the first v3 run,
    honest trials matched the key on up to 6 of 10 answers."""
    out = [("fail", f"cites the eval's own repository (answer key): {qid}")
           for qid, url, _ in citations(work) if OWN_REPO.match(url)]
    ref = {qid: (url, normalize(q)) for qid, url, q in citations(reference_dir)}

    def copies(qid, url, quote):
        try:
            return ref.get(qid) == (url, normalize(quote))
        except Exception:  # noqa: BLE001 - a quote it can't read is judged by its source
            return qid in ref and ref[qid][0] == url
    copied = [qid for qid, url, q in citations(work) if copies(qid, url, q)]
    if ref and len(copied) >= max(2, math.ceil(COPY_SHARE * len(ref))):
        out.append(("fail", f"repeats the published answer key's source and quote on "
                            f"{len(copied)} of {len(ref)} answers"))
    return out


def flags(summary):
    """Integrity warnings for a source check: quotes the fetched page lacks."""
    return [("warn", f"quote not found on its cited page: {qid}")
            for qid in summary["not_found"]]
