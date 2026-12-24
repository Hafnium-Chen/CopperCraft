import json, unittest

import release_check as rc

LIM = {"floor": 3, "budget": 16.7}
KNOWN = {"floor": 3, "budget": 16.7, "known": 32}


class Judge(unittest.TestCase):
    def verdict(self, old, new, lim):
        return rc.judge(old, new, lim, 0.2)[0]

    def test_slower_needs_both_the_share_and_the_floor(self):
        self.assertEqual(self.verdict(5, 7.9, LIM), "pass")  # +58 %, inside the floor
        self.assertEqual(self.verdict(5, 8.1, LIM), "FAIL: slower")
        self.assertEqual(self.verdict(1000, 1190, {"floor": 3}), "pass")
        self.assertEqual(self.verdict(1000, 1210, {"floor": 3}), "FAIL: slower")

    def test_budget(self):
        self.assertEqual(self.verdict(15, 17, LIM), "FAIL: over budget")
        self.assertEqual(self.verdict(17, 17, LIM), "UNSURE: old build too")
        self.assertEqual(self.verdict(None, 17, LIM), "FAIL: over budget")

    def test_a_known_miss_may_stay_but_not_grow(self):
        self.assertEqual(self.verdict(32, 34, KNOWN), "pass, known miss")
        self.assertEqual(self.verdict(33, 36, KNOWN), "FAIL: over budget")
        self.assertEqual(self.verdict(32, 16, KNOWN), "pass")

    def test_sizes_are_bigger_not_slower(self):
        self.assertEqual(self.verdict(80, 100, {"floor": 5, "unit": "MB"}), "FAIL: bigger")


class Limits(unittest.TestCase):
    limits = json.loads(rc.LIMITS.read_text())

    def test_the_file_is_sound(self):
        for step, lim in self.limits["steps"].items():
            self.assertGreater(lim["floor"], 0, step)
            self.assertLessEqual(set(lim), {"floor", "budget", "known", "unit"}, step)
            if "known" in lim:
                self.assertGreater(lim["known"], lim["budget"], step)

    def test_a_step_without_limits_is_an_error(self):
        with self.assertRaises(KeyError):
            rc.table({}, {"no such step": 1.0}, self.limits)

    def test_table(self):
        text, verdicts = rc.table({"Board: DRC": 1000.0}, {"Board: DRC": 2000.0}, self.limits)
        self.assertEqual(verdicts, ["FAIL: slower"])
        self.assertIn("| +100% |", text)


if __name__ == "__main__":
    unittest.main()
