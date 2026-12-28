#!/usr/bin/env python3
"""Проверка инвентаря возможностей `docs/core/coverage/*.jsonl` (CORE-01).

Инвентарь независим от будущего реестра команд: сверять его можно только с самим кодом. Поэтому
проверка берёт варианты перечислений прямо из исходников, а ссылки на файлы и тесты — с диска.

Ссылка на код — `путь` или `путь#символ` (имя функции, типа, константы либо `Тип::Вариант`). Номеров
строк нет: они уезжают молча, и ссылка начинает указывать на соседнее действие.

    python3 tools/coverage_check.py             проверить
    python3 tools/coverage_check.py --summary   напечатать сводку для docs/core/coverage.md
"""

from __future__ import annotations

import argparse
import collections
import functools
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
    "project variant media timeline clip title graphic effect color motion physics particles tracking sound music "
    "speech template table playback preview export settings jobs diagnostics window"
).split()

TEXT_FIELDS = "name inputs output availability refusals events rights background diagnostics".split()
REQUIRED = ["id", "kind", "history", "code", "adapters", "tests", "bypass", "commands", "state", *TEXT_FIELDS]
KINDS = {"command", "query", "session", "job"}
HISTORY = {"none", "one_entry", "gesture", "?"}
STATES = {"todo", "done"}
ADAPTERS = {"window", "js", "cli"}
# Подключённая программа. Называют его только у действий вне документа: команды документа доступны ей все.
OPTIONAL_ADAPTERS = {"client"}
BYPASS_CLASSES = {"document", "files", "settings", "jobs", "session", "playback", "rule"}
ID_SHAPE = re.compile(r"[a-z]+(\.[a-z0-9_]+)+")
LINE_NUMBER = re.compile(r"\.rs:\d")
DEFINITION = r"\b(?:fn|struct|enum|trait|const|static|type|mod|macro_rules!)\s+{}\b"

# Владелец `workspace.toml`: всё, что в нём заводит запись на диск, обязано быть в инвентаре.
WORKSPACE = "src/workspace/mod.rs"
WORKSPACE_WRITE = ("pending_at = Some", "mark_pending(")

# Перечисления, каждый вариант которых обязана назвать хотя бы одна строка. Вложенные правки
# пишутся в `commands` как `Тип::Вариант`, два верхних — одним именем варианта.
TOP_ENUMS = {
    "EditorCommand": "crates/document/src/editor/command.rs",
    "EditorActionRequest": "src/ui/editor_request.rs",
}
NESTED_ENUMS = {
    "FamilyEdit": "crates/document/src/editor/family.rs",
    "CompoundEdit": "crates/document/src/editor/compounds.rs",
    "PhysicsEdit": "crates/document/src/editor/physics_edit.rs",
    "MaskEdit": "crates/document/src/model/project/masks.rs",
    "TextEdit": "crates/document/src/model/text/edit.rs",
    "InstrumentEdit": "crates/document/src/model/project/playing/edits.rs",
    "PatternEdit": "crates/document/src/model/project/playing/edits.rs",
    "PerformanceEdit": "crates/document/src/model/project/playing/edits.rs",
    "MusicEdit": "crates/document/src/model/project/playing/edits.rs",
}


@functools.cache
def code_of(path: str) -> str:
    """Текст файла без комментариев: упоминание в комментарии ничего не доказывает."""
    return re.sub(r"//[^\n]*", "", (ROOT / path).read_text(encoding="utf-8"))


def block_after(source: str, start: int) -> str:
    """Тело в фигурных скобках, открывающееся после `start`."""
    opened = source.index("{", start) + 1
    depth = 1
    for offset in range(opened, len(source)):
        depth += {"{": 1, "}": -1}.get(source[offset], 0)
        if depth == 0:
            return source[opened:offset]
    raise SystemExit("незакрытая скобка в исходнике — поправьте разбор в проверке")


def enum_variants(path: str, name: str) -> list[str]:
    """Имена вариантов `pub enum name` из файла. Пустого ответа не бывает: лучше упасть."""
    source = code_of(path)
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
    for folder in ("src", "crates", "tests"):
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
    if set(adapters) - OPTIONAL_ADAPTERS != ADAPTERS or not all(isinstance(value, bool) for value in adapters.values()):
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


