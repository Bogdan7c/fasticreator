#!/usr/bin/env python3
"""Превращает значки SVG в таблицу ломаных для crates/fasticreator-ui.

    python3 tools/icons/generate.py          записать таблицу
    python3 tools/icons/generate.py --check  только сверить: код 1, если таблица устарела

Кривые и дуги заменяются отрезками, которые отходят от них не больше чем на TOLERANCE клетки поля.
Чего генератор не понимает, на том он останавливается: молча потерянная часть значка хуже ошибки.
"""

import math
import re
import sys
import xml.etree.ElementTree as ElementTree
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SOURCES = ROOT / "crates/fasticreator-ui/icons/lucide"
TABLE = ROOT / "crates/fasticreator-ui/src/glyphs/lucide.rs"

FIELD = 24.0
TOLERANCE = 0.02
LINE_WIDTH = 100

NAMESPACE = "{http://www.w3.org/2000/svg}"
# Оформление, общее для всего набора: растеризатор рассчитан ровно на него.
ROOT_STYLE = {
    "viewBox": "0 0 24 24",
    "fill": "none",
    "stroke-width": "2",
    "stroke-linecap": "round",
    "stroke-linejoin": "round",
}
GEOMETRY = {
    "path": {"d"},
    "line": {"x1", "y1", "x2", "y2"},
    "circle": {"cx", "cy", "r"},
    "ellipse": {"cx", "cy", "rx", "ry"},
    "rect": {"x", "y", "width", "height", "rx", "ry"},
    "polyline": {"points"},
    "polygon": {"points"},
}
NUMBER = re.compile(r"[\s,]*([+-]?(?:\d+\.?\d*|\.\d+)(?:[eE][+-]?\d+)?)")
COMMAND = re.compile(r"[\s,]*([MmLlHhVvCcSsQqTtAaZz])")
FLAG = re.compile(r"[\s,]*([01])")


class Contour:
    """Ломаная: список точек и признак, что последняя соединена с первой."""

    def __init__(self, points, closed=False):
        self.points = points
        self.closed = closed


def flatten_cubic(start, first, second, end):
    """Точки кубической кривой без начальной. Число отрезков — по формуле Ванга."""
    bends = [
        math.hypot(a[0] - 2 * b[0] + c[0], a[1] - 2 * b[1] + c[1])
        for a, b, c in ((start, first, second), (first, second, end))
    ]
    steps = max(1, math.ceil(math.sqrt(0.75 * max(bends) / TOLERANCE)))
    points = []
    for step in range(1, steps + 1):
        t = step / steps
        weights = ((1 - t) ** 3, 3 * t * (1 - t) ** 2, 3 * t * t * (1 - t), t**3)
        knots = (start, first, second, end)
        points.append(tuple(sum(w * knot[axis] for w, knot in zip(weights, knots)) for axis in (0, 1)))
    return points


def flatten_quadratic(start, bend, end):
    """Квадратичная кривая — частный случай кубической."""
    first = tuple(s + 2 / 3 * (b - s) for s, b in zip(start, bend))
    second = tuple(e + 2 / 3 * (b - e) for e, b in zip(end, bend))
    return flatten_cubic(start, first, second, end)


def ellipse_points(center, radii, turn, begin, sweep):
    """Точки дуги эллипса вместе с начальной; `turn` — поворот осей, углы в радианах."""
    widest = max(radii)
    step = 2 * math.acos(max(0.0, 1 - TOLERANCE / widest)) if widest > TOLERANCE else math.pi / 2
    steps = max(1, math.ceil(abs(sweep) / step))
    points = []
    for index in range(steps + 1):
        angle = begin + sweep * index / steps
        x, y = radii[0] * math.cos(angle), radii[1] * math.sin(angle)
        points.append(
            (
                center[0] + x * math.cos(turn) - y * math.sin(turn),
                center[1] + x * math.sin(turn) + y * math.cos(turn),
            )
        )
    return points


def flatten_arc(start, radii, turn_degrees, is_large, is_clockwise, end):
    """Дуга команды A без начальной точки: перевод к центру из приложения B.2.4 к SVG 1.1."""
    if start == end:
        return []
    rx, ry = map(abs, radii)
    if rx == 0 or ry == 0:
        return [end]
    turn = math.radians(turn_degrees)
    cos, sin = math.cos(turn), math.sin(turn)
    half = ((start[0] - end[0]) / 2, (start[1] - end[1]) / 2)
    x, y = cos * half[0] + sin * half[1], -sin * half[0] + cos * half[1]
    # Радиусов, которых не хватает дотянуться до конца, по стандарту становится ровно столько.
    lack = (x / rx) ** 2 + (y / ry) ** 2
    if lack > 1:
        rx, ry = rx * math.sqrt(lack), ry * math.sqrt(lack)
    spread = (rx * y) ** 2 + (ry * x) ** 2
    offset = math.sqrt(max(0.0, (rx * ry) ** 2 / spread - 1))
    if is_large == is_clockwise:
        offset = -offset
    cx, cy = offset * rx * y / ry, -offset * ry * x / rx
    center = (
        cos * cx - sin * cy + (start[0] + end[0]) / 2,
        sin * cx + cos * cy + (start[1] + end[1]) / 2,
    )
    begin = math.atan2((y - cy) / ry, (x - cx) / rx)
    finish = math.atan2((-y - cy) / ry, (-x - cx) / rx)
    sweep = (finish - begin) % math.tau
    if not is_clockwise:
        sweep -= math.tau
    # Последняя точка берётся из файла: ошибки округления не накапливаются от дуги к дуге.
    return ellipse_points(center, (rx, ry), turn, begin, sweep)[1:-1] + [end]


