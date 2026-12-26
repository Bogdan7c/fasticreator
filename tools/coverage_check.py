#!/usr/bin/env python3
"""Проверка инвентаря возможностей `docs/core/coverage/*.jsonl` (CORE-01).

Инвентарь независим от будущего реестра команд: сверять его можно только с самим кодом. Поэтому
проверка берёт варианты перечислений прямо из исходников, а ссылки на файлы и тесты — с диска.

    python3 tools/coverage_check.py             проверить
    python3 tools/coverage_check.py --summary   напечатать сводку для docs/core/coverage.md
"""

from __future__ import annotations

import argparse
import collections
import json
import pathlib
import re
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
ROWS_DIR = ROOT / "docs/core/coverage"
GUIDE = ROOT / "docs/core/coverage.md"
SUMMARY_BEGIN = "<!-- summary:begin -->"
SUMMARY_END = "<!-- summary:end -->"

# Области идут в порядке сводки; у каждой свой файл, и id строки начинается с имени области.
AREAS = (
    "project media timeline clip title graphic effect color motion physics particles tracking sound "
    "speech template table playback preview export settings jobs diagnostics window"
).split()

TEXT_FIELDS = "name inputs output availability refusals events rights background diagnostics".split()
REQUIRED = ["id", "kind", "history", "code", "adapters", "tests", "bypass", "commands", "state", *TEXT_FIELDS]
KINDS = {"command", "query", "session", "job"}
HISTORY = {"none", "one_entry", "gesture", "?"}
STATES = {"todo", "done"}
ADAPTERS = {"window", "js", "cli"}
BYPASS_CLASSES = {"document", "files", "settings", "jobs", "session", "playback", "rule"}
ID_SHAPE = re.compile(r"[a-z]+(\.[a-z0-9_]+)+")

# Перечисления, каждый вариант которых обязана назвать хотя бы одна строка. Вложенные правки
# пишутся в `commands` как `Тип::Вариант`, два верхних — одним именем варианта.
TOP_ENUMS = {
    "EditorCommand": "src/editor/command.rs",
    "EditorActionRequest": "src/ui/editor_request.rs",
}
NESTED_ENUMS = {
    "FamilyEdit": "src/editor/family.rs",
    "CompoundEdit": "src/editor/compounds.rs",
    "PhysicsEdit": "src/editor/physics_edit.rs",
    "MaskEdit": "src/model/project/masks.rs",
    "TextEdit": "src/model/text/edit.rs",
}


def enum_variants(path: str, name: str) -> list[str]:
    """Имена вариантов `pub enum name` из файла. Пустого ответа не бывает: лучше упасть."""
    source = (ROOT / path).read_text(encoding="utf-8")
    source = re.sub(r"//[^\n]*", "", source)
    header = re.search(rf"\bpub enum {name}\b[^{{]*\{{", source)
    if header is None:
        raise SystemExit(f"{path}: перечисление {name} не найдено — поправьте таблицу в проверке")
    depth = 1
    chunk = ""
    chunks = []
    for char in source[header.end() :]:
        if char in "{([<":
            depth += 1
        elif char in "})]>":
            depth -= 1
            if depth == 0:
                break
        elif char == "," and depth == 1:
            chunks.append(chunk)
            chunk = ""
            continue
        chunk += char
    chunks.append(chunk)
    variants = []
    for text in chunks:
        match = re.match(r"\s*(?:#\[[^\]]*\]\s*)*([A-Z]\w*)", text)
        if match:
            variants.append(match[1])
    if not variants:
        raise SystemExit(f"{path}: у {name} не прочитано ни одного варианта")
    return variants


def test_names() -> set[str]:
    """Имена всех функций с `#[test]` в коде программы и крейтов."""
    names = set()
    attributed = re.compile(r"#\[test\]\s*(?:(?:#\[[^\]]*\]|//[^\n]*)\s*)*(?:pub(?:\(\w+\))?\s+)?fn\s+(\w+)")
    for folder in ("src", "crates"):
        for path in (ROOT / folder).rglob("*.rs"):
            names.update(attributed.findall(path.read_text(encoding="utf-8")))
    return names


class Report:
    def __init__(self) -> None:
        self.problems: list[str] = []

    def add(self, where: str, what: str) -> None:
        self.problems.append(f"{where}: {what}")


def load_rows(report: Report) -> list[tuple[str, dict]]:
    """Пары «область файла, строка». Нечитаемая строка — ошибка, а не пропуск."""
    rows = []
    found = {path.stem for path in ROWS_DIR.glob("*.jsonl")}
    for stray in sorted(found - set(AREAS)):
        report.add(f"{stray}.jsonl", "область не из списка")
    for area in AREAS:
        path = ROWS_DIR / f"{area}.jsonl"
        if not path.is_file():
            report.add(path.name, "файла области нет")
            continue
        for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
            try:
                row = json.loads(line)
            except json.JSONDecodeError as error:
                report.add(f"{path.name}:{number}", f"не JSON: {error}")
                continue
            rows.append((area, row))
    return rows


