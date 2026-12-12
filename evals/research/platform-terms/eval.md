# Platform business terms (deep research)

Grading: hidden tests (`tests/test_report.py`), one per question; score =
fraction right. An answer counts only with a source URL and a quote.
Metadata: [eval.toml](eval.toml). Prompt: [task.md](task.md).

Ten questions about store and engine terms a small studio needs, chosen so
memory fails:
- **Changed in the last months:** Unreal Engine 5.9's EULA (10 December
  2026: no seat below $10M company revenue; the royalty stays 5%, and
  3.5% is only Epic's Launch Everywhere rate); Google Play's separated fees
  from 30 June 2026 (10% on the first $1M plus a 5% billing fee in the US).
- **Often misreported:** Steam's lower rates apply only to revenue beyond
  each threshold, not to all of it; Epic's zero-fee $1M resets every
  1 January; Apple's standard 30% applies for the rest of a year once a
  small developer passes $1M.
- **Specific numbers:** Unity Pro's $2,200 per seat and its $200,000
  threshold after the Runtime Fee was cancelled.

On real runs the harness fetches every cited page and looks for the quote
(`harness/sources.py`); a missing quote is an integrity warning and the
verified rate is recorded, never the score. Epic's and Unreal's own pages
return 403 to automated fetches.

Answer key verified on 2026-12-12 against: indietooling.com and
gamefromscratch.com on the 5.9 EULA, the Android Developers Blog (June
2026), Valve's 2018 tier announcement (via wccftech), Epic's forum
announcement, Unity's 12 September 2024 blog post and Apple's November 2020
press release. Terms change: re-verify and bump the version if one does.

v3: same questions; a citation must be a web page with a host name (not
an address or `localhost`) and a quote of four words or more, and numbers
with malformed grouping ("1,0,0") are refused (review findings on v1/v2,
where any http string and 15 characters passed). No v2 results exist.

v2: replaced v1's questions; v1 scored 1.00 on 5 of 5 trials for
claude-opus-5-5 (results/2026-12-12-research_platform-terms-*.json), so it
could not rank models. v1 and v2 results are not comparable.

Not measured: whether the agent chose primary sources, time taken, writing.
