"""Цена наблюдения: одна сборка, журнал выключен и включён. Чередует уровни сам пример `journal_cost`, здесь его слова судят."""
import json

import limits
from probe import Unmeasured, run
from report import Section, compared, measured
from stats import Comparison, Interval, interval

# Уровень `off` — то, с чем сравнивают. Телеметрии без журнала в программе не бывает: её уровень включает и события.
_STATES = {
    "events": ("журнал", limits.OBSERVED),
    "telemetry": ("журнал и телеметрия вместе", limits.OBSERVED),
    "capture": ("глубокий захват наготове", None),
}
_WORKERS = {
    "picture_us": "картинка, процессор",
    "sound_us": "звук, процессор",
    "card_us": "видеокарта",
    "frame_us": "кадр целиком, p50",
    "frame_tail_us": "кадр целиком, p99",
}


def measure(example, home, one_run):
    done = run([example, "--json"], home.environment(), one_run)
    lines = [line for line in done.output.splitlines() if line.startswith("{")]
    if len(lines) != 1:
        raise Unmeasured("journal_cost не ответил JSON")
    return Section("цена наблюдения", rows(json.loads(lines[0])))


def rows(told):
    """Все числа — в процентах времени кадра: столько отнимает наблюдение у того, что должно успеть к показу."""
    share = 100 / told["frame_us"]
    states = told["states"]
    seen = []
    for state, (what, limit) in _STATES.items():
        for worker, words in _WORKERS.items():
            quiet, busy = states["off"][worker], states[state][worker]
            if not quiet or not busy:
                continue
            extra = [(own - other) * share for own, other in zip(busy, quiet)]
            seen.append(_row(f"{state}.{worker}", f"{what}: {words}", quiet, busy, extra, share, limit))
        # Телеметрию отдельно от журнала не включить, поэтому её доля выведена.
        if state == "telemetry":
            for worker, words in _WORKERS.items():
                both, events = states["telemetry"][worker], states["events"][worker]
                if both and events:
                    extra = [(own - other) * share for own, other in zip(both, events)]
                    row = _row(f"telemetry_alone.{worker}", f"телеметрия сверх журнала: {words}", events, both, extra, share, limit)
                    row.known = "выведено"
                    seen.append(row)
    for state, records in (("events", "журнал"), ("telemetry", "журнал и телеметрия")):
        values = sorted(states[state]["records"])
        value = Interval(values[0], values[len(values) // 2], values[-1])
        seen.append(measured(f"{state}.records", f"{records}: записей на кадр", "", value))
    for level, cost in told["mark_ns"].items():
        words = "выключенная" if level == "off" else "включённая"
        seen.append(measured(f"mark.{level}", f"одна метка, {words}", "нс", Interval(cost, cost, cost)))
    return seen


def _row(key, what, quiet, busy, extra, share, limit):
    # Насколько сама тишина отличается от себя же: соседние круги.
    selves = [(one - other) * share for one, other in zip(quiet[1::2], quiet[::2])]
    noise = interval(selves)
    comparison = Comparison(
        base=_middle(quiet),
        new=_middle(busy),
        change=interval(extra),
        noise=noise.doubt if noise else None,
        blocks=len(extra),
        is_share=False,
    )
    ceiling = limit and limits.Ceiling(limit.percent, limit.why)
    row = compared(key, what, "мкс", comparison, ceiling)
    row.change_unit = "% кадра"
    if ceiling:
        row.limit = f"≤ +{limit.percent:g} % кадра"
    return row


def _middle(values):
    return sorted(values)[len(values) // 2]
