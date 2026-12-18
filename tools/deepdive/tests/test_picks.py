import unittest

import helpers  # noqa: F401  (puts the toolkit on sys.path)

from deepdive.picks import carry_picks


class CarryPicksTest(unittest.TestCase):
    def test_a_replan_keeps_picked_and_library_pictures_it_no_longer_names(self):
        old = [{"id": "a", "status": "picked", "pick": 3}, {"id": "b", "status": "todo"}, {"id": "c", "status": "picked", "pick": 9},
               {"id": "lib", "status": "picked", "from_library": "pl_office"}, {"id": "d", "from_library": "x"}]
        new = [{"id": "a", "status": "picked", "pick": 3}, {"id": "e", "status": "todo"}]
        entries, kept = carry_picks(old, new)
        self.assertEqual(kept, ["c", "lib", "d"])
        self.assertEqual([e["id"] for e in entries], ["a", "e", "c", "lib", "d"])
        self.assertIs(entries[2], old[2])   # carried over unchanged

    def test_nothing_to_keep(self):
        self.assertEqual(carry_picks([{"id": "b", "status": "todo"}], []), ([], []))


if __name__ == "__main__":
    unittest.main()
