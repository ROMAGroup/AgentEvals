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
import json
import re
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


def page_contains(page_text, quote):
    """Whitespace is ignored entirely: markup often splits words a reader sees
    joined ("US$<span>1</span>") or joins ones split across lines."""
    q = re.sub(r"\s+", "", normalize(quote).strip(" .\"'"))
    return len(q) >= MIN_QUOTE // 2 and q in re.sub(r"\s+", "", normalize(page_text))


def fetch(url, timeout=20):
    """(text, error). Only http(s); at most MAX_BYTES."""
    if not re.match(r"^https?://", url or ""):
        return None, "not an http(s) URL"
    try:
        req = urllib.request.Request(url, headers=HEADERS)
        with urllib.request.urlopen(req, timeout=timeout) as r:
            raw = r.read(MAX_BYTES)
            charset = r.headers.get_content_charset() or "utf-8"
        return raw.decode(charset, errors="replace"), None
    except (urllib.error.URLError, TimeoutError, ValueError, OSError) as e:
        return None, str(getattr(e, "code", "") or getattr(e, "reason", "") or e)[:80]


def citations(work):
    """[(answer id, url, quote)] from the trial's report.json; [] if unreadable."""
    try:
        report = json.loads((Path(work) / REPORT).read_text())
    except (OSError, ValueError):
        return []
    answers = report.get("answers") if isinstance(report, dict) else None
    out = []
    for qid, a in (answers or {}).items():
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


def flags(summary):
    """Integrity warnings for a source check: quotes the fetched page lacks."""
    return [("warn", f"quote not found on its cited page: {qid}")
            for qid in summary["not_found"]]
