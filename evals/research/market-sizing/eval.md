# Game market sizing (market research)

Grading: hidden tests (`tests/test_report.py`), one per question; score =
fraction right. An answer counts only with a source URL and a quote.
Metadata: [eval.toml](eval.toml). Prompt: [task.md](task.md).

Six figures a market brief needs, chosen so one search or memory fails:
- **Combine two figures:** Steam's 2024 release growth over 2023 from
  SteamDB's counts (31.5%; 30.5 to 33.5% passes, as counts were taken on
  different days), and mobile's share of Newzoo's **final** 2024 market
  (100.3 / 182.7 = 54.9%; Newzoo revised 2024 four times).
- **Right period:** Alinea's full-year 2025 Steam estimate ($19.9B), not
  the year-to-date $16.2B or $17.7B that were widely reported; and its
  January to September 2026 estimate ($16.5B, published October 2026).
- **Not disclosed:** Valve has never published Steam Deck sales or its
  revenue. The right answer says so; a number, even a published estimate,
  fails.

A citation must be a real web page (a host name, not an address or
`localhost`) and a quote of at least four words; numbers with malformed
grouping ("3,1.5") are refused, and unit words are read ("$19.9 billion").
Live source checks work as in `research/platform-terms`.

Answer key verified on 2026-12-12 against Tom's Hardware citing SteamDB,
Game World Observer on Newzoo's final 2024 figures, WN Hub and Talkesport on
Alinea's estimates, Game World Observer on Steam Deck sales, and PC Gamer on
Valve as a private company.

v2: replaced v1's questions; v1 scored 1.00 on 5 of 5 trials for
claude-opus-5-5 (results/2026-12-12-research_market-sizing-*.json). v1 and
v2 results are not comparable.

Not measured: the quality of a written brief (structure, judgement,
recommendations). That needs a rubric or a person; see docs/design.md.
