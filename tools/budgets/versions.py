"""До и после: две сборки на одних проектах, прогоны чередуются A B B A."""
import json
from dataclasses import dataclass
from pathlib import Path

import limits
from homes import files_of
from probe import Unmeasured, run
from report import FINE, RED, SHOWN, Row, Section, compared, repeated, unknown
from stats import FEWEST_BLOCKS, Block, compare

SCENE_COST = "cache_making::cost_tests::scene_cost"
EXPORT_TASK = "export::process::tests::export_task_for_a_measurement"
WINDOW_COST = "app::window_cost_tests::window_cost"
BRANCH_COST = "app::window_cost_tests::window_cost_beside_a_branch"
_ALONE = ("--exact", "--ignored", "--nocapture", "--test-threads=1")

# Что показать из ответа замера: имя, слова, предел середины и предел хвостов.
_TIMES = (
    ("play", "кадр при проигрывании, с видеокартой", limits.FRAME, limits.FRAME_TAIL),
    ("frame", "кадр подряд, до конца работы видеокарты", limits.FRAME, limits.FRAME_TAIL),
    ("frame_cpu", "из него процессор", limits.FRAME, limits.FRAME_TAIL),
    ("seek", "скраббинг: прыжок в случайное место", limits.FRAME, limits.FRAME_TAIL),
    ("command", "правка", limits.ANSWER, limits.ANSWER_TAIL),
    ("drag", "шаг ползунка под мышью", limits.ANSWER, limits.ANSWER_TAIL),
    ("undo", "отмена", limits.ANSWER, limits.ANSWER_TAIL),
    ("open", "чтение проекта", limits.ANSWER, limits.ANSWER_TAIL),
    ("encode", "запись проекта", limits.ANSWER, limits.ANSWER_TAIL),
    ("plan", "план монтажа", limits.ANSWER, limits.ANSWER_TAIL),
    ("still", "кадр окна в покое", limits.ANSWER, limits.ANSWER_TAIL),
    ("pointer", "кадр окна под мышью", limits.ANSWER, limits.ANSWER_TAIL),
)
# То, чего прежний замер не знал: сравнивать не с чем, и судят само число.
_ONLY_NOW = (
    ("drag_format", "шаг ползунка, показан второй формат кадра"),
    ("drag_look", "шаг ползунка, открыт второй вид графики"),
)
_WHOLE = (
    ("processor", "процессор за весь прогон", "с", limits.WORK),
    ("card", "видеокарта за весь прогон", "с", limits.WORK),
    ("memory_mb", "память, наибольшая", "МБ", limits.MEMORY),
    ("card_mb", "видеопамять, наибольшая", "МБ", limits.MEMORY),
    ("read_mb", "прочитано с диска", "МБ", limits.DISK),
    ("written_mb", "записано на диск", "МБ", limits.DISK),
)
_CARD_KEYS = ("card", "card_mb")
_NO_CARD = "узла видеокарты в /dev/dri не видно"


@dataclass(frozen=True)
class Build:
    """Сборка, как её складывает `build.sh`: программа и замеры к ней."""

    name: str
    folder: Path

    @property
    def program(self):
        return self.folder / "program"

    @property
    def engine(self):
        return self.folder / "engine-tests"

    @property
    def window(self):
        return self.folder / "window-tests"

    def check(self):
        for file in (self.program, self.engine, self.window):
            if not file.is_file():
                raise SystemExit(f"нет {file}: сборку готовит tools/budgets/build.sh")
        return self

    def told(self):
        commit = self.folder / "commit"
        return commit.read_text(encoding="utf-8").strip() if commit.is_file() else str(self.folder)


@dataclass(frozen=True)
class Pace:
    """Сколько мерить."""

    blocks: int = FEWEST_BLOCKS
    most_blocks: int = 2 * FEWEST_BLOCKS
    # Дольше этого не живёт ни один запуск.
    one_run: float = 300.0


