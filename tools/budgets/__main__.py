"""Бюджеты: старая сборка против новой, журнал против тишины, дверь против закрытой двери. Одна таблица и JSON рядом.

Зачем и как читать — docs/core/budgets.md. Окон этот инструмент не открывает, настроек, кеша и папок человека не трогает.
"""
import argparse
import signal
import sys
import tempfile
import time
from pathlib import Path

import crowd
import idle
import machine
import observing
import scenes
from homes import Home
from probe import Unmeasured, has_card
from report import FINE, RED, UNPROVEN, Report, Section
from stats import FEWEST_BLOCKS
from versions import Build, Pace, Versions

PARTS = ("versions", "window", "observing", "idle", "crowd")
SELF_CHECK_SLOWER = 3
BAD_KEYS, UNFIT = 2, 1


class Clock:
    """Общий предел времени. Начатый прогон доживает до своего предела, новый после срока не начинают."""

    def __init__(self, seconds):
        self._until = time.monotonic() + seconds

    def has_time(self):
        return time.monotonic() < self._until


def keys(arguments):
    parser = argparse.ArgumentParser(prog="python3 tools/budgets", description=__doc__)
    parser.add_argument("--before", type=Path, metavar="ПАПКА", help="прежняя сборка, как её сложил tools/budgets/build.sh before")
    parser.add_argument("--after", type=Path, metavar="ПАПКА", help="нынешняя сборка, как её сложил tools/budgets/build.sh after")
    parser.add_argument("--only", default=",".join(PARTS), metavar="ЧАСТИ", help=f"что мерить, через запятую: {', '.join(PARTS)}")
    parser.add_argument("--scenes", metavar="ИМЕНА", help="только эти сцены: simple, 4k, color, physics, thousands")
    parser.add_argument("--projects", type=Path, metavar="ПАПКА", help="мерить ещё и эти проекты; их только читают")
    parser.add_argument("--models", type=Path, metavar="ПАПКА", help="скачанные модели нейросетей, если они нужны проектам")
    parser.add_argument("--with-export", action="store_true", help="выводить видео кодером видеокарты, отдельным процессом")
    parser.add_argument("--blocks", type=int, default=FEWEST_BLOCKS, help="четвёрок прогонов A B B A (%(default)s)")
    parser.add_argument("--most-blocks", type=int, default=2 * FEWEST_BLOCKS, help="до скольких четвёрок продлевать недоказанное (%(default)s)")
    parser.add_argument("--quiet-seconds", type=float, default=20, help="сколько смотреть на службу в покое (%(default)s)")
    parser.add_argument("--run-limit", type=float, default=300, help="секунд на один запуск (%(default)s)")
    parser.add_argument("--limit", type=float, default=4 * 3600, help="секунд на всё (%(default)s); новое после срока не начинают")
    parser.add_argument("--json", type=Path, default=Path("target/budgets.json"), help="куда положить JSON (%(default)s)")
    parser.add_argument("--work", type=Path, default=Path("target"), metavar="ПАПКА", help="где складывать проекты и кеш на время замера (%(default)s); на настоящем диске: в памяти холодного кеша не бывает")
    words = f"проверить сам инструмент: сборка против себя и против себя, замедленной на {SELF_CHECK_SLOWER} %%"
    parser.add_argument("--self-check", action="store_true", help=words)
    parser.add_argument("--watch", type=int, metavar="НОМЕР", help="смерить снаружи уже запущенную программу и выйти")
    parser.add_argument("--name", default="окно", help="как назвать эту программу в отчёте (%(default)s)")
    parser.add_argument("--seconds", type=float, default=30, help="сколько на неё смотреть (%(default)s)")
    parser.add_argument("--notebook", type=Path, help="блокнот с живыми замерами: --watch пишет в него, отчёт читает")
    asked = parser.parse_args(arguments)
    asked.only = asked.only.split(",")
    unknown = [part for part in asked.only if part not in PARTS]
    if unknown:
        parser.error(f"частей {', '.join(unknown)} нет")
    if asked.watch is None and asked.after is None:
        parser.error("назовите --after")
    if asked.before is None and not asked.self_check and {"versions", "window"} & set(asked.only) and asked.watch is None:
        parser.error("сравнивать не с чем: назовите --before или уберите versions и window из --only")
    if not 1 <= asked.blocks <= asked.most_blocks:
        parser.error("четвёрок нужно не меньше одной, а --most-blocks — не меньше --blocks")
    return asked


def attempt(report, name, work):
    """Одна несбывшаяся часть остальным не мешает, но в отчёте названа."""
    print(f"{name}…", file=sys.stderr)
    try:
        report.add(work())
    except (Unmeasured, OSError, RuntimeError) as trouble:
        report.add(Section(name, trouble=str(trouble)))


