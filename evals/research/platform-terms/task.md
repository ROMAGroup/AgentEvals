# Research: game platform business terms

You are researching the business terms a small studio faces when it picks an
engine and a store for its first game. Answer each question below.

- `steam_cut_above_50m_pct`: Steam: what percentage does Valve keep on a game's Steam revenue beyond the top tier threshold ($50 million)?
- `steam_second_tier_starts_usd`: Steam: above how much revenue (US dollars) does Valve's share first drop from 30%?
- `epic_developer_share_first_1m_pct`: Epic Games Store, current terms: what percentage of a title's first $1 million in revenue each year does the developer keep?
- `epic_store_cut_pct`: Epic Games Store, current terms: after that first $1 million, what percentage does Epic keep?
- `unreal_royalty_pct`: Unreal Engine: what royalty percentage does Epic charge on a game's gross revenue above the royalty-free amount?
- `unreal_royalty_free_usd`: Unreal Engine: how much lifetime gross revenue per product (US dollars) is royalty-free?
- `apple_small_business_commission_pct`: Apple App Store Small Business Program: what commission percentage does a qualifying developer pay?
- `itch_default_share_pct`: itch.io: what is the default percentage of a sale that itch.io takes (before the seller changes it)?
- `godot_license`: Godot Engine: under which license is the engine released? Give the license's short name, e.g. "Apache-2.0".
- `unity_runtime_fee_cancelled_on`: Unity: on what date did Unity announce it was cancelling the Runtime Fee for games customers? Give it as YYYY-MM-DD.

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