class Pairs:
    """Чередует две сборки. `measure(сборка)` отдаёт числа одного прогона."""

    def __init__(self, pace, clock):
        self._pace, self._clock = pace, clock

    def collect(self, builds, measure, rows_of):
        """Меряет не меньше `blocks` четвёрок и продолжает, пока есть недоказанное, время и право на прогоны."""
        base, new = builds
        blocks = []
        while True:
            # Каждая вторая четвёрка идёт наоборот: первым после паузы не бывает всегда один и тот же.
            order = (base, new, new, base) if len(blocks) % 2 == 0 else (new, base, base, new)
            told = [(build, measure(build)) for build in order]
            pick = lambda build: tuple(numbers for own, numbers in told if own is build)
            blocks.append(Block(pick(base), pick(new)))
            if len(blocks) < self._pace.blocks and self._clock.has_time():
                continue
            rows = rows_of(blocks)
            is_enough = len(blocks) >= self._pace.most_blocks or not any(row.is_undecided for row in rows)
            if is_enough or not self._clock.has_time():
                return rows


def _of(blocks, take):
    """Одно число изо всех прогонов. `None` — хоть один его не назвал."""
    picked = [Block(tuple(map(take, block.base)), tuple(map(take, block.new))) for block in blocks]
    values = [value for block in picked for value in (*block.base, *block.new)]
    return None if any(value is None for value in values) else picked


def _is_known_after(blocks, take):
    return all(take(numbers) is not None for block in blocks for numbers in block.new)


def share_row(blocks, key, what, unit, take, limit, note=""):
    picked = _of(blocks, take)
    if picked is None:
        return None
    # Процент от нуля не считают: такие строки показывают как есть.
    is_share = all(min(block.base) > 0 for block in picked)
    return compared(key, what, unit, compare(picked, is_share), limit if is_share else None, note)


def time_rows(blocks, prefix=""):
    rows = []
    for name, what, middle, tail in _TIMES:
        for part, limit in (("p50", middle), ("p95", tail), ("p99", tail), ("max", None)):
            take = lambda numbers, name=name, part=part: numbers["told"].get(name, {}).get(part)
            words = "худшее" if part == "max" else part
            note = "один случай на прогон: не судят" if part == "max" else ""
            row = share_row(blocks, f"{prefix}{name}.{part}", f"{what}, {words}", "мс", take, limit, note)
            if row:
                rows.append(row)
    return rows


def new_rows(runs):
    rows = []
    for name, what in _ONLY_NOW:
        for part, ceiling in (("p50", None), ("p95", limits.HAND)):
            values = [told[name][part] for told in runs]
            rows.append(repeated(f"{name}.{part}", f"{what}, {part}", "мс", values, ceiling, "прежняя сборка этого не меряла"))
    return rows


def lost_rows(blocks):
    """Пропуски: в процентах кадров, чтобы длинный прогон не выглядел хуже короткого."""

    def missed(numbers):
        told = numbers["told"]
        if "play_missed" not in told:
            return None
        return 100 * told["play_missed"] / max(told["play_missed"] + told["play_shown"], 1)

    def late(numbers):
        told = numbers["told"]
        return 100 * told["frame_late"] / told["frame"]["count"] if "frame_late" in told else None

    rows = []
    for key, what, take in (
        ("play_missed", "пропущено при проигрывании", missed),
        ("frame_late", "кадров дольше своего срока", late),
    ):
        picked = _of(blocks, take)
        if picked:
            rows.append(compared(key, what, "% кадров", compare(picked, is_share=False), limits.LOST_FRAMES))
    return rows


