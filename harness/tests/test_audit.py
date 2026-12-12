"""Agent-infrastructure auditor, on made-up repos."""
import json
import tempfile
import unittest
from pathlib import Path

from harness import audit

WF = """name: ci
on:
  pull_request:
  push:
    branches: [main]
jobs:
  check:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v7
      - run: cargo test
  budget:
    uses: org/handbook/.github/workflows/ci-budget.yml@main
"""


class Repo:
    def __init__(self, files):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)
        for rel, text in files.items():
            p = self.root / rel
            p.parent.mkdir(parents=True, exist_ok=True)
            p.write_text(text)

    def __enter__(self):
        return self.root

    def __exit__(self, *a):
        self.tmp.cleanup()


def ids(rep):
    return sorted({f.id for f in rep.findings})


GOOD_AGENTS = "# R\n\n```sh\ncargo test\n```\nWhile working: `cargo test <name>` for one test.\n"


class TestAudit(unittest.TestCase):
    def test_clean_repo_scores_100(self):
        wf = WF.replace("    runs-on: ubuntu-latest\n",
                        "    runs-on: ubuntu-latest\n    timeout-minutes: 10\n")
        wf = wf.replace("jobs:", "concurrency:\n  group: x\njobs:")
        wf = wf.replace("      - run: cargo test", "      - uses: Swatinem/rust-cache@v2\n      - run: cargo test")
        with Repo({"AGENTS.md": GOOD_AGENTS, "CLAUDE.md": "@AGENTS.md\n",
                   "GEMINI.md": "<!-- x -->\n@./AGENTS.md\n", ".github/workflows/ci.yml": wf,
                   "server/Cargo.toml": ""}) as r:
            rep = audit.audit(r)
            self.assertEqual((rep.score, ids(rep)), (100, []))

    def test_missing_agents_md_fails(self):
        with Repo({"README.md": "hi"}) as r:
            rep = audit.audit(r)
            self.assertIn("agents-md", ids(rep))
            self.assertEqual(audit.cmd_audit.__name__, "cmd_audit")
            self.assertLess(rep.score, 100)

    def test_stub_must_import(self):
        with Repo({"AGENTS.md": GOOD_AGENTS, "CLAUDE.md": "Read AGENTS.md please\n"}) as r:
            msgs = [f.message for f in audit.audit(r).findings if f.id == "agent-stub"]
            self.assertTrue(any("CLAUDE.md doesn't import" in m for m in msgs))
            self.assertTrue(any("No GEMINI.md" in m for m in msgs))

    def test_full_suite_only_warns_fast_loop(self):
        with Repo({"AGENTS.md": "# R\n```sh\ncargo test\n```\n"}) as r:
            self.assertIn("fast-loop", ids(audit.audit(r)))

    def test_context_follows_mandatory_links_across_repos(self):
        big = "x" * 30_000 + "\n"
        with Repo({"Org/AGENTS.md": "Rules.\n" + big,
                   "Handbook/AGENTS.md": "| Doing anything | [sec](sec.md) |\n| Writing Rust | [rust](rust.md) |\n",
                   "Handbook/sec.md": "s" * 2000, "Handbook/rust.md": "r" * 50_000,
                   "Game/AGENTS.md": GOOD_AGENTS +
                   "Org context: read https://github.com/Org/Org/blob/main/AGENTS.md first.\n"
                   "How to work: https://github.com/Org/Handbook/blob/main/AGENTS.md\n"
                   "Also see [notes](notes.md) sometime.\n",
                   "Game/notes.md": "n" * 50_000}) as root:
            rep = audit.audit(root / "Game", org_root=root)
            files = {p for p, _ in rep.metrics["context_largest"]}
            self.assertIn("Org/AGENTS.md", files)
            self.assertIn("Handbook/sec.md", files)
            # Conditional table rows and casual links are not always-read.
            self.assertNotIn("Handbook/rust.md", files)
            self.assertNotIn("notes.md", files)
            self.assertEqual(rep.metrics["context_files"], 4)
            self.assertNotIn("context-load", ids(rep))

    def test_context_over_budget(self):
        with Repo({"AGENTS.md": GOOD_AGENTS + "Read [all](all.md) first.\n",
                   "all.md": "a" * (audit.CONTEXT_FAIL + 1)}) as r:
            f = [f for f in audit.audit(r).findings if f.id == "context-load"]
            self.assertEqual(f[0].severity, "fail")

    def test_duplicate_rule_across_always_read_files(self):
        rule = "Always use squash and merge, never a merge commit or a rebase merge, ever."
        with Repo({"AGENTS.md": GOOD_AGENTS + rule + "\nRead [h](h.md) first.\n",
                   "h.md": "# H\n" + rule + "\n"}) as r:
            self.assertIn("duplicate-rule", ids(audit.audit(r)))

    def test_placeholders_but_not_owner_todos_or_code(self):
        with Repo({"AGENTS.md": GOOD_AGENTS + "| TODO | TODO |\nTODO(lead): decide.\n"
                   "Write `Affects: <Repo>` in the PR.\n```\n<Repo name>\n```\n"}) as r:
            msgs = [f.message for f in audit.audit(r).findings if f.id == "placeholder"]
            self.assertEqual(len(msgs), 1, msgs)
            self.assertIn("TODO | TODO", msgs[0])

    def test_broken_links(self):
        with Repo({"AGENTS.md": GOOD_AGENTS + "[a](docs/a.md) [b](docs/missing.md) [w](https://x.example)\n",
                   "docs/a.md": "a"}) as r:
            rep = audit.audit(r)
            self.assertEqual(rep.metrics["broken_links"], 1)

    def test_heavy_hook_and_open_permissions(self):
        settings = {"hooks": {"PostToolUse": [{"hooks": [{"type": "command", "command": "cargo test"}]}]},
                    "permissions": {"allow": ["Bash(*)"]}}
        with Repo({"AGENTS.md": GOOD_AGENTS, ".claude/settings.json": json.dumps(settings)}) as r:
            got = ids(audit.audit(r))
            self.assertIn("hooks", got)
            self.assertIn("permissions", got)

    def test_ci_findings_and_fix(self):
        with Repo({"AGENTS.md": GOOD_AGENTS, ".github/workflows/ci.yml": WF, "Cargo.toml": ""}) as r:
            before = ids(audit.audit(r))
            for i in ("ci-timeout", "ci-concurrency", "ci-cache", "agent-stub"):
                self.assertIn(i, before)
            done = audit.fix(r, None)
            self.assertEqual(len(done), 3)
            after = audit.audit(r)
            self.assertEqual(ids(after), ["ci-cache"])
            text = (r / ".github/workflows/ci.yml").read_text()
            # Reusable-workflow jobs can't take timeout-minutes.
            self.assertEqual(text.count("timeout-minutes: 10"), 1)
            self.assertIn("cancel-in-progress", text)
            # Fixing twice changes nothing.
            self.assertEqual(audit.fix(r, None), [])

    def test_init_builds_a_setup_that_passes_and_never_overwrites(self):
        with Repo({"Cargo.toml": "[package]\nname='g'\n", "AGENTS.md": "# Mine\n"}) as r:
            made = audit.init(r)
            self.assertNotIn("AGENTS.md", made)
            self.assertEqual((r / "AGENTS.md").read_text(), "# Mine\n")
        with Repo({"Cargo.toml": "[package]\nname='g'\n"}) as r:
            made = audit.init(r)
            self.assertEqual(sorted(made), [".github/workflows/check.yml", "AGENTS.md",
                                            "CLAUDE.md", "GEMINI.md"])
            got = ids(audit.audit(r))
            # Only the parts a person must fill in remain.
            self.assertEqual(got, ["placeholder"])
            self.assertIn("cargo test <name>", (r / "AGENTS.md").read_text())

    def test_doc_accuracy(self):
        agents = GOOD_AGENTS + ("See `src/real.rs`, `src/gone.rs`, `docs/`, route `/v1`, repo "
                                "`Org/Thing`, format `roma.thing/1`, impeccable's `SKILL.md`, then its `reference/x.md`.\n"
                                "Read the tool's notes, then its\n`reference/y.md` (its `ref/a.md`\n"
                                "and `ref/b.md`).\nAlso\n`src/gone2.rs`.\n"
                                "Run `npm run check` and `npm run missing`, `cargo xtask check`, "
                                "`python3 -m harness check`.\n")
        with Repo({"AGENTS.md": agents, "src/real.rs": "", "docs/a.md": "",
                   "web/package.json": '{"scripts": {"check": "tsc"}}'}) as r:
            msgs = sorted(f.message for f in audit.audit(r).findings if f.id == "doc-accuracy")
            names = [m.split("`")[1] for m in msgs]
            self.assertEqual(names, ["cargo xtask", "npm run missing", "python3 -m harness",
                                     "src/gone.rs", "src/gone2.rs"])

    def test_ci_parity(self):
        wf = WF.replace("      - run: cargo test", "      - run: |\n          cargo test\n"
                        "          cargo deny check && echo done\n      - run: npm audit --omit=dev")
        with Repo({"AGENTS.md": GOOD_AGENTS, ".github/workflows/ci.yml": wf}) as r:
            msgs = [f.message for f in audit.audit(r).findings if f.id == "ci-parity"]
            self.assertEqual(sorted(m.split("`")[1] for m in msgs), ["cargo deny", "npm audit"])

    def test_ci_parity_sees_inline_on_pr_workflows(self):
        # `on: [push, pull_request]` runs on PRs too, as check_ci knows (ON_PR).
        for on in ("on: [push, pull_request]", "on: pull_request"):
            wf = WF.replace("on:\n  pull_request:\n  push:\n    branches: [main]", on)
            wf = wf.replace("      - run: cargo test", "      - run: cargo deny check")
            with self.subTest(on=on), Repo({"AGENTS.md": GOOD_AGENTS,
                                            ".github/workflows/ci.yml": wf}) as r:
                msgs = [f.message for f in audit.audit(r).findings if f.id == "ci-parity"]
                self.assertEqual([m.split("`")[1] for m in msgs], ["cargo deny"])

    def test_bare_url_drops_trailing_punctuation(self):
        got = audit.links("How to work: follow https://github.com/O/R/blob/main/AGENTS.md, then go.")
        self.assertEqual(got[0][1], "https://github.com/O/R/blob/main/AGENTS.md")

    def test_command_head(self):
        self.assertEqual(audit.command_head("python3 -m harness check --all"), "python3 -m harness check")
        self.assertEqual(audit.command_head("npm run build"), "npm run build")
        self.assertEqual(audit.command_head("RUSTFLAGS=x cargo test -p a"), "cargo test")
        self.assertIsNone(audit.command_head("echo hi"))
        self.assertEqual(audit.command_head("./scripts/x.sh a"), "./scripts/x.sh")

    def test_stale_repo_links(self):
        with Repo({"Org/AGENTS.md": "x", "Game/AGENTS.md": GOOD_AGENTS +
                   "Org: read https://github.com/Org/Org/blob/main/AGENTS.md first.\n",
                   "Game/docs/a.md": "See https://github.com/Org/OldPlatform for history.\n"}) as root:
            msgs = [f.message for f in audit.audit(root / "Game", root).findings if f.id == "stale-repo"]
            self.assertEqual(len(msgs), 1)
            self.assertIn("OldPlatform", msgs[0])

    def test_stale_repo_link_ending_a_sentence(self):
        # "...see https://github.com/Org/Org." names Org, not a repo "Org.".
        with Repo({"Org/AGENTS.md": "x", "Game/AGENTS.md": GOOD_AGENTS +
                   "Org: read https://github.com/Org/Org/blob/main/AGENTS.md first.\n",
                   "Game/docs/a.md": "Rules live in https://github.com/Org/Org.\n"
                   "Clone https://github.com/Org/Game.git, then build.\n"}) as root:
            msgs = [f.message for f in audit.audit(root / "Game", root).findings if f.id == "stale-repo"]
            self.assertEqual(msgs, [])

    def test_no_ci_warns(self):
        with Repo({"AGENTS.md": GOOD_AGENTS}) as r:
            self.assertIn("ci", ids(audit.audit(r)))


    def test_inline_on_pr_workflows_are_checked(self):
        # `on: [push, pull_request]` and `on: pull_request` run on PRs too.
        for on in ("on: [push, pull_request]", "on: pull_request", 'on: ["pull_request"]'):
            wf = WF.replace("on:\n  pull_request:\n  push:\n    branches: [main]", on)
            with self.subTest(on=on), Repo({"AGENTS.md": GOOD_AGENTS, ".github/workflows/ci.yml": wf}) as r:
                found = ids(audit.audit(r))
                self.assertIn("ci-timeout", found)
                self.assertIn("ci-concurrency", found)
                audit.fix(r, None)
                self.assertIn("timeout-minutes: 10", (r / ".github/workflows/ci.yml").read_text())


if __name__ == "__main__":
    unittest.main()
