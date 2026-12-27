#!/usr/bin/env python3
"""Сравнивает замеры `scene_cost` двух сборок: core_cost.py до.jsonl[,ещё.jsonl] после.jsonl[,ещё.jsonl]

Прогонов бывает несколько: берётся лучший, а разброс печатается рядом. Разница меньше разброса ничего не значит.
"""
import json
import sys

FIELDS = ["open", "clone", "encode", "plan", "command", "touched", "undo", "drag", "drag_format", "drag_look",
          "frame_cpu", "frame", "seek"]
WHOLE = ["first_ms", "rss_mb", "gpu_mb"]


def read(names):
    """{сцена: {число: [значения всех прогонов]}}"""
    scenes = {}
    for name in names.split(","):
        with open(name, encoding="utf-8") as lines:
            for line in lines:
                run = json.loads(line)
                values = scenes.setdefault(run["scene"], {})
                for field in FIELDS:
                    # Старая сборка новых чисел не знает.
                    for part, value in run.get(field, {}).items():
                        if part in ("p50", "p95", "p99"):
                            values.setdefault(f"{field}.{part}", []).append(value)
                for field in WHOLE:
                    values.setdefault(field, []).append(run[field])
    return scenes


def main():
    before, after = read(sys.argv[1]), read(sys.argv[2])
    print(f"{'сцена':14}{'число':16}{'до':>10}{'после':>10}{'разница':>9}{'разброс':>9}")
    for scene in before:
        for field, old in before[scene].items():
            new = after.get(scene, {}).get(field)
            if not new:
                print(f"{scene:14}{field:16}{min(old):10.3f}{'нет':>10}")
                continue
            base = max(min(old), 1e-9)
            change = (min(new) / base - 1) * 100
            noise = (max(old) / base - 1) * 100
            mark = " !" if change > max(noise, 1.0) else ""
            print(f"{scene:14}{field:16}{min(old):10.3f}{min(new):10.3f}{change:8.1f}%{noise:8.1f}%{mark}")


if __name__ == "__main__":
    main()
