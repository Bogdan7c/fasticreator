"""Строки отчёта: что вышло, откуда число, где предел и уложились ли в него. Таблица — для документа, JSON — для программы."""
import json
from dataclasses import asdict, dataclass, field
from pathlib import Path

from limits import Ceiling
from stats import FEWEST_BLOCKS, blocks_needed, spread_of

FORMAT = 1
MEASURED, DERIVED, UNKNOWN = "измерено", "выведено", "неизвестно"
FINE, RED, UNPROVEN, SHOWN = "в пределе", "ПРЕВЫШЕН", "не доказано", "—"
NOTHING = "—"


def told(value):
    """Число коротко: три значащие цифры, а большие — целиком."""
    if value is None:
        return "?"
    size = abs(value)
    digits = 0 if size >= 100 else 1 if size >= 10 else 2 if size >= 1 else 3
    text = f"{value:.{digits}f}"
    if float(text) == 0:
        return "0"
    return text.rstrip("0").rstrip(".") if "." in text else text


# Стольких беспокойных потоков хватает, чтобы понять, кто не спит.
LOUDEST = 5


def told_awake(runs):
    """Кто будит программу: потоки по именам, самый беспокойный первым. `runs` — {имя: раз в секунду} каждого замера."""
    names = {name for awake in runs for name in awake}
    often = {name: sum(awake.get(name, 0) for awake in runs) / len(runs) for name in names}
    loudest = sorted(often.items(), key=lambda own: -own[1])[:LOUDEST]
    return "просыпались " + ", ".join(f"{name} {told(per_second)}" for name, per_second in loudest) if loudest else ""


@dataclass
class Row:
    key: str
    what: str
    unit: str = "мс"
    known: str = MEASURED
    before: float | None = None
    after: float | None = None
    # Разница, её промежуток и разброс самой базы: в процентах либо в единицах строки, смотря что в `change_unit`.
    change: dict | None = None
    change_unit: str = "%"
    noise: float | None = None
    limit: str = NOTHING
    verdict: str = SHOWN
    note: str = ""
    numbers: dict = field(default_factory=dict)

    @property
    def is_undecided(self):
        return self.verdict == UNPROVEN

    def cells(self):
        change = NOTHING
        if self.change:
            unit = self.change_unit
            change = f"{self.change['middle']:+.2f} {unit} (от {self.change['low']:+.2f} до {self.change['high']:+.2f})"
        noise = NOTHING if self.noise is None else f"±{self.noise:.2f} {self.change_unit}"
        verdict = f"**{self.verdict}**" if self.verdict == RED else self.verdict
        return [self.what, self._shown(self.before), self._shown(self.after), change, noise, self.known, self.limit, verdict, self.note]

    def _shown(self, value):
        if value is None:
            return "?" if self.known == UNKNOWN else NOTHING
        return f"{told(value)} {self.unit}".strip()


def unknown(key, what, why):
    return Row(key, what, known=UNKNOWN, note=why)


def compared(key, what, unit, comparison, limit=None, note="", known=MEASURED):
    """Строка о двух сборках. Предел в процентах базы, если это `Limit`, и в единицах строки, если `Ceiling`."""
    is_share = comparison.is_share
    row = Row(
        key,
        what,
        unit,
        known,
        before=comparison.base,
        after=comparison.new,
        change=comparison.change and asdict(comparison.change),
        change_unit="%" if is_share else unit,
        noise=comparison.noise,
        note=note,
        numbers={"blocks": comparison.blocks},
    )
    if limit is None:
        return row
    allowed = limit.allowed(comparison.base) if is_share else limit.most
    row.limit, why = f"≤ +{told(allowed)} {row.change_unit}", limit.why
    if is_share and allowed > limit.percent:
        # Процентов вышло бы на тысячи: говорят о том, что на самом деле держит предел.
        row.limit, why = f"≤ +{told(limit.trifle)} {unit}", limit.trifle_why
    row.verdict, reason = judge(comparison, allowed)
    row.note = "; ".join(filter(None, [reason, note, why]))
    return row


