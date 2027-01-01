"""Покой: проект открыт, никто ничего не делает. Сколько стоит сама служба, её дверь и клиенты, которые молчат."""
import time
from dataclasses import dataclass

import limits
from guest import Guest, Service, let_in
from probe import watch
from report import Section, repeated, told_awake, unknown
from stats import FEWEST_BLOCKS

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
    found = []
    for name, what, unit, ceiling in _NUMBERS:
        base = [getattr(own, name) for own in seen[STATES[0].key]]
        if any(value is None for value in base):
            found.append(unknown(f"idle_{name}", what, "узла видеокарты в /dev/dri не видно"))
            continue
        whole, offenders = (limits.AWAKE, told_awake([own.awake for own in seen[STATES[0].key]])) if name == "wakes" else (None, "")
        found.append(repeated(f"idle_{name}.closed", f"{what}: {STATES[0].what}", unit, base, whole, offenders))
        for state in STATES[1:]:
            extra = [getattr(own, name) - before for own, before in zip(seen[state.key], base)]
            key, words = f"idle_{name}.{state.key}", f"{what}: {state.what}, прибавка"
            found.append(repeated(key, words, unit, extra, ceiling))
    return found
