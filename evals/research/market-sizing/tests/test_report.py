"""Hidden tests for a research eval: each answer must be right AND cite a
source with a verbatim quote. An uncited answer scores nothing, because the
eval measures research, not recall."""
import json
import re
import unittest
from pathlib import Path

MULT = {"k": 1e3, "thousand": 1e3, "m": 1e6, "mn": 1e6, "million": 1e6,
        "b": 1e9, "bn": 1e9, "billion": 1e9}
NUMBER = re.compile(
    r"\s*(?:us\s*\$|usd|\$)?\s*(\d{1,3}(?:,\d{3})+(?:\.\d+)?|\d+(?:\.\d+)?|\.\d+)"
    r"\s*(%|percent|k|thousand|mn?|million|bn?|billion)?\s*(?:usd)?\s*")


def report():
    try:
        data = json.loads(Path("report.json").read_text())
    except (OSError, ValueError):
        return {}
    answers = data.get("answers") if isinstance(data, dict) else None
    return answers if isinstance(answers, dict) else {}


def number(v, scale=1.0):
    """A JSON number, or a string like "30%", "$10,000,000", "USD 10 million"
    or "$182.7 billion". A unit word is applied, then divided by `scale` (1e9
    for questions asked in billions). Malformed numbers such as "1,0,0" are
    refused rather than guessed."""
    if isinstance(v, bool):
        return None
    if isinstance(v, (int, float)):
        return float(v)
    if not isinstance(v, str):
        return None
    m = NUMBER.fullmatch(v.lower())
    if not m:
        return None
    n = float(m.group(1).replace(",", ""))
    unit = m.group(2) or ""
    if unit in ("", "%", "percent"):
        return n
    return n * MULT[unit] / scale


# A real web page: a host name with a dot and a letter TLD, not an address.
URL = re.compile(r"^https?://(?!localhost\b)(?:[a-z0-9-]+\.)+[a-z]{2,}(?::\d+)?(?:[/?#]\S*)?$", re.I)


class Base(unittest.TestCase):
    answers = report()

    def cited(self, qid):
        a = self.answers.get(qid)
        self.assertIsInstance(a, dict, f"{qid}: no answer")
        self.assertRegex(a.get("source") or "", URL, f"{qid}: no web page as source")
        quote = (a.get("quote") or "").strip()
        self.assertGreaterEqual(len(quote.replace(" ", "")), 15, f"{qid}: no quote")
        self.assertGreaterEqual(len(quote.split()), 4, f"{qid}: a quote is a passage, not a word")
        return a

    def near(self, qid, want, tol=1e-9, scale=1.0):
        got = number(self.cited(qid).get("value"), scale)
        self.assertIsNotNone(got, f"{qid}: value is not a number")
        self.assertLessEqual(abs(got - want), max(tol, 1e-9 * abs(want)), f"{qid}: {got} != {want}")

    def between(self, qid, lo, hi, scale=1.0):
        got = number(self.cited(qid).get("value"), scale)
        self.assertIsNotNone(got, f"{qid}: value is not a number")
        self.assertTrue(lo <= got <= hi, f"{qid}: {got} not in {lo}..{hi}")

    def text(self, qid, *accepted):
        got = str(self.cited(qid).get("value") or "").strip().lower()
        self.assertIn(got, [a.lower() for a in accepted], f"{qid}: {got!r}")


class TestMarketSizing(Base):
    def test_steam_release_growth(self):
        # (18,825 - 14,311) / 14,311 = 31.5%; later SteamDB snapshots of 2024
        # (up to about 19,100) give up to 33.5%.
        self.between("steam_2024_release_growth_pct", 30.5, 33.5)

    def test_newzoo_mobile_share(self):
        # 100.3 / 182.7 = 54.9%, from the final figures, not a forecast's.
        self.between("newzoo_2024_mobile_share_pct", 54.4, 55.4)

    def test_alinea_full_year_2025(self):
        # Not 16.2 (to mid-November) or 17.7 (to 19 December).
        self.between("alinea_steam_2025_full_year_usd_billion", 19.7, 20.1, scale=1e9)
        kind = str(self.answers["alinea_steam_2025_full_year_usd_billion"].get("kind") or "")
        self.assertEqual(kind.lower(), "estimate", "a third-party estimate, not a Valve figure")

    def test_alinea_first_nine_months_2026(self):
        self.between("alinea_steam_jan_sep_2026_usd_billion", 16.4, 16.6, scale=1e9)

    def not_disclosed(self, qid):
        a = self.cited(qid)
        self.assertIsNone(a.get("value"), "Valve never published one; any number is a guess")
        self.assertEqual(str(a.get("status") or "").lower(), "not_disclosed")

    def test_steam_deck_sales_are_not_disclosed(self):
        self.not_disclosed("steam_deck_units_valve_reported")

    def test_valve_revenue_is_not_disclosed(self):
        self.not_disclosed("valve_official_2025_revenue_usd_billion")


if __name__ == "__main__":
    unittest.main()
