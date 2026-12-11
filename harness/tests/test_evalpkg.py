import unittest

from harness import evalpkg


class TestEvalPackages(unittest.TestCase):
    def test_every_eval_loads(self):
        ids = evalpkg.all_ids()
        self.assertGreater(len(ids), 0)
        for eid in ids:
            ev = evalpkg.load(eid)
            self.assertIn(ev.language, ("rust", "python"))
            self.assertTrue(ev.prompt.strip())

    def test_ids_use_forward_slashes(self):
        # On Windows, str(Path) gave "engine\\x", which failed eval.toml's id
        # check and broke every harness command there.
        for eid in evalpkg.all_ids():
            self.assertNotIn("\\", eid)
            self.assertEqual(eid.count("/"), 1)

    def test_template_is_not_an_eval(self):
        self.assertFalse(any(i.startswith("_") for i in evalpkg.all_ids()))


if __name__ == "__main__":
    unittest.main()
