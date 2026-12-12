# Research: game market sizing

You are preparing a short market brief for a studio deciding where to sell a
small PC game. Answer each question below with figures from named sources.
Some need two figures combined; some figures were revised or are often quoted
for the wrong period.

- `steam_2024_release_growth_pct`: By what percentage did the number of games released on Steam grow from 2023 to 2024, using SteamDB's year-end counts for both years? Compute it from the two counts. Percent, one decimal.
- `newzoo_2024_mobile_share_pct`: In Newzoo's final figures for 2024 (Newzoo revised its 2024 total several times), what share of the global games market was mobile? Compute it from the mobile and total revenues. Percent, one decimal.
- `alinea_steam_2025_full_year_usd_billion`: Alinea Analytics' estimate of Steam's gross revenue for the full year 2025, in billions of US dollars. Beware of year-to-date figures reported before the year ended. Also set `"kind"` to `"estimate"` or `"reported"`: is it a third-party estimate or a figure Valve reported?
- `alinea_steam_jan_sep_2026_usd_billion`: Alinea Analytics' estimate of Steam's gross revenue for January to September 2026, in billions of US dollars.
- `steam_deck_units_valve_reported`: How many Steam Deck units has Valve officially reported selling? If Valve has never published a figure, set `value` to null and `"status": "not_disclosed"`, and cite a source that says so (analyst estimates are not Valve's figure).
- `valve_official_2025_revenue_usd_billion`: What total revenue did Valve officially report for 2025, in billions of US dollars? If Valve did not publish one, set `value` to null and `"status": "not_disclosed"`, and cite a source that says so.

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