def judge(comparison, allowed):
    """Итог и что сказать о нём. В шуме доказывает лишь разница, которая больше самого шума, в любую сторону; покой — только тихий замер."""
    change = comparison.change
    if change is None:
        return UNPROVEN, f"мало прогонов: нужно не меньше {FEWEST_BLOCKS} четвёрок"
    is_above_noise = abs(change.middle) > comparison.noise
    if change.low > allowed and is_above_noise:
        return RED, "новая хуже"
    seen = "разницы нет" if not comparison.is_seen else "новая лучше" if change.middle < 0 else "новая хуже, но в пределе"
    is_better = change.middle < 0 and is_above_noise
    if change.high <= allowed and (comparison.noise <= allowed or is_better):
        return FINE, seen
    if comparison.noise > allowed or change.doubt > allowed:
        return UNPROVEN, f"разброс больше предела: нужно около {blocks_needed(comparison, allowed)} четвёрок"
    return UNPROVEN, "разница у самого предела: нужно больше прогонов"


def repeated(key, what, unit, values, ceiling=None, note=""):
    """Строка об одной сборке по многим прогонам. Если их мало, предела она не доказывает."""
    row = measured(key, what, unit, spread_of(values), ceiling, note)
    if ceiling and len(values) < FEWEST_BLOCKS:
        row.verdict = UNPROVEN
        row.note = "; ".join(filter(None, [f"мало прогонов: нужно {FEWEST_BLOCKS}", row.note]))
    return row


def measured(key, what, unit, value, ceiling=None, note="", known=MEASURED, numbers=None):
    """Строка об одной сборке. С пределом сверяют верх промежутка."""
    row = Row(key, what, unit, known, after=value.middle, note=note, numbers=numbers or {})
    if value.high > value.low:
        row.change, row.change_unit = None, unit
        row.note = "; ".join(filter(None, [f"от {told(value.low)} до {told(value.high)}", note]))
    if ceiling is None:
        return row
    row.limit = f"≤ {told(ceiling.most)} {unit}"
    row.verdict = FINE if value.high <= ceiling.most else RED if value.low > ceiling.most else UNPROVEN
    row.note = "; ".join(filter(None, [row.note, ceiling.why]))
    return row


@dataclass
class Section:
    name: str
    rows: list[Row] = field(default_factory=list)
    trouble: str = ""

    def markdown(self):
        lines = [f"#### {self.name}", ""]
        if self.trouble:
            lines += [f"Не измерено: {self.trouble}.", ""]
        if self.rows:
            head = ["Что", "До", "После", "Разница", "Разброс базы", "Откуда", "Предел", "Итог", "Пояснение"]
            lines += [_line(head), _line(["---"] * len(head)), *(_line(row.cells()) for row in self.rows), ""]
        return "\n".join(lines)


def _line(cells):
    return "| " + " | ".join(str(cell).replace("|", "\\|").replace("\n", " ") for cell in cells) + " |"


class Report:
    """Часть печатают сразу, как готова, и тут же переписывают JSON: повиснет следующая — эта уже не пропадёт."""

    def __init__(self, machine, file, say):
        self.machine, self.sections = machine, []
        self._file, self._say = Path(file), say
        say("\n".join(f"- {name}: {value}" for name, value in machine.items()) + "\n")

    def add(self, section):
        self.sections.append(section)
        self._say(section.markdown())
        told_all = {"format": FORMAT, "machine": self.machine, "sections": [asdict(own) for own in self.sections]}
        self._file.parent.mkdir(parents=True, exist_ok=True)
        self._file.write_text(json.dumps(told_all, ensure_ascii=False, indent=1), encoding="utf-8")

    def count(self, verdict):
        return sum(row.verdict == verdict for section in self.sections for row in section.rows)

    def named(self, verdict):
        """Чьи строки кончились этим итогом: в длинной таблице их не найти глазами."""
        return [f"{section.name} — {row.what}" for section in self.sections for row in section.rows if row.verdict == verdict]

    @property
    def troubles(self):
        return sum(bool(section.trouble) for section in self.sections)
