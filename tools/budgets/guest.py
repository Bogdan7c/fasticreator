"""Чужая программа у двери редактора: ровно то, что написано в `docs/core/clients.md`, и ни строки нашего кода внутри."""
import json
import re
import socket
import subprocess
import time
from pathlib import Path

from probe import Unmeasured

TOPICS = ["document", "jobs", "playback", "frames", "clients"]
MAIN = {"variant": 1}


class Guest:
    """Один клиент: спрашивает и ждёт ответа. События между ответами пропускает."""

    def __init__(self, address, connector, secret, name, patience=20.0):
        self._socket = socket.socket(socket.AF_UNIX)
        self._socket.settimeout(patience)
        self._socket.connect(str(address))
        self._lines = self._socket.makefile("r", encoding="utf-8")
        self._next = 0
        self._say({"type": "knock", "connector": connector, "secret": secret})
        self._say({"type": "hello", "version": {"major": 0, "minor": 7}, "name": name})
        welcome = self._hear()
        if welcome["type"] != "welcome":
            self.close()
            raise Unmeasured(f"дверь не пустила: {welcome}")

    def _say(self, message):
        self._socket.sendall((json.dumps(message) + "\n").encode())

    def _hear(self):
        line = self._lines.readline()
        if not line:
            raise Unmeasured("редактор закрыл связь")
        return json.loads(line)

    def ask(self, do, **request):
        """Отдаёт ответ и сколько его ждали, в миллисекундах."""
        self._next += 1
        message = {"type": "request", "id": self._next, "do": do, **request}
        asked = time.perf_counter()
        self._say(message)
        while (answer := self._hear()).get("id") != self._next:
            pass
        waited = (time.perf_counter() - asked) * 1e3
        if answer["type"] == "refused":
            raise Unmeasured(f"«{do}»: отказ {answer['refusal']}")
        return answer, waited

    def listen(self):
        """Подписывается на всё, что бывает слышно, и дальше молчит."""
        event = self.ask("situation")[0]["situation"]["event"]
        self.ask("subscribe", topics=TOPICS, after=event)

    def close(self):
        self._lines.close()
        self._socket.close()


def let_in(program, environment, settings, name="Budgets"):
    """Заводит коннектор, который умеет править. Отдаёт его имя и секрет."""
    command = [str(program), "--connectors", "add", name, "--level", "edit", "--workspace", str(settings)]
    done = subprocess.run(command, env=environment, capture_output=True, text=True, timeout=60)
    connector = re.search(r"^connector: (\S+)", done.stdout, re.MULTILINE)
    secret = re.search(r"^secret: (\S+)", done.stdout, re.MULTILINE)
    if not (connector and secret):
        raise Unmeasured(f"коннектор не завёлся: {done.stderr.strip() or done.stdout.strip()}")
    return connector[1], secret[1]


class Service:
    """Программа без окна с открытым проектом. `door` — пускает ли она чужих."""

    def __init__(self, program, environment, settings, project, door, patience=120.0):
        self._door = door
        words = [str(program), "--serve", str(project), "--workspace", str(settings)]
        self._process = subprocess.Popen(
            words if door else [*words, "--stdin"],
            env=environment,
            # Закрытый вход заканчивает службу, которая слушает только его.
            stdin=subprocess.DEVNULL if door else subprocess.PIPE,
            stdout=subprocess.PIPE if door else subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            start_new_session=True,
        )
        self.address = None
        if door:
            self.address = self._told_address(Path(environment["XDG_RUNTIME_DIR"]), time.monotonic() + patience)

    @property
    def pid(self):
        return self._process.pid

    def _told_address(self, folder, until):
        while time.monotonic() < until:
            found = list(folder.glob("*/editor-*.sock"))
            if found:
                return found[0]
            if self._process.poll() is not None:
                raise Unmeasured(f"служба не открылась: код {self._process.returncode}")
            time.sleep(0.05)
        self.close()
        raise Unmeasured("служба так и не открыла дверь")

    def close(self):
        """Просит закончить, как просил бы человек, и лишь упрямую останавливает силой."""
        if self._process.stdin:
            self._process.stdin.close()
        self._process.terminate()
        try:
            self._process.wait(20)
        except subprocess.TimeoutExpired:
            self._process.kill()
            self._process.wait()
        if self._process.stdout:
            self._process.stdout.close()

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.close()
