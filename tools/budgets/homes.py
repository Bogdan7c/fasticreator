"""Где живут программы во время замера: свои настройки, данные и кеш. Папок человека не видит ни одна из сборок."""
import os
import re
import shutil
import tempfile
from pathlib import Path

KINDS = ("CONFIG", "DATA", "CACHE", "STATE")
# Прежняя сборка звалась иначе и личные папки держала под своим именем.
NAMES = ("fasticut", "fasticreator")
# Проверка правил Vulkan есть только у тестовых сборок и стоит дороже самого кадра: в готовой программе её нет.
UNCHECKED = {f"{name.upper()}_GPU_CHECK": "0" for name in NAMES}


class Home:
    """Домашние папки одной сборки. Кеш у них раздельный: одна не пользуется готовым, что посчитала другая."""

    def __init__(self, folder, models=None):
        self.folder = Path(folder)
        for kind in KINDS:
            self._of(kind).mkdir(parents=True)
        # Адрес сокета не длиннее 107 букв, поэтому эта папка живёт отдельно. Звуковой сервер в ней не найдётся: обе сборки играют молча.
        self.runtime = Path(tempfile.mkdtemp(prefix="fb-"))
        for name in NAMES if models else ():
            data = self._of("DATA") / name
            data.mkdir()
            (data / "models").symlink_to(Path(models).resolve())

    def _of(self, kind):
        return self.folder / kind.lower()

    def environment(self, **extra):
        folders = {f"XDG_{kind}_HOME": str(self._of(kind)) for kind in KINDS}
        return {
            **os.environ,
            **UNCHECKED,
            **folders,
            "XDG_RUNTIME_DIR": str(self.runtime),
            "TMPDIR": str(self.runtime),
            **{name: str(value) for name, value in extra.items()},
        }

    def cool_down(self, *files):
        """Холодный кеш: ни готовых кадров и шейдеров, ни страниц этих файлов в памяти системы."""
        shutil.rmtree(self._of("CACHE"))
        self._of("CACHE").mkdir()
        for file in files:
            forget_pages(file)

    def close(self):
        shutil.rmtree(self.runtime, ignore_errors=True)


def forget_pages(file):
    """Просит систему забыть прочитанное. Прав администратора не нужно: забывают только этот файл."""
    descriptor = os.open(file, os.O_RDONLY)
    try:
        # Незаписанную страницу система не выбросит.
        os.fsync(descriptor)
        os.posix_fadvise(descriptor, 0, 0, os.POSIX_FADV_DONTNEED)
    finally:
        os.close(descriptor)


def files_of(project):
    """Файлы, которые открывает этот проект, вместе с ним самим."""
    named = re.findall(r'"path":\s*"((?:[^"\\]|\\.)+)"', Path(project).read_text(encoding="utf-8"))
    return [Path(project), *(Path(name) for name in sorted(set(named)) if Path(name).is_file())]
