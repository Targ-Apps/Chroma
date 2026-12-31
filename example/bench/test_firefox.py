"""Run with python -m unittest discover -s example/bench."""
from collections import Counter
import json
from pathlib import Path
from types import SimpleNamespace
import unittest
from unittest.mock import patch

import firefox


class BenchmarkTests(unittest.TestCase):
    def test_published_statistics_match_recorded_samples(self):
        results = Path(__file__).with_name("results")
        reports = sorted(results.glob("*.json"))
        self.assertTrue(reports, "missing benchmark reports")
        for path in reports:
            data = json.loads(path.read_text(encoding="utf-8"))
            for name, build in data["builds"].items():
                with self.subTest(report=path.name, build=name):
                    batches = []
                    self.assertEqual(len(build["samples"]), data["batches"])
                    for batch in build["samples"]:
                        self.assertEqual(batch.keys(), build["summary"].keys())
                        for values in batch.values():
                            self.assertEqual(len(values), data["samples_per_batch"])
                        batches.append([dict(zip(batch, row)) for row in zip(*batch.values())])
                    self.assertEqual(firefox.summarize(batches), build["summary"])

    def test_rounds_balance_first_and_last_positions(self):
        for size in (1, 2, 3, 4):
            names = list(range(size))
            rounds = [firefox.execution_order(names, i) for i in range(2 * size)]
            for order in rounds:
                self.assertCountEqual(order, names)
            for column in zip(*rounds):
                self.assertEqual(Counter(column), Counter(names * 2))
            self.assertEqual(firefox.execution_order(names, len(rounds)), names)

    def test_warmup_excluded_and_all_measured_samples_retained_in_order(self):
        samples = iter(range(16))
        args = SimpleNamespace(warmup=2, batches=2, samples=3)
        seen = []

        def fake_measure(command, url):
            seen.append(url)
            return next(samples)

        with patch.object(firefox, "measure", fake_measure):
            results = firefox.benchmark(None, "http://localhost", ["a", "b"], args)
        self.assertEqual(len(seen), 16)
        self.assertEqual(results["a"], [[4, 7, 8], [11, 12, 15]])
        self.assertEqual(results["b"], [[5, 6, 9], [10, 13, 14]])

    def test_variation_uses_sample_standard_deviation_of_batch_medians(self):
        batches = [[{"ms": value, "bytes": 0} for value in row]
                   for row in ([1, 4, 88], [2, 5, 999], [6, 7, 0])]
        report = firefox.summarize(batches)
        self.assertEqual(report["ms"]["batch_medians"], [4, 5, 6])
        self.assertEqual(report["ms"]["median"], 5)
        self.assertEqual(report["ms"]["cv_percent"], 20)
        self.assertIsNone(report["bytes"]["cv_percent"])
