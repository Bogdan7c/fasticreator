"""Несколько клиентов правят один проект: сколько ждёт ответа каждый, когда остальные тоже работают."""
import threading
from itertools import count

import limits
from guest import MAIN, Guest, Service, let_in
from probe import Unmeasured
from report import UNPROVEN, Section, measured
from stats import FEWEST_BLOCKS, Interval, interval

SIZES = (1, 2, 5)
EDITS = 150
# Человек тянет ползунок шестьдесят раз в секунду, и это уже предел: чаще программы просят редко.
STEP = 1 / 60
# Секунд монтажа на одного клиента.
SEAT = 100


def _work(guest, seat, name, edits, waits, step):
    """Ставит метку, читает метки, снимает свою правку. Место у каждого своё: две метки на одном кадре не живут. Ждут только ответы: паузу между просьбами в счёт не берут."""
    revision = guest.ask("situation")[0]["situation"]["revision"]
    pause = threading.Event()
    for number in range(edits):
        command = {"op": "marker.add", "input": {"at": f"{seat * SEAT + number % SEAT}s"}}
        edit = {"operation": f"{name}-{number}", "place": MAIN, "expected": revision, "commands": [command]}
        answer, waited = guest.ask("edit", **edit)
        revision = answer["receipt"]["revision"]
        waits["edit"].append(waited)
        waits["read"].append(guest.ask("read", query="marker.list", place=MAIN, page={"most": 50})[1])
        undo = {"operation": f"{name}-{number}-back", "variant": MAIN["variant"], "expected": revision}
        answer, waited = guest.ask("undo", **undo)
        revision = answer["receipt"]["revision"]
        waits["undo"].append(waited)
        pause.wait(step)


def _round(service, door, size, names, edits, step):
    """Все работают разом. Отдаёт ожидания каждого, сложенные вместе."""
    guests = [Guest(service.address, *door, f"Crowd {number}") for number in range(size)]
    waits, troubles = {"edit": [], "read": [], "undo": []}, []

    def work(seat, guest):
        own = {name: [] for name in waits}
        try:
            _work(guest, seat, f"budgets-{next(names)}", edits, own, step)
        except (Unmeasured, OSError, KeyError) as trouble:
            troubles.append(trouble)
        for name, values in own.items():
            waits[name] += values

    threads = [threading.Thread(target=work, args=own) for own in enumerate(guests)]
    for thread in threads:
        thread.start()
    for thread in threads:
        thread.join()
    for guest in guests:
        guest.close()
    if troubles:
        raise Unmeasured(f"клиентов {size}: {troubles[0]}")
    return waits


def tail(values, share):
    ordered = sorted(values)
    return ordered[round((len(ordered) - 1) * share)]


def measure(program, home, scene, clock, rounds=FEWEST_BLOCKS, edits=EDITS, step=STEP):
    environment = home.environment()
    settings = home.folder / "workspace.toml"
    door = let_in(program, environment, settings, "Budgets crowd")
    seen, names = {size: [] for size in SIZES}, count()
    with Service(program, environment, settings, scene.file, door=True) as service:
        # Первый круг греет и в счёт не идёт.
        _round(service, door, SIZES[-1], names, edits // 5 + 1, step)
        for turn in range(rounds):
            if turn and not clock.has_time():
                break
            for place in range(len(SIZES)):
                size = SIZES[(turn + place) % len(SIZES)]
                seen[size].append(_round(service, door, size, names, edits, step))
    return Section(f"клиенты правят разом: {scene.what}", rows(seen))


def rows(seen):
    told = []
    for name, what in (("edit", "правка"), ("read", "чтение"), ("undo", "отмена")):
        for size, rounds in seen.items():
            for part, share in (("p50", 0.5), ("p95", 0.95), ("p99", 0.99), ("max", 1.0)):
                values = [tail(waits[name], share) for waits in rounds]
                ordered = sorted(values)
                sure = interval(values)
                value = sure or Interval(ordered[0], ordered[len(ordered) // 2], ordered[-1])
                ceiling = limits.CROWD if part == "p99" else None
                words = f"{what}, клиентов {size}, {'худшее' if part == 'max' else part}"
                row = measured(f"crowd_{name}.{size}.{part}", words, "мс", value, ceiling)
                if ceiling and sure is None:
                    row.verdict = UNPROVEN
                told.append(row)
    return told