def self_check(asked, folder, clock):
    """Сборка против самой себя: разницы быть не должно. Против себя, замедленной нарочно: разница обязана найтись."""
    one, other = Build("one", asked.after).check(), Build("other", asked.after)
    pace = Pace(asked.blocks, asked.most_blocks, asked.run_limit)
    # Судят по кадру, поэтому сцена нужна с картинкой.
    scene = next((scene for scene in chosen(asked, folder) if scene.has_pictures), None)
    if scene is None:
        raise SystemExit("для самопроверки нужна сцена с кадрами, например --scenes simple")
    verdicts = {}
    for name, slower in (("сборка против себя", {}), (f"против себя на {SELF_CHECK_SLOWER} % медленнее", {"other": SELF_CHECK_SLOWER})):
        homes = {build.name: Home(folder / f"{name}-{build.name}", asked.models) for build in (one, other)}
        try:
            section = Versions((one, other), homes, pace, clock, slower).scene(scene)
        finally:
            for home in homes.values():
                home.close()
        print(section.markdown())
        frame = next(row for row in section.rows if row.key == "frame.p50")
        verdicts[name] = frame.verdict
    same, slowed = verdicts.values()
    print(f"Кадр подряд, p50: сама с собой — {same}, замедленная — {slowed}.")
    return 0 if same == FINE and slowed == RED else UNFIT


def chosen(asked, folder):
    found = scenes.own_scenes(folder)
    if asked.projects:
        found += scenes.scenes_of(asked.projects)
    if asked.scenes:
        names = asked.scenes.split(",")
        missing = set(names) - {scene.name for scene in found}
        if missing:
            raise SystemExit(f"нет сцен: {', '.join(sorted(missing))}")
        found = [scene for scene in found if scene.name in names]
    return found


def compare_versions(asked, report, folder, clock, homes):
    builds = (Build("before", asked.before).check(), Build("after", asked.after).check())
    for build in builds:
        homes[build.name] = homes.get(build.name) or Home(folder / build.name, asked.models)
    versions = Versions(builds, homes, Pace(asked.blocks, asked.most_blocks, asked.run_limit), clock)
    if "versions" in asked.only:
        for scene in chosen(asked, folder):
            if scene.has_pictures:
                attempt(report, f"{scene.what}: открытие", lambda: versions.start(scene))
            attempt(report, f"{scene.what}: кадры и правка", lambda: versions.scene(scene))
            if asked.with_export and scene.has_pictures:
                attempt(report, f"{scene.what}: вывод видео", lambda: versions.export(scene, folder))
    if "window" in asked.only:
        attempt(report, "окно на 3000 клипов", versions.window)
        attempt(report, "окно на 3000 клипов с панелью веток", versions.branches)


def main(arguments):
    asked = keys(arguments)
    if asked.watch is not None:
        print(machine.watch_program(asked.watch, asked.seconds, asked.name, asked.notebook or Path("target/budgets-live.jsonl")).markdown())
        return 0
    clock = Clock(asked.limit)
    asked.work.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="budgets-", dir=asked.work.resolve()) as place:
        folder = Path(place)
        if asked.self_check:
            return self_check(asked, folder, clock)
        told = machine.describe()
        if asked.before:
            told["до"] = Build("before", asked.before).told()
        told["после"] = Build("after", asked.after).told()
        report = Report(told, asked.json, lambda words: print(words, flush=True))
        homes = {}
        try:
            if {"versions", "window"} & set(asked.only):
                compare_versions(asked, report, folder, clock, homes)
            after = Build("after", asked.after)
            home = homes.setdefault("quiet", Home(folder / "quiet", asked.models))
            thousands = next(scene for scene in scenes.own_scenes(folder) if not scene.has_pictures)
            if "observing" in asked.only:
                attempt(report, "цена наблюдения", lambda: observing.measure(after.folder / "journal-cost", home, asked.run_limit))
            if "idle" in asked.only:
                quiet = idle.Quiet(watched=asked.quiet_seconds, rounds=asked.blocks)
                attempt(report, "покой", lambda: idle.measure(after.program, home, thousands.file, quiet, clock))
            if "crowd" in asked.only:
                attempt(report, "клиенты", lambda: crowd.measure(after.program, home, thousands, clock, asked.blocks))
            if asked.notebook:
                attempt(report, "живые программы", lambda: machine.watched(asked.notebook))
        finally:
            for own in homes.values():
                own.close()
    print(f"Нагрузка после замера: {machine.told_load()}")
    red, unproven = report.count(RED), report.count(UNPROVEN)
    for words in report.named(RED):
        print(f"- превышено: {words}")
    print(f"Превышено: {red}. Не доказано: {unproven}. Не измерено частей: {report.troubles}. JSON: {asked.json}")
    if asked.with_export and not has_card():
        print("Видео не выводили: видеокарты не видно.")
    return UNFIT if red or unproven or report.troubles else 0


def leave(*_):
    """Просьба закончить — обычный выход: он останавливает запущенное и убирает папки. Повторная просьба уборки не обрывает."""
    signal.signal(signal.SIGTERM, signal.SIG_IGN)
    sys.exit(128 + signal.SIGTERM)


if __name__ == "__main__":
    signal.signal(signal.SIGTERM, leave)
    sys.exit(main(sys.argv[1:]))
