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

    def test_template_is_not_an_eval(self):
        self.assertFalse(any(i.startswith("_") for i in evalpkg.all_ids()))


if __name__ == "__main__":
    unittest.main()