def check_shape(report: Report, area: str, row: dict) -> bool:
    ident = row.get("id") or "(без id)"
    missing = [field for field in REQUIRED if field not in row]
    if missing:
        report.add(ident, f"нет полей: {', '.join(missing)}")
        return False
    if not ID_SHAPE.fullmatch(ident) or ident.split(".")[0] != area:
        report.add(ident, f"id должен быть вида {area}.что.делает (латиницей)")
    for field in TEXT_FIELDS:
        if not isinstance(row[field], str) or not row[field].strip():
            report.add(ident, f"поле {field} пустое: неизвестное помечается «?»")
    for field, allowed in (("kind", KINDS), ("history", HISTORY), ("state", STATES)):
        if row[field] not in allowed:
            report.add(ident, f"{field}={row[field]!r}, допустимо: {', '.join(sorted(allowed))}")
    adapters = row["adapters"]
    if set(adapters) != ADAPTERS or not all(isinstance(value, bool) for value in adapters.values()):
        report.add(ident, "adapters — ровно window, js, cli со значениями true/false")
    bypass = row["bypass"]
    if bypass is not None:
        if set(bypass) != {"class", "where", "what"} or bypass["class"] not in BYPASS_CLASSES:
            report.add(ident, "bypass — null или class из списка, where и what")
    for field in ("code", "tests", "commands"):
        if not isinstance(row[field], list):
            report.add(ident, f"{field} должно быть списком")
            return False
    return True


def check_code_reference(report: Report, ident: str, reference: str, lengths: dict[str, int]) -> None:
    path, _, lines = reference.partition(":")
    target = ROOT / path
    if not target.is_file():
        report.add(ident, f"нет файла {path}")
        return
    if not lines:
        return
    if not re.fullmatch(r"\d+(-\d+)?", lines):
        report.add(ident, f"непонятная ссылка {reference}")
        return
    if path not in lengths:
        lengths[path] = len(target.read_text(encoding="utf-8").splitlines())
    if max(int(number) for number in lines.split("-")) > lengths[path]:
        report.add(ident, f"{reference}: строка за концом файла ({lengths[path]})")


def check(rows: list[tuple[str, dict]], report: Report) -> None:
    tests = test_names()
    variants = {name: enum_variants(path, name) for name, path in {**TOP_ENUMS, **NESTED_ENUMS}.items()}
    expected = {
        variant if name in TOP_ENUMS else f"{name}::{variant}"
        for name, names in variants.items()
        for variant in names
    }
    seen: set[str] = set()
    mentioned: set[str] = set()
    lengths: dict[str, int] = {}
    for area, row in rows:
        if not check_shape(report, area, row):
            continue
        ident = row["id"]
        if ident in seen:
            report.add(ident, "id повторяется")
        seen.add(ident)
        references = list(row["code"])
        if row["bypass"]:
            references.append(row["bypass"].get("where", ""))
        if not row["code"]:
            report.add(ident, "нет ни одной ссылки на код")
        for reference in references:
            check_code_reference(report, ident, reference, lengths)
        for test in row["tests"]:
            if test not in tests:
                report.add(ident, f"нет теста {test}")
        for command in row["commands"]:
            if command not in expected:
                report.add(ident, f"в коде нет варианта {command}")
            mentioned.add(command)
    for command in sorted(expected - mentioned):
        report.add(command, "вариант есть в коде, но ни одна строка инвентаря его не называет")


def summary(rows: list[tuple[str, dict]]) -> str:
    """Таблица по областям: её же проверка сверяет с текстом в coverage.md."""
    head = "| Область | Строк | command | query | session | job | С обходом | Без теста | JS | CLI |"
    lines = [head, "|" + " --- |" * (head.count("|") - 1)]

    def counts(title: str, chosen: list[dict]) -> str:
        kinds = collections.Counter(row["kind"] for row in chosen)
        cells = [
            title,
            len(chosen),
            kinds["command"],
            kinds["query"],
            kinds["session"],
            kinds["job"],
            sum(1 for row in chosen if row["bypass"]),
            sum(1 for row in chosen if not row["tests"]),
            sum(1 for row in chosen if row["adapters"]["js"]),
            sum(1 for row in chosen if row["adapters"]["cli"]),
        ]
        return "| " + " | ".join(str(cell) for cell in cells) + " |"

    for area in AREAS:
        lines.append(counts(area, [row for place, row in rows if place == area]))
    lines.append(counts("**всего**", [row for _, row in rows]))
    classes = collections.Counter(row["bypass"]["class"] for _, row in rows if row["bypass"])
    lines.append("")
    lines.append("Обходы по видам: " + ", ".join(f"{name} {count}" for name, count in sorted(classes.items())) + ".")
    return "\n".join(lines)


def check_guide(rows: list[tuple[str, dict]], report: Report) -> None:
    text = GUIDE.read_text(encoding="utf-8")
    if SUMMARY_BEGIN not in text or SUMMARY_END not in text:
        report.add(GUIDE.name, "нет меток сводки")
        return
    written = text.split(SUMMARY_BEGIN, 1)[1].split(SUMMARY_END, 1)[0].strip()
    if written != summary(rows):
        report.add(GUIDE.name, "сводка устарела: вставьте вывод --summary между метками")


def main() -> int:
    parser = argparse.ArgumentParser(description="Проверка инвентаря возможностей")
    parser.add_argument("--summary", action="store_true", help="напечатать сводку по областям")
    arguments = parser.parse_args()
    report = Report()
    rows = load_rows(report)
    if arguments.summary and not report.problems:
        print(summary(rows))
        return 0
    check(rows, report)
    # Сводку считаем только по целым строкам: иначе к настоящей причине добавился бы шум.
    if not report.problems:
        check_guide(rows, report)
    if report.problems:
        print("\n".join(report.problems), file=sys.stderr)
        print(f"ошибок: {len(report.problems)}", file=sys.stderr)
        return 1
    print(f"инвентарь в порядке: строк {len(rows)}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
