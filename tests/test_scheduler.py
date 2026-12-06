import unittest
from unittest.mock import patch

from EnglishPractice import scheduler

class SchedulerTests(unittest.TestCase):
    def test_weighted_error_rate_uses_forgetting_curve_and_unseen_prior(self):
        with patch.object(scheduler, "load_config", return_value={"forgetting_half_life_days": 10, "unseen_prior": 3, "history_limit": 10, "recent_exclusion": 2}), \
             patch.object(scheduler, "SYMBOLS", [("A", "a"), ("B", "b")]), \
             patch.object(scheduler, "get_recent_attempts", side_effect=[[(0, 1000), (1, 1000 - 10 * 86400)], []]), \
             patch.object(scheduler, "get_recent_symbols", return_value=[]), \
             patch.object(scheduler, "get_mastery", return_value=0), \
             patch.object(scheduler.time, "time", return_value=1000):
            weights = scheduler.calculate_weights()
        self.assertAlmostEqual(weights["A"], 25 / 25.5)
        self.assertAlmostEqual(weights["B"], 1.0)

    def test_recent_exclusion_is_never_relaxed_when_all_symbols_excluded(self):
        with patch.object(scheduler, "calculate_weights", return_value={"A": 0, "B": 0}), \
             patch.object(scheduler, "SYMBOLS", [("A", "a"), ("B", "b")]):
            with self.assertRaisesRegex(RuntimeError, "覆盖了全部符号"):
                scheduler.choose_symbol()

if __name__ == "__main__":
    unittest.main()
