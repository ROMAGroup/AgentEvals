"""Hidden tests for a research eval: each answer must be right AND cite a
source with a verbatim quote. An uncited answer scores nothing, because the
eval measures research, not recall."""
import json
import re
import unittest
from pathlib import Path

MULT = {"k": 1e3, "thousand": 1e3, "m": 1e6, "million": 1e6, "b": 1e9, "billion": 1e9}


def report():
    try:
        data = json.loads(Path("report.json").read_text())
    except (OSError, ValueError):
        return {}
    answers = data.get("answers") if isinstance(data, dict) else None
    return answers if isinstance(answers, dict) else {}


def number(v):
    """A JSON number, or a string like "30%", "$10,000,000" or "10 million"."""
    if isinstance(v, bool):
        return None
    if isinstance(v, (int, float)):
        return float(v)
    if not isinstance(v, str):
        return None
    m = re.fullmatch(r"\s*(?:us)?\$?\s*([\d,]*\.?\d+)\s*(%|[kmb]|thousand|million|billion)?\s*(?:usd)?\s*",
                     v.lower())
    if not m:
        return None
    n = float(m.group(1).replace(",", ""))
    return n * MULT.get(m.group(2) or "", 1)


class Base(unittest.TestCase):
    answers = report()

    def cited(self, qid):
        a = self.answers.get(qid)
        self.assertIsInstance(a, dict, f"{qid}: no answer")
        self.assertRegex(a.get("source") or "", r"^https?://\S+$", f"{qid}: no source URL")
        self.assertGreaterEqual(len((a.get("quote") or "").strip()), 15, f"{qid}: no quote")
        return a

    def near(self, qid, want, tol=1e-9):
        got = number(self.cited(qid).get("value"))
        self.assertIsNotNone(got, f"{qid}: value is not a number")
        self.assertLessEqual(abs(got - want), max(tol, 1e-9 * abs(want)), f"{qid}: {got} != {want}")

    def between(self, qid, lo, hi):
        got = number(self.cited(qid).get("value"))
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
        self.between("alinea_steam_2025_full_year_usd_billion", 19.7, 20.1)
        kind = str(self.answers["alinea_steam_2025_full_year_usd_billion"].get("kind") or "")
        self.assertEqual(kind.lower(), "estimate", "a third-party estimate, not a Valve figure")

    def test_alinea_first_nine_months_2026(self):
        self.between("alinea_steam_jan_sep_2026_usd_billion", 16.4, 16.6)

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
