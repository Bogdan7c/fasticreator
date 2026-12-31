"""Проекты, на которых сравнивают. Записаны они форматом прежней сборки: его читают обе.

Клипы, эффект и физика здесь названы словами файла проекта версии 50. Новые номера версий этот формат обязаны понимать, поэтому за
языком нынешней сборки следить не нужно.
"""
import json
import subprocess
from dataclasses import dataclass
from pathlib import Path

SECOND = 35_280_000
VERSION = 50
FRAME_RATE = 30
FILM_SECONDS = 8
PAIRS = 1_500


@dataclass(frozen=True)
class Scene:
    name: str
    what: str
    file: Path
    # Кадры и вывод тысяч одинаковых клипов ничего не добавят: там меряют правку.
    has_pictures: bool = True


def film(folder, width, height):
    """Ролик со звуком. Кодирует процессор: видеоблок замеру ещё понадобится."""
    file = Path(folder) / f"film-{width}x{height}.mp4"
    if not file.exists():
        _ffmpeg(
            ["-f", "lavfi", "-i", f"testsrc2=s={width}x{height}:r={FRAME_RATE}:d={FILM_SECONDS}"],
            ["-f", "lavfi", "-i", f"sine=f=220:r=48000:d={FILM_SECONDS}"],
            ["-c:v", "libx264", "-preset", "veryfast", "-g", "30", "-pix_fmt", "yuv420p", "-c:a", "aac"],
            file,
        )
    return file


def _ffmpeg(*parts):
    *words, file = parts
    command = ["ffmpeg", "-v", "error", "-y", *(word for part in words for word in part), str(file)]
    done = subprocess.run(command, capture_output=True, text=True, timeout=600)
    if done.returncode != 0:
        raise RuntimeError(f"ролик для замера не собрался: {done.stderr.strip()}")


class _Project:
    """Складывает проект. Дорожки идут сверху вниз."""

    def __init__(self, width, height):
        self._next = 0
        self.sources, self.tracks = [], []
        self._size = {"width": width, "height": height}

    def _number(self):
        self._next += 1
        return self._next

    def source(self, file, width, height):
        number = self._number()
        self.sources.append(
            {
                "id": number,
                "name": file.name,
                "kind": "video",
                "streams": {"video": True, "audio": True},
                "duration_ticks": FILM_SECONDS * SECOND,
                "frame_size": {"width": width, "height": height},
                "frame_rate": {"numerator": FRAME_RATE, "denominator": 1},
                "path": str(file),
            }
        )
        return number

    def track(self, kind, clips):
        number = self._number()
        name = f"{kind[0].upper()}{number}"
        track = {"id": number, "kind": kind, "name": name, "visible": True, "locked": False, "muted": False}
        self.tracks.append({**track, "clips": clips})

    def clip(self, name, content, start, length, x=0.0, y=0.0, **extra):
        style = {
            **{"scale": 100.0, "scale_y": 100.0, "pos_x": x, "pos_y": y, "rotation": 0.0, "opacity": 100.0},
            **{"uniform_scale": True, "crop_left": 0.0, "crop_right": 0.0, "crop_top": 0.0, "crop_bottom": 0.0},
            **{"volume": 100.0, "blend": True, "stabilize": False, "auto_reframe": False},
        }
        return {
            "id": self._number(),
            "name": name,
            "content": content,
            "timeline": {"start_ticks": round(start * SECOND), "end_ticks": round((start + length) * SECOND)},
            "source_start_ticks": 0,
            "speed": {"numerator": 1, "denominator": 1},
            "style": style,
            "effects": [],
            "link": None,
            **extra,
        }

    def footage(self, source, stream, start=0, length=FILM_SECONDS, **extra):
        return self.clip("film", {"kind": "media", "source": source}, start, length, stream=stream, **extra)

    def text(self, words, size, y):
        style = {"font_size_points": size, "color": {"red": 255, "green": 255, "blue": 255, "alpha": 255}, "alignment": "center"}
        look = {"kind": {"kind": "title"}, "style": style}
        return self.clip(words, {"kind": "text", "text": words}, 0, FILM_SECONDS, y=y, text_presentation=look)

    def box(self, x, y, width, height, **physics):
        shape = {"kind": "shape", "shape": "rectangle", "values": {"width": width, "height": height}}
        return self.clip("box", shape, 0, FILM_SECONDS, x=x, y=y, physics=physics)

    def write(self, file):
        settings = {
            "frame_size": self._size,
            "frame_rate": {"numerator": FRAME_RATE, "denominator": 1},
            "audio": {"sample_rate_hz": 48_000, "channels": 2},
            "preview_quality": "full",
        }
        body = {"settings": settings, "sources": self.sources, "tracks": self.tracks, "markers": [], "transitions": []}
        told = {"format": "fasticut-project", "version": VERSION, "project": body}
        file.write_text(json.dumps(told), encoding="utf-8")
        return file


