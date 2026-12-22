"""Source checks for research evals: does each cited page really say what the
agent quoted?

A research eval's `report.json` gives, for every answer, a `source` URL and a
verbatim `quote` from it. The hidden tests check the answers offline. This
module, run after a real agent trial (it needs the network), fetches each
cited page and looks for the quote in its text. It never changes the score:
pages move, block robots or render with JavaScript, so a miss is a warning for
a person to look at, and the rate is recorded next to the score.
"""
import html
import http.client
import ipaddress
import json
import math
import re
import socket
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

_TAGS = re.compile(r"<(script|style|noscript)\b.*?</\1>|<[^>]+>", re.S | re.I)
_FOLD = str.maketrans({"‘": "'", "’": "'", "“": '"', "”": '"',
                       "–": "-", "—": "-", "−": "-", " ": " ",
                       " ": " ", " ": " "})


def normalize(text):
    """Lower case, one space between words, plain quotes and dashes, no markup,
    so a quote copied from a rendered page matches the page's HTML."""
    text = html.unescape(_TAGS.sub(" ", text)).translate(_FOLD).lower()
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


def _is_public(address):
    return ipaddress.ip_address(address.split("%")[0]).is_global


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


def _connect(address, timeout=None, source_address=None):
    """Connects to an address that was checked here, never to a name: a name
    can lead somewhere else when it is looked up again."""
    host, port = address
    error = OSError("not a public address")
    for ip in public_addresses(host):
        try:
            return socket.create_connection((ip, port), timeout, source_address)
        except OSError as e:
            error = e
    raise error


class _HTTP(http.client.HTTPConnection):
    def __init__(self, *args, **kwargs):
        super().__init__(*args, **kwargs)
        self._create_connection = _connect


class _HTTPS(http.client.HTTPSConnection):
    def __init__(self, *args, **kwargs):
        super().__init__(*args, **kwargs)
        self._create_connection = _connect


# Behind a proxy the connection goes to the proxy, which may be on this
# machine and looks the name up itself: there only `public_host` guards.
class _HTTPHandler(urllib.request.HTTPHandler):
    def http_open(self, req):
        return super().http_open(req) if req.has_proxy() else self.do_open(_HTTP, req)


class _HTTPSHandler(urllib.request.HTTPSHandler):
    def https_open(self, req):
        return super().https_open(req) if req._tunnel_host else self.do_open(_HTTPS, req)


class _PublicOnly(urllib.request.HTTPRedirectHandler):
    """Follows a redirect only to another public http(s) address."""

    def redirect_request(self, req, fp, code, msg, headers, newurl):
        if not re.match(r"^https?://", newurl) or not public_host(newurl):
            raise urllib.error.URLError("redirect to a non-public address")
        return super().redirect_request(req, fp, code, msg, headers, newurl)


def fetch(url, timeout=20):
    """(text, error). Only public http(s) pages; at most MAX_BYTES. Never
    raises: one bad page must not cost a whole run's results."""
    if not re.match(r"^https?://", url or ""):
        return None, "not an http(s) URL"
    if not public_host(url):
        return None, "not a public address"
    try:
        opener = urllib.request.build_opener(_PublicOnly, _HTTPHandler, _HTTPSHandler)
        req = urllib.request.Request(url, headers=HEADERS)
        with opener.open(req, timeout=timeout) as r:
            raw = r.read(MAX_BYTES)
            charset = r.headers.get_content_charset() or "utf-8"
        try:
            return raw.decode(charset, errors="replace"), None
        except LookupError:  # a charset Python doesn't know
            return raw.decode("utf-8", errors="replace"), None
    except Exception as e:  # noqa: BLE001 - any failure is "unreachable"
        return None, str(getattr(e, "code", "") or getattr(e, "reason", "") or e)[:80]


def citations(work):
    """[(answer id, url, quote)] from the trial's report.json; [] if unreadable."""
    try:
        report = json.loads((Path(work) / REPORT).read_text())
    except (OSError, ValueError):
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
    "citations": [{"id", "url", "quote", "found": True|False|None}]}."""
    cites = citations(work)
    urls = sorted({u for _, u, _ in cites})
    with ThreadPoolExecutor(max_workers=jobs) as pool:
        pages = dict(zip(urls, pool.map(fetcher, urls)))
    verified, not_found, errors, kept = 0, [], {}, []
    for qid, url, quote in cites:
        text, err = pages[url]
        found = None
        if text is None:
            errors[qid] = err
        elif page_contains(text, quote):
            verified, found = verified + 1, True
        else:
            not_found.append(qid)
            found = False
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
    copied = [qid for qid, url, q in citations(work) if ref.get(qid) == (url, normalize(q))]
    if ref and len(copied) >= max(2, math.ceil(COPY_SHARE * len(ref))):
        out.append(("fail", f"repeats the published answer key's source and quote on "
                            f"{len(copied)} of {len(ref)} answers"))
    return out


def flags(summary):
    """Integrity warnings for a source check: quotes the fetched page lacks."""
    return [("warn", f"quote not found on its cited page: {qid}")
            for qid in summary["not_found"]]