class PathReader:
    """Читает строку `d`: одна команда за раз, повторы без буквы по правилам SVG."""

    def __init__(self, text):
        self.text = text
        self.at = 0
        self.contours = []
        self.pen = (0.0, 0.0)
        self.start = (0.0, 0.0)
        # Вторая опорная точка прошлой кривой: от неё отражается первая у S и T.
        self.bend = None
        self.is_drawing = False

    def take(self, pattern):
        found = pattern.match(self.text, self.at)
        if not found:
            raise ValueError(f"непонятно на месте {self.at}: {self.text[self.at:self.at + 20]!r}")
        self.at = found.end()
        return found.group(1)

    def number(self):
        return float(self.take(NUMBER))

    def point(self, relative):
        x, y = self.number(), self.number()
        return (x + self.pen[0], y + self.pen[1]) if relative else (x, y)

    def draw(self, points):
        if not self.is_drawing:
            self.contours.append(Contour([self.pen]))
            self.is_drawing = True
        self.contours[-1].points.extend(points)
        self.pen = self.contours[-1].points[-1]

    def reflected(self, previous, kinds):
        if previous not in kinds:
            return self.pen
        return (2 * self.pen[0] - self.bend[0], 2 * self.pen[1] - self.bend[1])

    def read(self):
        previous = ""
        while self.text[self.at :].strip(" \t\r\n,"):
            found = COMMAND.match(self.text, self.at)
            if found:
                command = found.group(1)
                self.at = found.end()
            elif previous in ("", "Z", "z"):
                raise ValueError(f"нет команды на месте {self.at}")
            else:
                # Числа после M без новой буквы — это уже линии.
                command = {"M": "L", "m": "l"}.get(previous, previous)
            self.step(command, previous.upper())
            previous = command
        return self.contours

    def step(self, command, previous):
        relative = command.islower()
        match command.upper():
            case "M":
                self.pen = self.start = self.point(relative)
                self.is_drawing = False
            case "L":
                self.draw([self.point(relative)])
            case "H":
                x = self.number()
                self.draw([(x + self.pen[0] if relative else x, self.pen[1])])
            case "V":
                y = self.number()
                self.draw([(self.pen[0], y + self.pen[1] if relative else y)])
            case "C":
                first, second, end = (self.point(relative) for _ in range(3))
                self.draw(flatten_cubic(self.pen, first, second, end))
                self.bend = second
            case "S":
                first = self.reflected(previous, ("C", "S"))
                second, end = self.point(relative), self.point(relative)
                self.draw(flatten_cubic(self.pen, first, second, end))
                self.bend = second
            case "Q":
                bend, end = self.point(relative), self.point(relative)
                self.draw(flatten_quadratic(self.pen, bend, end))
                self.bend = bend
            case "T":
                bend = self.reflected(previous, ("Q", "T"))
                self.draw(flatten_quadratic(self.pen, bend, self.point(relative)))
                self.bend = bend
            case "A":
                radii = (self.number(), self.number())
                turn = self.number()
                is_large, is_clockwise = (self.take(FLAG) == "1" for _ in range(2))
                end = self.point(relative)
                self.draw(flatten_arc(self.pen, radii, turn, is_large, is_clockwise, end))
            case "Z":
                if self.is_drawing:
                    self.contours[-1].closed = True
                self.pen = self.start
                self.is_drawing = False


def rect_contour(x, y, width, height, rx, ry):
    """Прямоугольник по часовой стрелке от левого верхнего угла."""
    rx, ry = min(rx, width / 2), min(ry, height / 2)
    if rx == 0 or ry == 0:
        return Contour([(x, y), (x + width, y), (x + width, y + height), (x, y + height)], True)
    corners = (
        ((x + rx, y + ry), math.pi),
        ((x + width - rx, y + ry), -math.pi / 2),
        ((x + width - rx, y + height - ry), 0.0),
        ((x + rx, y + height - ry), math.pi / 2),
    )
    points = []
    for center, begin in corners:
        points += ellipse_points(center, (rx, ry), 0.0, begin, math.pi / 2)
    return Contour(points, True)


