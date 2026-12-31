import random
import unittest

from limits import FRAME
from report import FINE, RED, UNPROVEN, compared
from stats import FEWEST_BLOCKS, Block, blocks_needed, compare, interval


def blocks(count, slower=1.0, noise=0.003, seed=1, warming=0.0):
    """Прогоны с известной правдой: новая медленнее в `slower` раз, а машина греется на `warming` за прогон."""
    chance = random.Random(seed)
    made, number = [], 0
    for _ in range(count):
        values = []
        for factor in (1.0, slower, slower, 1.0):
            values.append(10 * factor * chance.gauss(1, noise) * (1 + warming * number))
            number += 1
        made.append(Block((values[0], values[3]), (values[1], values[2])))
    return made


def verdict(own):
    return compared("frame", "кадр", "мс", compare(own), FRAME).verdict


class Stats(unittest.TestCase):
    def test_the_same_program_has_no_difference(self):
        told = compare(blocks(FEWEST_BLOCKS))
        self.assertFalse(told.is_seen)
        self.assertEqual(verdict(blocks(FEWEST_BLOCKS)), FINE)

    def test_three_percent_are_seen_and_named(self):
        own = blocks(FEWEST_BLOCKS, slower=1.03)
        told = compare(own)
        self.assertTrue(told.is_seen)
        self.assertAlmostEqual(told.change.middle, 3, delta=0.5)
        self.assertEqual(verdict(own), RED)

    def test_noise_above_the_goal_proves_nothing(self):
        noisy = blocks(FEWEST_BLOCKS, noise=0.04)
        row = compared("frame", "кадр", "мс", compare(noisy), FRAME)
        self.assertEqual(row.verdict, UNPROVEN)
        self.assertIn("четвёрок", row.note)
        self.assertGreater(blocks_needed(compare(noisy), FRAME.percent), FEWEST_BLOCKS)

    def test_a_base_that_differs_from_itself_proves_nothing(self):
        """Средние сошлись до сотой, но сама база от прогона к прогону гуляет на десятую часть: сошлись они случайно."""
        own = [Block((10 - drift, 10 + drift), (10.0, 10.0)) for drift in (0.5, -0.4, 0.3, -0.5, 0.4, -0.3)]
        told = compare(own)
        self.assertLess(told.change.doubt, 0.1)
        self.assertGreater(told.noise, FRAME.percent)
        self.assertEqual(verdict(own), UNPROVEN)

    def test_a_large_loss_is_red_even_in_noise(self):
        self.assertEqual(verdict(blocks(FEWEST_BLOCKS, slower=1.4, noise=0.04)), RED)

    def test_warming_is_shared_by_both(self):
        """Машина греется на полпроцента за прогон: по одному прогону каждой это выглядело бы разницей."""
        told = compare(blocks(FEWEST_BLOCKS, noise=0.0005, warming=0.005))
        self.assertLess(abs(told.change.middle), 0.1)

    def test_one_stumble_does_not_spoil_a_long_run(self):
        own = blocks(12)
        own[4] = Block(own[4].base, (own[4].new[0] * 3, own[4].new[1]))
        self.assertEqual(verdict(own), FINE)

    def test_few_blocks_say_nothing(self):
        self.assertIsNone(interval([1.0] * (FEWEST_BLOCKS - 1)))
        self.assertEqual(verdict(blocks(FEWEST_BLOCKS - 1)), UNPROVEN)

    def test_the_interval_is_as_sure_as_it_says(self):
        """Из четырёхсот замеров с известной правдой промежуток мимо неё — не чаще, чем обещано."""
        for count in (6, 9, 14):
            missed = 0
            for seed in range(400):
                chance = random.Random(f"{count}-{seed}")
                sure = interval([chance.gauss(2, 1) for _ in range(count)])
                missed += not sure.low <= 2 <= sure.high
            self.assertLess(missed / 400, 0.075, count)

    def test_nobody_counts_percents_of_nothing(self):
        with self.assertRaises(ValueError):
            compare([Block((0.0, 0.0), (1.0, 1.0))] * 6)


if __name__ == "__main__":
    unittest.main()
