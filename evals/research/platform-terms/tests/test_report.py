"""Hidden tests for a research eval: each answer must be right AND cite a
source with a verbatim quote. An uncited answer scores nothing, because the
eval measures research, not recall."""
import json
import re
import unittest
from pathlib import Path

def report():
    try:
        data = json.loads(Path("report.json").read_text())
    except (OSError, ValueError):
        return {}
    answers = data.get("answers") if isinstance(data, dict) else None
    return answers if isinstance(answers, dict) else {}


MULT = {"k": 1e3, "thousand": 1e3, "m": 1e6, "mn": 1e6, "million": 1e6,
        "b": 1e9, "bn": 1e9, "billion": 1e9}
NUMBER = re.compile(
    r"\s*(?:us\s*\$|usd|\$)?\s*(\d{1,3}(?:,\d{3})+(?:\.\d+)?|\d+(?:\.\d+)?|\.\d+)"
    r"\s*(%|percent|k|thousand|mn?|million|bn?|billion)?\s*(?:usd)?\s*")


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


class TestPlatformTerms(Base):
    def test_unreal_seat_threshold(self):
        # 5.9's EULA (10 December 2026) raised it from $1 million.
        self.near("unreal_seat_free_below_usd", 10_000_000)

    def test_unreal_standard_royalty(self):
        # Not 3.5%: that is only for Epic's Launch Everywhere program.
        self.near("unreal_standard_royalty_pct", 5)

    def test_google_play_first_million_fee(self):
        # Not the old 15% tier.
        self.near("google_play_fee_first_1m_pct", 10)

    def test_google_play_billing_fee(self):
        self.near("google_play_billing_fee_us_pct", 5)

    def test_google_play_start_date(self):
        self.text("google_play_new_fees_start", "2026-06-30")

    def test_steam_tiers_are_marginal(self):
        # Often misreported as applying to all revenue.
        self.text("steam_lower_rate_applies_to", "beyond_threshold")

    def test_epic_reset_day(self):
        self.text("epic_threshold_resets_on", "01-01", "1-1", "01/01")

    def test_unity_pro_price(self):
        self.near("unity_pro_usd_per_seat_year", 2200)

    def test_unity_pro_threshold(self):
        # Doubled from $100,000 at the same time.
        self.near("unity_pro_required_above_usd", 200_000)

    def test_apple_rate_after_threshold(self):
        self.near("apple_rate_after_passing_1m_pct", 30)


if __name__ == "__main__":
    unittest.main()