def check_code_reference(report: Report, ident: str, reference: str, commands: list[str]) -> None:
    """Файл и символ есть; ветка команды названа в строке, которая на неё ссылается."""
    path, _, symbol = reference.partition("#")
    if ":" in path:
        report.add(ident, f"{reference}: номера строк уезжают, назовите символ: путь#имя")
        return
    if not (ROOT / path).is_file():
        report.add(ident, f"нет файла {path}")
        return
    if not symbol:
        return
    kind, _, variant = symbol.rpartition("::")
    wanted = rf"\b{re.escape(symbol)}\b" if kind else DEFINITION.format(re.escape(symbol))
    if not re.search(wanted, code_of(path)):
        report.add(ident, f"в {path} нет {symbol}")
        return
    if kind in TOP_ENUMS or kind in NESTED_ENUMS:
        command = variant if kind in TOP_ENUMS else symbol
        if command not in commands:
            report.add(ident, f"ссылка ведёт на {symbol}, а в commands строки его нет: чужое действие")


def check_meaning(report: Report, row: dict, document_commands: set[str]) -> None:
    """Вид строки не спорит с тем, что она делает."""
    ident, kind = row["id"], row["kind"]
    changes = [command for command in row["commands"] if command in document_commands]
    if ident.endswith(".read") and kind != "query":
        report.add(ident, f"чтение записано как {kind}")
    if kind in ("query", "session") and changes:
        report.add(ident, f"{kind} не меняет документ, а названы команды: {', '.join(changes)}")
    if kind == "command":
        if changes and row["history"] == "none":
            report.add(ident, "команда документа без истории")
        if not row["commands"] and not row["bypass"] and not row.get("notes"):
            report.add(ident, "команда без commands и без bypass: объясните в notes")
    texts = [row[field] for field in TEXT_FIELDS] + [row.get("notes", "")]
    if row["bypass"]:
        texts.append(row["bypass"]["what"])
    if any(LINE_NUMBER.search(text) for text in texts):
        report.add(ident, "номер строки в тексте: назовите символ: путь#имя")


def settings_writers() -> set[str]:
    """Символы, через которые настройки уходят в `workspace.toml`: методы владельца и ветки действий."""
    source = code_of(WORKSPACE)
    writers = {f"WorkspaceAction::{name}" for name in enum_variants(WORKSPACE, "WorkspaceAction")}
    for header in re.finditer(r"\bpub(?:\(\w+\))? fn (\w+)", source):
        body = block_after(source, header.end())
        # `apply` разбирает действия: вместо него названы сами ветки.
        if header[1] != "apply" and any(mark in body for mark in WORKSPACE_WRITE):
            writers.add(header[1])
    return writers


def check_settings(report: Report, rows: list[dict]) -> None:
    writers = settings_writers()
    named: set[str] = set()
    for row in rows:
        anchors = {ref.partition("#")[2] for ref in row["code"] if ref.startswith(f"{WORKSPACE}#")}
        written = anchors & writers
        named |= written
        if not written or row["state"] != "todo":
            continue
        if row["kind"] not in ("command", "job"):
            report.add(row["id"], f"пишет настройки, а записана как {row['kind']}")
        if not row["bypass"]:
            report.add(row["id"], "пишет настройки мимо контроллера, а bypass пуст")
    for writer in sorted(writers - named):
        report.add(writer, "настройки пишутся, но ни одна строка инвентаря на это не ссылается")


def check(rows: list[tuple[str, dict]], report: Report) -> None:
    tests = test_names()
    variants = {name: enum_variants(path, name) for name, path in {**TOP_ENUMS, **NESTED_ENUMS}.items()}
    expected = {
        variant if name in TOP_ENUMS else f"{name}::{variant}"
        for name, names in variants.items()
        for variant in names
    }
    # Имена, общие с просьбами окна, ничего не говорят о том, меняется ли документ.
    document_commands = expected - set(variants["EditorActionRequest"])
    seen: set[str] = set()
    mentioned: set[str] = set()
    whole: list[dict] = []
    for area, row in rows:
        if not check_shape(report, area, row):
            continue
        ident = row["id"]
        if ident in seen:
            report.add(ident, "id повторяется")
        seen.add(ident)
        whole.append(row)
        check_meaning(report, row, document_commands)
        references = list(row["code"])
        if row["bypass"]:
            references.append(row["bypass"].get("where", ""))
        if not row["code"]:
            report.add(ident, "нет ни одной ссылки на код")
        for reference in references:
            check_code_reference(report, ident, reference, row["commands"])
        for test in row["tests"]:
            if test not in tests:
                report.add(ident, f"нет теста {test}")
        for command in row["commands"]:
            if command not in expected:
                report.add(ident, f"в коде нет варианта {command}")
            mentioned.add(command)
    for command in sorted(expected - mentioned):
        report.add(command, "вариант есть в коде, но ни одна строка инвентаря его не называет")
    check_settings(report, whole)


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
