"""Что значит разница двух сборок, когда каждая мерилась по многу раз.

Прогоны идут четвёрками A B B A, чтобы нагрев и соседи по машине доставались обеим сборкам поровну. Внутри четвёрки две базы
сравнивают и друг с другом: это разброс самой базы. О разнице говорят промежутком, а не одним числом: в нём она лежит с
вероятностью 95 %. Промежуток считают по Уилкоксону: он не требует, чтобы ошибки замера были «нормальными», и одна заминка его не портит.
"""
from dataclasses import dataclass
from itertools import combinations_with_replacement
from math import ceil
from statistics import mean, median

CONFIDENCE = 0.95
# Меньше шести четвёрок промежутка с такой уверенностью не дают, сколько ни считай.
FEWEST_BLOCKS = 6


@dataclass(frozen=True)
class Interval:
    low: float
    middle: float
    high: float

    @property
    def doubt(self):
        """На сколько мы можем ошибаться в каждую сторону."""
        return (self.high - self.low) / 2


def _most_trimmed(count):
    """Сколько крайних средних можно отбросить с каждой стороны, чтобы уверенность осталась."""
    # Сколькими способами знаки рангов 1…count дают каждую сумму.
    ways = [1]
    for rank in range(1, count + 1):
        longer = ways + [0] * rank
        for total, number in enumerate(ways):
            longer[total + rank] += number
        ways = longer
    allowed = (1 - CONFIDENCE) / 2 * 2**count
    trimmed, reached = -1, 0
    for number in ways:
        reached += number
        if reached > allowed:
            return trimmed
        trimmed += 1
    return trimmed


def interval(values):
    """Промежуток для середины. `None` — значений мало, и сказать нечего."""
    if len(values) < FEWEST_BLOCKS:
        return None
    averages = sorted((one + other) / 2 for one, other in combinations_with_replacement(values, 2))
    trimmed = _most_trimmed(len(values))
    return Interval(averages[trimmed], median(averages), averages[-1 - trimmed])


def spread_of(values):
    """Промежуток, а когда значений для него мало — от края до края."""
    ordered = sorted(values)
    return interval(values) or Interval(ordered[0], median(ordered), ordered[-1])


@dataclass(frozen=True)
class Block:
    """Четыре прогона подряд: база, новая, новая, база. Порядок бывает и обратный, пары от этого не меняются."""

    base: tuple[float, float]
    new: tuple[float, float]


@dataclass(frozen=True)
class Comparison:
    base: float
    new: float
    # Разница и разброс базы: оба в одних единицах, процентах или как есть.
    change: Interval | None
    noise: float | None
    blocks: int
    # В процентах ли базы разница и разброс.
    is_share: bool = True

    @property
    def is_seen(self):
        """Доказано ли, что разница есть."""
        return self.change is not None and not self.change.low <= 0 <= self.change.high


def compare(blocks, is_share=True):
    """`is_share` — считать разницу в процентах базы, а не в её единицах."""

    def scale(block):
        return 100 / mean(block.base) if is_share else 1

    if is_share and any(mean(block.base) <= 0 for block in blocks):
        raise ValueError("от нуля процентов не считают")
    changes = [(mean(block.new) - mean(block.base)) * scale(block) for block in blocks]
    selves = [(block.base[1] - block.base[0]) * scale(block) for block in blocks]
    noise = interval(selves)
    return Comparison(
        base=median(value for block in blocks for value in block.base),
        new=median(value for block in blocks for value in block.new),
        change=interval(changes),
        noise=noise and noise.doubt,
        blocks=len(blocks),
        is_share=is_share,
    )


def blocks_needed(comparison, limit):
    """Сколько четвёрок нужно, чтобы разброс стал меньше предела: ошибка убывает как корень из их числа."""
    doubt = max(comparison.change.doubt, comparison.noise)
    return max(comparison.blocks + 1, ceil(comparison.blocks * (doubt / limit) ** 2))