def element_contours(kind, attributes):
    """Контуры одного элемента SVG."""

    def number(name, default=0.0):
        return float(attributes.get(name, default))

    if kind == "path":
        return PathReader(attributes["d"]).read()
    if kind == "line":
        return [Contour([(number("x1"), number("y1")), (number("x2"), number("y2"))])]
    if kind == "rect":
        # Один названный радиус по стандарту годится для обеих осей.
        rx = number("rx", attributes.get("ry", 0))
        ry = number("ry", rx)
        box = (number(name) for name in ("x", "y", "width", "height"))
        return [rect_contour(*box, rx, ry)]
    if kind in ("circle", "ellipse"):
        radii = (number("r"),) * 2 if kind == "circle" else (number("rx"), number("ry"))
        points = ellipse_points((number("cx"), number("cy")), radii, 0.0, 0.0, math.tau)
        return [Contour(points, True)]
    numbers = [float(found) for found in NUMBER.findall(attributes["points"])]
    return [Contour(list(zip(numbers[::2], numbers[1::2])), kind == "polygon")]


def tidy(contour):
    """Округляет точки и убирает повторы, которые после этого совпали."""
    points = []
    for point in contour.points:
        rounded = tuple(round(value, 3) + 0.0 for value in point)
        if not points or points[-1] != rounded:
            points.append(rounded)
    if contour.closed and len(points) > 1 and points[0] == points[-1]:
        points.pop()
    # Линия нулевой длины — точка размером с обводку.
    return Contour(points, contour.closed)


def read_icon(source):
    """Контуры значка из файла SVG."""
    root = ElementTree.parse(source).getroot()
    for name, expected in ROOT_STYLE.items():
        if root.get(name) != expected:
            raise ValueError(f"{name} = {root.get(name)!r}, а набор рисуется с {expected!r}")
    contours = []
    for element in root:
        kind = element.tag.removeprefix(NAMESPACE)
        if kind not in GEOMETRY:
            raise ValueError(f"элемент <{kind}> не поддержан")
        # Закрашены в наборе только точки меньше обводки: она и так покрывает их целиком.
        is_dot = kind == "circle" and float(element.get("r")) <= 1 and element.get("fill")
        strange = set(element.keys()) - GEOMETRY[kind] - ({"fill"} if is_dot else set())
        if strange:
            raise ValueError(f"<{kind}>: не поддержано {', '.join(sorted(strange))}")
        contours += [tidy(contour) for contour in element_contours(kind, element.attrib)]
    if not contours:
        raise ValueError("значок пуст")
    for contour in contours:
        if any(not 0 <= value <= FIELD for point in contour.points for value in point):
            raise ValueError("линия выходит за поле")
    return contours


def rust_points(points):
    """Точки строками не длиннее LINE_WIDTH."""
    lines = [""]
    for x, y in points:
        item = f"({x!r}, {y!r}),"
        if lines[-1] and len(lines[-1]) + len(item) + 13 > LINE_WIDTH:
            lines.append("")
        lines[-1] += (" " if lines[-1] else "") + item
    return "".join(f"            {line}\n" for line in lines)


def rust_table(icons):
    """Весь файл таблицы."""
    text = (
        "//! Значки Lucide 1.96.0 (ISC) ломаными на поле 24×24.\n"
        "//!\n"
        "//! Файл пишет `tools/icons/generate.py` по `icons/lucide/*.svg`, руками он не правится.\n"
        "\n"
        "use crate::glyph::{Contour, Glyph};\n"
    )
    for name, contours in icons:
        text += f"\npub static {constant(name)}: Glyph = Glyph {{\n    name: \"{name}\",\n    contours: &[\n"
        for contour in contours:
            shape = "Closed" if contour.closed else "Open"
            text += f"        Contour::{shape}(&[\n{rust_points(contour.points)}        ]),\n"
        text += "    ],\n};\n"
    text += "\n/// Весь набор: по нему строятся проверки и лист просмотра.\npub static ALL: &[&Glyph] = &[\n"
    text += "".join(f"    &{constant(name)},\n" for name, _ in icons)
    return text + "];\n"


def constant(name):
    return name.upper().replace("-", "_")


def main():
    icons = []
    for source in sorted(SOURCES.glob("*.svg")):
        try:
            icons.append((source.stem, read_icon(source)))
        except ValueError as problem:
            sys.exit(f"{source.name}: {problem}")
    table = rust_table(icons)
    if "--check" in sys.argv[1:]:
        if not TABLE.exists() or TABLE.read_text(encoding="utf-8") != table:
            sys.exit("таблица устарела: запустите python3 tools/icons/generate.py")
    else:
        TABLE.write_text(table, encoding="utf-8")
        print(f"{TABLE.relative_to(ROOT)}: значков {len(icons)}")


if __name__ == "__main__":
    main()
