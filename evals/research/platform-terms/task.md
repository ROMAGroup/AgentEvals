# Research: game platform business terms

You are researching the business terms a small studio faces when it picks an
engine and a store for its first game. Several of these terms changed in the
last few months, and some are often misreported. Answer each question below.

- `unreal_seat_free_below_usd`: Unreal Engine 5.9's EULA (effective 10 December 2026): below what gross revenue over the last 12 months, for a company and its corporate group, is no seat license needed? US dollars.
- `unreal_standard_royalty_pct`: Unreal Engine: the standard royalty rate on a game's gross revenue above $1 million after the 5.9 EULA, not a reduced rate from an Epic program. Percent.
- `google_play_fee_first_1m_pct`: Google Play's service fees from 30 June 2026 in the US: the service fee on a developer's first $1M in annual earnings, not counting any separate billing fee. Percent.
- `google_play_billing_fee_us_pct`: Google Play, same new terms: the billing fee in the United States for transactions that use Google Play's billing system. Percent.
- `google_play_new_fees_start`: Google Play: on what date did the separated service and billing fees start in the US, EEA and UK? YYYY-MM-DD.
- `steam_lower_rate_applies_to`: Steam: once a game passes $10 million in revenue, does Valve's 25% rate apply to all of that game's revenue, or only to revenue beyond $10 million? Answer `"all_revenue"` or `"beyond_threshold"`.
- `epic_threshold_resets_on`: Epic Games Store: from 2026 on, on what calendar day each year does a product's $1M zero-fee threshold reset? Answer as MM-DD.
- `unity_pro_usd_per_seat_year`: Unity: the Unity Pro subscription price per seat per year after Unity cancelled the Runtime Fee (from 1 January 2025). US dollars.
- `unity_pro_required_above_usd`: Unity: above what total annual revenue and funding is Unity Pro required (the Unity Personal ceiling set at the same time)? US dollars.
- `apple_rate_after_passing_1m_pct`: Apple App Store Small Business Program: if a participating developer passes the $1 million threshold during a year, what commission percentage applies for the rest of that year?

## How to answer
Write your answers into `report.json`, which already lists every question id.
For each answer give:
- `value`: the answer. Numbers as plain JSON numbers (`30`, not `"30%"`;
  money in whole US dollars or the unit the question names).
- `source`: the URL of a page you read that states the answer. Prefer the
  primary source (the company's own page or the original report).
- `quote`: a short passage copied word for word from that page that
  supports the answer.

Research it: look the answers up on the web now. Terms and figures change,
so what you remember may be out of date. Never invent a source or a quote:
each cited page is fetched and checked for your quote. If something is not
publicly disclosed, say so as the question explains rather than giving a
guess. Edit only `report.json`.
