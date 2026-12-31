"""Покой: проект открыт, никто ничего не делает. Сколько стоит сама служба, её дверь и клиенты, которые молчат."""
import time
from dataclasses import dataclass

import limits
from guest import Guest, Service, let_in
from probe import watch
from report import MEASURED, Section, measured, unknown
from stats import FEWEST_BLOCKS, Interval, interval

CONNECTORS_NAME = "Budgets idle"


@dataclass(frozen=True)
class State:
    key: str
    what: str
    door: bool
    guests: int


# Первое состояние — то, с чем сравнивают остальные: программам войти некуда.
STATES = (
    State("closed", "дверь закрыта", door=False, guests=0),
    State("empty", "дверь открыта, никого нет", door=True, guests=0),
    State("one", "один клиент молчит", door=True, guests=1),
    State("five", "пять клиентов молчат", door=True, guests=5),
)
_NUMBERS = (
    ("processor_ms", "процессор", "мс/с", limits.IDLE_WORK),
    ("wakes", "пробуждения", "1/с", limits.SLEEPING),
    ("card_ms", "видеокарта", "мс/с", limits.IDLE_WORK),
    ("memory_mb", "память", "МБ", None),
)


@dataclass(frozen=True)
class Quiet:
    # Столько ждут, пока программа допишет и уснёт после открытия.
    settling: float = 5.0
    watched: float = 20.0
    rounds: int = FEWEST_BLOCKS


def measure(program, home, project, quiet, clock):
    """Состояния идут по кругу, и начинает каждый раз новое: нагрев достаётся всем поровну."""
    environment = home.environment()
    settings = home.folder / "workspace.toml"
    connector, secret = let_in(program, environment, settings, CONNECTORS_NAME)
    seen = {state.key: [] for state in STATES}
    for turn in range(quiet.rounds):
        if turn and not clock.has_time():
            break
        for place in range(len(STATES)):
            state = STATES[(turn + place) % len(STATES)]
            with Service(program, environment, settings, project, state.door) as service:
                guests = [Guest(service.address, connector, secret, f"Idle {number}") for number in range(state.guests)]
                for guest in guests:
                    guest.listen()
                time.sleep(quiet.settling)
                seen[state.key].append(watch(service.pid, quiet.watched))
                for guest in guests:
                    guest.close()
    return Section(f"покой, по {quiet.watched:.0f} с", rows(seen))


def rows(seen):
    """Закрытая дверь показана как есть, а у остальных — сколько они прибавили к ней в том же круге."""
    told = []
    for name, what, unit, ceiling in _NUMBERS:
        base = [getattr(own, name) for own in seen[STATES[0].key]]
        if any(value is None for value in base):
            told.append(unknown(f"idle_{name}", what, "узла видеокарты в /dev/dri не видно"))
            continue
        told.append(measured(f"idle_{name}.closed", f"{what}: {STATES[0].what}", unit, _whole(base)))
        for state in STATES[1:]:
            extra = [getattr(own, name) - before for own, before in zip(seen[state.key], base)]
            key, words = f"idle_{name}.{state.key}", f"{what}: {state.what}, прибавка"
            sure = interval(extra)
            if sure is None and ceiling:
                row = measured(key, words, unit, _whole(extra), note=f"мало кругов: нужно {FEWEST_BLOCKS}", known=MEASURED)
                row.verdict = "не доказано"
            else:
                row = measured(key, words, unit, sure or _whole(extra), ceiling)
            told.append(row)
    return told


def _whole(values):
    ordered = sorted(values)
    return Interval(ordered[0], ordered[len(ordered) // 2], ordered[-1])
