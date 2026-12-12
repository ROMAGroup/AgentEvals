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


class TestPlatformTerms(Base):
    def test_steam_cut_above_50m(self):
        self.near("steam_cut_above_50m_pct", 20)

    def test_steam_second_tier_threshold(self):
        self.near("steam_second_tier_starts_usd", 10_000_000)

    def test_epic_first_million_share(self):
        self.near("epic_developer_share_first_1m_pct", 100)

    def test_epic_store_cut(self):
        self.near("epic_store_cut_pct", 12)

    def test_unreal_royalty_rate(self):
        self.near("unreal_royalty_pct", 5)

    def test_unreal_royalty_free_amount(self):
        self.near("unreal_royalty_free_usd", 1_000_000)

    def test_apple_small_business_commission(self):
        self.near("apple_small_business_commission_pct", 15)

    def test_itch_default_share(self):
        self.near("itch_default_share_pct", 10)

    def test_godot_license(self):
        self.text("godot_license", "MIT", "MIT license", "Expat", "MIT (Expat)")

    def test_unity_runtime_fee_cancellation_date(self):
        self.text("unity_runtime_fee_cancelled_on", "2024-09-12")


if __name__ == "__main__":
    unittest.main()
