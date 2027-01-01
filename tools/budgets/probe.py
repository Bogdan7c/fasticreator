"""Чужая программа снаружи: сколько она взяла процессора, видеокарты, памяти и диска. Обе сборки меряют одинаково, и ни одну не
спрашивают: старая таких чисел не знает. Всё это рассказывает Linux, в `/proc`."""
import os
import signal
import subprocess
import threading
import time
from dataclasses import dataclass, field
from pathlib import Path

# Как часто смотрят на видеокарту. Последний взгляд может не застать конец работы, поэтому промежуток короткий.
GLANCE = 0.02
CARDS = "/dev/dri"
SECTOR = 512


class Unmeasured(Exception):
    """Замер не вышел. Причина — для человека."""


PROC = "/proc"


def _read(path):
    # Поток или файл мог кончиться между двумя взглядами: это не сбой.
    try:
        return Path(path).read_text(encoding="utf-8", errors="replace")
    except OSError:
        return ""


def _children(pid):
    found = [pid]
    for parent in found:
        for thread in _listed(f"{PROC}/{parent}/task"):
            found += [int(child) for child in _read(f"{PROC}/{parent}/task/{thread}/children").split()]
    return found


def _listed(folder):
    try:
        return os.listdir(folder)
    except OSError:
        return []


def has_card():
    return any(name.startswith("renderD") for name in _listed(CARDS))


class CardWatch:
    """Время и память видеокарты по словам драйвера: `drm-engine-*` и `drm-memory-*` в `fdinfo`."""

    def __init__(self):
        self._busy = {}
        self.peak_mb = 0.0
        self._entries = {}

    def look(self, pids):
        memory = {}
        for pid in pids:
            for descriptor in self._cards_of(pid):
                self._read_one(pid, descriptor, memory)
        self.peak_mb = max(self.peak_mb, sum(memory.values()) / 1024)

    def _cards_of(self, pid):
        found = []
        for name in _listed(f"{PROC}/{pid}/fd"):
            key = (pid, name)
            if key not in self._entries:
                try:
                    self._entries[key] = os.readlink(f"{PROC}/{pid}/fd/{name}").startswith(CARDS)
                except OSError:
                    continue
            if self._entries[key]:
                found.append(name)
        return found

    def _read_one(self, pid, descriptor, memory):
        client, busy, held = None, {}, 0
        for line in _read(f"{PROC}/{pid}/fdinfo/{descriptor}").splitlines():
            name, _, value = line.partition(":")
            value = value.split()
            if name == "drm-client-id":
                client = (pid, value[0])
            elif name.startswith("drm-engine-") and not name.startswith("drm-engine-capacity-"):
                busy[name.removeprefix("drm-engine-")] = int(value[0])
            elif name in ("drm-memory-vram", "drm-memory-gtt"):
                held += int(value[0])
        if client is None:
            # Номер мог достаться другому файлу.
            self._entries.pop((pid, descriptor), None)
            return
        # Один клиент видеокарты бывает открыт несколькими дескрипторами, а числа у него общие.
        memory[client] = held
        for engine, spent in busy.items():
            place = (client, engine)
            self._busy[place] = max(self._busy.get(place, 0), spent)

    def seconds(self):
        """{блок видеокарты: секунды}."""
        total = {}
        for (_, engine), spent in self._busy.items():
            total[engine] = total.get(engine, 0.0) + spent / 1e9
        return total


@dataclass
class Run:
    """Один запуск от рождения до конца."""

    seconds: float
    processor: float
    # Меньше памяти самого замера, около 40 МБ, система здесь не скажет: такова её мера.
    memory_mb: float
    read_mb: float
    written_mb: float
    # `None` — видеокарты не видно.
    card: dict[str, float] | None
    card_mb: float | None
    output: str = field(repr=False, default="")

    def numbers(self):
        """То, что сравнивают у двух сборок."""
        told = {
            "seconds": self.seconds,
            "processor": self.processor,
            "memory_mb": self.memory_mb,
            "read_mb": self.read_mb,
            "written_mb": self.written_mb,
        }
        if self.card is not None:
            told["card"] = sum(self.card.values())
            told["card_mb"] = self.card_mb
        return told