def _montage(folder, width, height):
    """Видео со звуком и титр."""
    project = _Project(width, height)
    source = project.source(film(folder, width, height), width, height)
    project.track("text", [project.text("Budgets", height // 9, height * 0.3)])
    return project, source


def _simple(folder, name, width, height, effects=()):
    project, source = _montage(folder, width, height)
    graded = [{"id": project._number(), "enabled": True, "kind": kind} for kind in effects]
    project.track("video", [project.footage(source, "video", effects=graded)])
    project.track("audio", [project.footage(source, "audio")])
    return project.write(folder / f"{name}.fcut")


# Цвет: баланс, кривая и насыщенность, потом мягкое размытие с виньеткой.
_GRADE = (
    {
        "kind": "built_in",
        "effect": "correction",
        "values": {"temperature": 30, "contrast": 20, "saturation": 25, "luma": {"curve": [[0.0, 0.05], [0.5, 0.45], [1.0, 1.0]]}},
    },
    {"kind": "built_in", "effect": "gaussian_blur", "values": {}},
    {"kind": "built_in", "effect": "vignette", "values": {}},
)


def _falling(folder):
    """Четыре десятка тел падают на пол поверх видео."""
    project, source = _montage(folder, 1920, 1080)
    places = [(column, row) for row in range(5) for column in range(8)]
    boxes = [(-700 + column * 200 + row * 23, -900 + row * 170) for column, row in places]
    for x, y in boxes:
        project.track("text", [project.box(float(x), float(y), 90, 90)])
    project.track("text", [project.box(0.0, 480.0, 1900, 60, values={"acts": "obstacle"})])
    project.track("video", [project.footage(source, "video")])
    project.track("audio", [project.footage(source, "audio")])
    return project.write(folder / "physics.fcut")


def _thousands(folder):
    project = _Project(1920, 1080)
    source = project.source(film(folder, 1920, 1080), 1920, 1080)
    for stream in ("video", "audio"):
        clips = [project.footage(source, stream, start=number * 3, length=3) for number in range(PAIRS)]
        project.track(stream, clips)
    return project.write(folder / "thousands.fcut")


def own_scenes(folder):
    folder = Path(folder)
    return [
        Scene("simple", "простой монтаж 1080p", _simple(folder, "simple", 1920, 1080)),
        Scene("4k", "видео 4K", _simple(folder, "4k", 3840, 2160)),
        Scene("color", "цвет, размытие и виньетка", _simple(folder, "color", 1920, 1080, _GRADE)),
        Scene("physics", "сорок тел падают", _falling(folder)),
        Scene("thousands", "3000 клипов", _thousands(folder), has_pictures=False),
    ]


def scenes_of(folder):
    """Проекты человека, которые назвали ключом: их только читают."""
    files = sorted(file for file in Path(folder).iterdir() if file.suffix in (".fcut", ".fcreator"))
    if not files:
        raise SystemExit(f"в папке {folder} нет проектов")
    return [Scene(file.stem, f"проект {file.name}", file.resolve()) for file in files]
