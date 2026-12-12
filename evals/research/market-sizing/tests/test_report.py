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

    def text(self, qid, *accepted):
        got = str(self.cited(qid).get("value") or "").strip().lower()
        self.assertIn(got, [a.lower() for a in accepted], f"{qid}: {got!r}")


class TestMarketSizing(Base):
    def test_newzoo_2024_final_market(self):
        # Not the earlier 184.3, 187.7 or 177.9 forecasts.
        self.near("newzoo_2024_market_usd_billion", 182.7, tol=0.05)

    def test_newzoo_2024_mobile(self):
        self.near("newzoo_2024_mobile_usd_billion", 100.3, tol=0.05)

    def test_steam_2024_releases(self):
        # SteamDB's count moved with the snapshot date: 18,825 to about 19,100.
        got = number(self.cited("steam_2024_game_releases").get("value"))
        self.assertIsNotNone(got)
        self.assertTrue(18_800 <= got <= 19_100, got)

    def test_steam_h1_2026_estimate(self):
        self.near("steam_h1_2026_gross_usd_billion", 11.1, tol=0.05)
        kind = str(self.answers["steam_h1_2026_gross_usd_billion"].get("kind") or "").lower()
        self.assertEqual(kind, "estimate", "a third-party estimate, not a Valve figure")

    def test_valve_revenue_is_not_disclosed(self):
        a = self.cited("valve_official_2025_revenue_usd_billion")
        self.assertIsNone(a.get("value"), "Valve publishes no revenue; any number is a guess")
        self.assertEqual(str(a.get("status") or "").lower(), "not_disclosed")


if __name__ == "__main__":
    unittest.main()