def broken_row(blocks):
    """Все ли слои нарисовались у обеих. Считают худший прогон: хватит и одного."""
    seen = [
        [numbers["told"].get("frame_broken") for block in blocks for numbers in side(block)]
        for side in (lambda block: block.base, lambda block: block.new)
    ]
    if any(value is None for values in seen for value in values):
        return []
    before, after = (max(values) for values in seen)
    row = Row("frame_broken", "кадров из 240, где слой не нарисовался", "", before=before, after=after)
    row.limit, row.note = f"≤ {limits.WHOLE_SCENE.most:g}", limits.WHOLE_SCENE.why
    row.verdict = RED if max(before, after) > limits.WHOLE_SCENE.most else FINE
    return [row]


def copy_rows(blocks):
    """Копии между процессором и видеокартой. Прежняя сборка их не считала, и придумывать за неё нечего."""
    rows = []
    for key, what, unit in (("copies", "переносов на 240 кадров", ""), ("copied_mb", "перевезено за 240 кадров", "МБ")):
        take = lambda numbers, key=key: numbers["told"].get(key)
        row = share_row(blocks, key, what, unit, take, limits.WORK)
        if row is None and _is_known_after(blocks, take):
            after = sorted(take(numbers) for block in blocks for numbers in block.new)
            note = "«до» неизвестно: прежняя сборка переносов не считала"
            row = Row(key, what, unit, after=after[len(after) // 2], verdict=SHOWN, note=note)
        if row:
            rows.append(row)
    return rows


def whole_rows(blocks, prefix="", what_of=lambda what: what):
    rows = []
    for key, what, unit, limit in _WHOLE:
        take = lambda numbers, key=key: numbers["whole"].get(key)
        row = share_row(blocks, prefix + key, what_of(what), unit, take, limit)
        if row is None and key in _CARD_KEYS:
            row = unknown(prefix + key, what_of(what), _NO_CARD)
        if row:
            rows.append(row)
    return rows


def answer_of(output):
    lines = [line for line in output.splitlines() if "COST {" in line]
    if len(lines) != 1:
        raise Unmeasured("замер не ответил строкой COST")
    return json.loads(lines[0][lines[0].index("{") :])


class Versions:
    def __init__(self, builds, homes, pace, clock, slower=None):
        self._builds, self._homes, self._pace = builds, homes, pace
        self._pairs = Pairs(pace, clock)
        self._clock = clock
        # Сборка, которую нарочно замедлили, и на сколько процентов: только для проверки самого инструмента.
        self._slower = slower or {}

    def _cost(self, build, test, program, **extra):
        home = self._homes[build.name]
        if build.name in self._slower:
            extra["FASTICREATOR_COST_SLOWER"] = self._slower[build.name]
        done = run([program, test, *_ALONE], home.environment(**extra), self._pace.one_run)
        return {"told": answer_of(done.output), "whole": done.numbers()}

    def _scene_cost(self, build, scene, parts):
        named = {"FASTICREATOR_COST_PROJECT": scene.file, "FASTICREATOR_COST_PARTS": parts}
        return self._cost(build, SCENE_COST, build.engine, **named)

    def scene(self, scene):
        """Горячий кеш: первый прогон каждой сборки только греет."""
        parts = "edit,frame,play" if scene.has_pictures else "edit"
        for build in self._builds:
            self._scene_cost(build, scene, parts)
        rows_of = lambda blocks: [
            *broken_row(blocks),
            *time_rows(blocks),
            *lost_rows(blocks),
            *copy_rows(blocks),
            *whole_rows(blocks),
        ]
        measure = lambda build: self._scene_cost(build, scene, parts)
        rows = self._pairs.collect(self._builds, measure, rows_of)
        # Отдельными запусками: внутри общих они удорожили бы весь прогон одной только нынешней сборки.
        now = self._only_now(lambda after: self._scene_cost(after, scene, "new"))
        return Section(f"{scene.what}: до и после", rows + new_rows(now))

    def _only_now(self, measure):
        """То, чего прежняя сборка не умеет: меряют одну нынешнюю, столько же раз, сколько четвёрок."""
        runs = []
        while len(runs) < self._pace.blocks and (not runs or self._clock.has_time()):
            runs.append(measure(self._builds[-1])["told"])
        return runs

    def start(self, scene):
        """От файла до первого кадра: сперва без кеша, потом с готовым."""

        def cold(build):
            self._homes[build.name].cool_down(*files_of(scene.file))
            return self._scene_cost(build, scene, "start")

        def rows_of(prefix, words):
            def rows(blocks):
                first = lambda name: lambda numbers: numbers["told"][name]["p50"]
                named = (("ready", "от файла до первого кадра"), ("first", "первый кадр"))
                return [
                    share_row(blocks, f"{prefix}{key}", f"{what}, {words}", "мс", first(key), limits.START)
                    for key, what in named
                ]

            return rows

        rows = self._pairs.collect(self._builds, cold, rows_of("cold_", "холодный кеш"))
        for build in self._builds:
            self._scene_cost(build, scene, "start")
        hot = lambda build: self._scene_cost(build, scene, "start")
        rows += self._pairs.collect(self._builds, hot, rows_of("hot_", "горячий кеш"))
        return Section(f"{scene.what}: открытие, до и после", rows)

    def window(self):
        measure = lambda build: self._cost(build, WINDOW_COST, build.window)
        for build in self._builds:
            measure(build)
        return Section("окно на 3000 клипов: до и после", self._pairs.collect(self._builds, measure, time_rows))

    def branches(self):
        """Панель ветки, где поменяли полторы тысячи роликов: закрыта и открыта. Прежняя сборка веток не знала."""
        runs = self._only_now(lambda after: self._cost(after, BRANCH_COST, after.window))
        of = lambda name, part: [run[name][part] for run in runs]
        rows = []
        for name, what in (("closed", "панель закрыта"), ("open", "панель открыта")):
            for part in ("p50", "p95", "p99"):
                rows.append(repeated(f"branches_{name}.{part}", f"кадр окна, {what}, {part}", "мс", of(name, part)))
        extra = [open_ - closed for open_, closed in zip(of("open", "p50"), of("closed", "p50"))]
        rows.append(repeated("branches_extra", "панель прибавляет к кадру", "мс", extra, limits.PANEL))
        first = "вместе с кадрами меню, через которое её открыли"
        rows.append(repeated("branches_first", "от меню до готовой панели", "мс", of("open_first", "p50"), note=first))
        return Section("окно на 3000 клипов с панелью веток", rows)

    def export(self, scene, folder):
        """Вывод видео. Задание пишет замер, а кодирует готовая программа, отдельным процессом и по одной."""
        tasks = {}
        for build in self._builds:
            task, made = folder / f"{build.name}-task.json", folder / f"{build.name}.mp4"
            named = {"PROJECT": scene.file, "FILM": made, "TASK": task}
            extra = {f"FASTICREATOR_COST_{name}": value for name, value in named.items()}
            home = self._homes[build.name]
            run([build.engine, EXPORT_TASK, *_ALONE], home.environment(**extra), self._pace.one_run)
            tasks[build.name] = (task.read_text(encoding="utf-8").strip() + "\n", made)

        def measure(build):
            task, made = tasks[build.name]
            made.unlink(missing_ok=True)
            done = run([build.program, "--export-helper"], self._homes[build.name].environment(), self._pace.one_run, task)
            if '"finished"' not in done.output:
                raise Unmeasured(f"вывод видео не кончился: {done.output.strip().splitlines()[-1:]}")
            return {"told": {}, "whole": done.numbers()}

        def rows_of(blocks):
            seconds = lambda numbers: numbers["whole"]["seconds"]
            time = share_row(blocks, "export_time", "вывод видео", "с", seconds, limits.EXPORT)
            return [time, *whole_rows(blocks, "export_", lambda what: what.replace("за весь прогон", "за вывод"))]

        for build in self._builds:
            measure(build)
        return Section(f"{scene.what}: вывод видео, до и после", self._pairs.collect(self._builds, measure, rows_of))

