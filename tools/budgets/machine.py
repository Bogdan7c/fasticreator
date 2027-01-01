"""На чём мерили и была ли машина свободна: без этого числа ничего не значат. И живая программа, которую открыл человек."""
import json
import os
import platform
from pathlib import Path

from probe import has_card, watch
from report import Section, measured, unknown
from stats import Interval

# Больше стольких чужих потоков на ядро, и машина уже не свободна.
BUSY_SHARE = 0.1


def _first(pattern, default="неизвестно"):
    for file in sorted(Path("/sys").glob(pattern)):
        try:
            return file.read_text(encoding="utf-8").strip()
        except OSError:
            continue
    return default


def _processor():
    for line in Path("/proc/cpuinfo").read_text(encoding="utf-8").splitlines():
        if line.startswith("model name"):
            return line.partition(":")[2].strip()
    return platform.machine()


def describe():
    """Чем меряли. Имени машины и человека здесь нет: отчёт ложится в открытый репозиторий."""
    return {
        "процессор": _processor(),
        "режим процессора": _first("devices/system/cpu/cpu0/cpufreq/scaling_governor"),
        "режим питания": _first("firmware/acpi/platform_profile"),
        "ядро системы": platform.release(),
        "видеокарта": "настоящая, /dev/dri виден" if has_card() else "спрятана или её нет: сроки кадра ничего не говорят о настоящей",
        "нагрузка перед замером": told_load(),
    }


def told_load():
    load, cores = os.getloadavg()[0], os.cpu_count() or 1
    words = "машина занята, числам верить нельзя" if load > cores * BUSY_SHARE else "машина свободна"
    return f"{load:.2f} на {cores} потоков: {words}"


def watch_program(pid, seconds, name, notebook):
    """Меряет уже запущенную программу снаружи и записывает строку в блокнот: так снимают окно, которое открыл человек."""
    seen = watch(pid, seconds)
    told = {
        "name": name,
        "seconds": seconds,
        "processor_ms": seen.processor_ms,
        "wakes": seen.wakes,
        "card_ms": seen.card_ms,
        "memory_mb": seen.memory_mb,
        "awake": seen.awake,
    }
    with Path(notebook).open("a", encoding="utf-8") as lines:
        lines.write(json.dumps(told, ensure_ascii=False) + "\n")
    return watched(notebook)


def watched(notebook):
    """Всё, что сняли с живых программ. Одно имя — несколько замеров одного и того же."""
    lines = Path(notebook).read_text(encoding="utf-8").splitlines()
    named = {}
    for line in filter(None, lines):
        told = json.loads(line)
        named.setdefault(told["name"], []).append(told)
    rows = []
    for name, runs in named.items():
        for key, what, unit in (
            ("processor_ms", "процессор", "мс/с"),
            ("card_ms", "видеокарта", "мс/с"),
            ("wakes", "пробуждения", "1/с"),
            ("memory_mb", "память", "МБ"),
        ):
            values = sorted(run[key] for run in runs if run[key] is not None)
            words = f"{name}: {what}"
            if values:
                value = Interval(values[0], values[len(values) // 2], values[-1])
                note = f"замеров {len(values)}"
                if key == "wakes" and (awake := told_awake([run.get("awake", {}) for run in runs])):
                    note = f"{note}; {awake}"
                rows.append(measured(f"live_{key}.{name}", words, unit, value, note=note))
            else:
                rows.append(unknown(f"live_{key}.{name}", words, "узла видеокарты в /dev/dri не видно"))
    return Section("живые программы, открытые человеком", rows)

