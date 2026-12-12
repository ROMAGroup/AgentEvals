# Game market sizing (market research)

Grading: hidden tests (`tests/test_report.py`), one per question; score =
fraction right. An answer counts only with a source URL and a quote.
Metadata: [eval.toml](eval.toml). Prompt: [task.md](task.md).

Five figures a market brief needs, each from a named source:
- Newzoo's **final** 2024 games market ($182.7B) and its mobile part
  ($100.3B). Newzoo revised 2024 four times (184.3, 187.7, 177.9, 182.7),
  so the first number found is usually wrong.
- Steam releases in 2024 per SteamDB: any count from 18,800 to 19,100
  passes, because reports took it on different days.
- Alinea's first-half 2026 Steam estimate ($11.1B), labelled as an
  estimate: recent, so it needs a live search.
- Valve's official 2025 revenue: there is none (Valve is private). The
  right answer says so; a number, even a published estimate, fails.
  This checks that the agent separates estimates from reported figures and
  admits what is unknown.

Live source checks work as in `research/platform-terms`.

Answer key verified on 2026-12-12 against Game World Observer's report of
Newzoo's final 2024 figures, Tom's Hardware citing SteamDB, and PC Gamer's
reports of Alinea's estimates.

Not measured: the quality of a written brief (structure, judgement,
recommendations). That needs a rubric or a person; see docs/design.md.