def run(command, environment, limit, told=None):
    """Запускает и ждёт не дольше `limit` секунд. `told` — строка на вход: канал после неё не закрывают, пока программа жива."""
    began = time.monotonic()
    process = subprocess.Popen(
        [str(word) for word in command],
        env=environment,
        stdin=subprocess.DEVNULL if told is None else subprocess.PIPE,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        # Своя группа: по времени останавливают всё, что программа завела, и только это.
        start_new_session=True,
    )
    is_over = threading.Event()
    is_late = threading.Event()
    card = CardWatch()

    def watch():
        while not is_over.wait(GLANCE):
            card.look(_children(process.pid))
            if time.monotonic() - began > limit:
                is_late.set()
                os.killpg(process.pid, signal.SIGKILL)
                return

    words = {}
    readers = [
        threading.Thread(target=lambda name=name, pipe=pipe: words.__setitem__(name, pipe.read()))
        for name, pipe in (("out", process.stdout), ("err", process.stderr))
    ]
    watcher = threading.Thread(target=watch)
    for thread in (*readers, watcher):
        thread.start()
    if told is not None:
        try:
            process.stdin.write(told.encode())
            process.stdin.flush()
        except BrokenPipeError:
            pass  # Программа кончилась раньше: причину скажет её код.
    try:
        _, status, used = os.wait4(process.pid, 0)
    except BaseException:
        # Остановили сам замер: программа не должна его пережить.
        is_over.set()
        os.killpg(process.pid, signal.SIGKILL)
        process.wait()
        raise
    seconds = time.monotonic() - began
    process.returncode = os.waitstatus_to_exitcode(status)
    is_over.set()
    for thread in (*readers, watcher):
        thread.join()
    for pipe in filter(None, (process.stdin, process.stdout, process.stderr)):
        try:
            pipe.close()
        except BrokenPipeError:
            pass
    output, errors = (words[name].decode(errors="replace") for name in ("out", "err"))
    # Программы обеих сборок зовутся одинаково, различает их папка.
    name = "/".join(Path(command[0]).parts[-2:])
    if is_late.is_set():
        raise Unmeasured(f"{name}: не уложилась в {limit:.0f} с и остановлена")
    if process.returncode != 0:
        said = (errors.strip() or output.strip()).splitlines()[-3:]
        raise Unmeasured(f"{name}: код {process.returncode}; {' | '.join(said)}")
    is_seen = has_card()
    return Run(
        seconds=seconds,
        processor=used.ru_utime + used.ru_stime,
        memory_mb=used.ru_maxrss / 1024,
        read_mb=used.ru_inblock * SECTOR / 1e6,
        written_mb=used.ru_oublock * SECTOR / 1e6,
        card=card.seconds() if is_seen else None,
        card_mb=card.peak_mb if is_seen else None,
        output=output,
    )


@dataclass(frozen=True)
class Idle:
    """Чем занималась живая программа за секунду."""

    # Миллисекунд процессора.
    processor_ms: float
    # Сколько раз её потоки просыпались сами.
    wakes: float
    # Миллисекунд видеокарты. `None` — видеокарты не видно.
    card_ms: float | None
    memory_mb: float
    # Кто просыпался: {имя потока: раз в секунду}, самый беспокойный первым.
    awake: dict[str, float]


def _threads(pid):
    """{поток: (наносекунды процессора, сколько раз засыпал, имя)}."""
    found = {}
    for thread in _listed(f"{PROC}/{pid}/task"):
        folder = f"{PROC}/{pid}/task/{thread}"
        spent, status = _read(f"{folder}/schedstat").split(), _read(f"{folder}/status")
        told = dict(line.split(":", 1) for line in status.splitlines() if ":" in line)
        slept = told.get("voluntary_ctxt_switches")
        if spent and slept:
            found[thread] = (int(spent[0]), int(slept), told["Name"].strip())
    return found


def watch(pid, seconds):
    """Смотрит на живую программу и ничего в ней не трогает."""
    card = CardWatch()
    card.look([pid])
    before, busy = _threads(pid), sum(card.seconds().values())
    if not before:
        raise Unmeasured(f"программы {pid} нет или она чужая")
    began = time.monotonic()
    time.sleep(seconds)
    after, lasted = _threads(pid), time.monotonic() - began
    card.look([pid])
    if not after:
        raise Unmeasured(f"программа {pid} кончилась посреди замера")
    # Поток, который родился за это время, считается с нуля, а умерший унёс свой счёт с собой.
    news = []
    awake = {}
    for thread, (spent, slept, name) in after.items():
        spent_before, slept_before, _ = before.get(thread, (0, 0, name))
        news.append((spent - spent_before, slept - slept_before))
        if slept > slept_before:
            awake[name] = awake.get(name, 0) + (slept - slept_before) / lasted
    held = [line.split()[1] for line in _read(f"{PROC}/{pid}/status").splitlines() if line.startswith("VmRSS")]
    return Idle(
        processor_ms=sum(spent for spent, _ in news) / 1e6 / lasted,
        wakes=sum(slept for _, slept in news) / lasted,
        card_ms=(sum(card.seconds().values()) - busy) * 1e3 / lasted if has_card() else None,
        memory_mb=int(held[0]) / 1024 if held else 0.0,
        awake=dict(sorted(awake.items(), key=lambda own: -own[1])),
    )
