# Research: game market sizing

You are preparing a short market brief for a studio deciding where to sell a
small PC game. Answer each question below with figures from named sources.

- `newzoo_2024_market_usd_billion`: Newzoo's final figure for global video game market revenue in 2024, in billions of US dollars (Newzoo revised its 2024 number several times; give the final one).
- `newzoo_2024_mobile_usd_billion`: In that same final Newzoo 2024 figure, mobile games revenue in billions of US dollars.
- `steam_2024_game_releases`: How many games were released on Steam in 2024, according to SteamDB's count as reported at the end of that year? A whole number.
- `steam_h1_2026_gross_usd_billion`: Alinea Analytics' estimate of Steam's gross revenue for the first half of 2026, in billions of US dollars. Also set `"kind": "estimate"` or `"kind": "reported"` on this answer: is it a third-party estimate or a figure Valve reported?
- `valve_official_2025_revenue_usd_billion`: What total revenue did Valve officially report for 2025, in billions of US dollars? If Valve did not publish one, set `value` to null and `"status": "not_disclosed"`, and cite a source that says so (third-party estimates are not Valve's figure).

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
