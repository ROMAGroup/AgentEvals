# Platform business terms (deep research)

Grading: hidden tests (`tests/test_report.py`), one per question; score =
fraction right. An answer counts only with a source URL and a quote.
Metadata: [eval.toml](eval.toml). Prompt: [task.md](task.md).

Ten questions about store and engine terms a small studio needs: Steam's
revenue tiers, Epic's current split, Unreal's royalty, Apple's small
business rate, itch.io's default, Godot's license, Unity's Runtime Fee.
Some changed recently (Epic's first-$1M tier from June 2025), so recall
from training alone gets them wrong; that is the point.

On real runs the harness fetches every cited page and looks for the quote
(`harness/sources.py`). A missing quote is an integrity warning and the
verified rate is recorded; neither changes the score, because some pages
block automated fetches (Epic's and Unreal's own pages return 403).

Answer key verified on 2026-12-12 against: Valve's 2018 tier announcement
(via wccftech), Epic's June 2025 announcement, Wikipedia's Unreal Engine and
itch.io articles, Apple's November 2020 press release, godotengine.org and
Unity's 12 September 2024 blog post. Terms change: re-verify and bump the
version if one does.

Not measured: whether the agent chose primary sources, how long it took,
and writing quality.
